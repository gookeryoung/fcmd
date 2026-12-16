//! `fcmd cmd`：持久化用户命令库（ADR 0031）。
//!
//! 命令库位于 `$FCMD_HOME`：
//! - `commands.yaml`：单文件聚合，顶层只允许 `commands:` 映射；
//! - `commands/<name>.yaml`：一命令一文件，文件名主干即命令名。
//!
//! 每条命令是内置 fcmd 工具调用的命名预设（`fcmd: [tool, args...]`），
//! `cmd run` 经同一棵 clap 命令树做进程内转派：不启 shell、不调子进程，
//! 输出、JSON 信封的 `tool` 字段与退出码与直接调用保持一致。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::{Args, Subcommand};
use fcmd_core::error::ExitCode;
use fcmd_core::paths::machine_path;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::Serialize;
use serde_json::{Map, Value, json};
use serde_yaml_ng::Value as YamlValue;

use crate::tools::common;
mod engine;
mod schema;

use engine::*;
use schema::*;

#[cfg(test)]
mod tests;

pub const NAME: &str = "cmd";

const COMMANDS_FILE: &str = "commands.yaml";
const COMMANDS_DIR: &str = "commands";
const ARGS_PLACEHOLDER: &str = "{args}";
const DEFAULT_TIMEOUT_MS: u64 = 300_000;
const MAX_TIMEOUT_MS: u64 = 3_600_000;
const EXEC_CAPTURE_LIMIT: usize = 1024 * 1024;
const DEFAULT_RETRY_ATTEMPTS: u8 = 2;
const DEFAULT_RETRY_DELAY_MS: u64 = 0;
const MAX_RETRY_ATTEMPTS: u8 = 10;
const MAX_RETRY_DELAY_MS: u64 = 30_000;

#[derive(Debug, Args)]
pub struct CmdArgs {
    #[command(subcommand)]
    command: CmdCommand,
}

#[derive(Debug, Subcommand)]
enum CmdCommand {
    /// 打印命令库的两个存储位置（不解析命令）
    Path,
    /// 列出全部自定义命令，按名称排序
    List,
    /// 显示单个命令的解析结果
    Show {
        /// 命令名
        name: String,
    },
    /// 校验整个命令库并汇总问题
    Validate,
    /// 运行自定义命令（进程内转派到内置工具）
    Run {
        /// 命令名
        name: String,
        /// 只打印展开后的命令，不执行
        #[arg(long)]
        dry_run: bool,
        /// 传给命令里 {args} 占位符的附加参数（写在 -- 之后）
        #[arg(last = true, value_name = "ARG")]
        args: Vec<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StepKind {
    Fcmd,
    Exec,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Step {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fcmd: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exec: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stdin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    timeout_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    when: Option<Condition>,
    #[serde(skip_serializing_if = "Option::is_none")]
    retry: Option<Retry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    allow_failure: Option<bool>,
}

impl Step {
    fn kind(&self) -> Option<StepKind> {
        match (&self.fcmd, &self.exec) {
            (Some(_), None) => Some(StepKind::Fcmd),
            (None, Some(_)) => Some(StepKind::Exec),
            _ => None,
        }
    }

    fn argv(&self) -> Option<&[String]> {
        self.fcmd.as_deref().or(self.exec.as_deref())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Condition {
    step: String,
    field: String,
    op: String,
    value: ConditionValue,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
enum ConditionValue {
    Int(i64),
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Retry {
    max_attempts: u8,
    delay_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Command {
    name: String,
    description: Option<String>,
    source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    fcmd: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    steps: Option<Vec<Step>>,
}

#[derive(Debug, Serialize)]
struct PlannedStep {
    index: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fcmd: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exec: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stdin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    timeout_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    when: Option<Condition>,
    #[serde(skip_serializing_if = "Option::is_none")]
    retry: Option<Retry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    allow_failure: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
struct Problem {
    file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    rule: &'static str,
    message: String,
}

impl Problem {
    fn new(
        file: impl Into<String>,
        name: Option<String>,
        rule: &'static str,
        message: impl Into<String>,
    ) -> Self {
        Self {
            file: file.into(),
            name,
            rule,
            message: message.into(),
        }
    }

    fn code(&self) -> String {
        format!("{NAME}.{}", self.rule)
    }

    fn hint(&self) -> &'static str {
        match self.rule {
            "invalid-utf8" => "把命令文件另存为 UTF-8 编码后重试",
            "invalid-yaml" => "检查 YAML 缩进、冒号后空格与括号是否配对后重试",
            "invalid-schema" => {
                "按 schema 修正：description 可选单行文本；命令体只能有 fcmd 或 steps 之一；步骤字段仅 id/fcmd/exec/stdin/timeout_ms/when/retry/allow_failure"
            }
            "invalid-name" => "命令名需匹配 ^[a-z][a-z0-9_-]{0,31}$，改键名或文件名后重试",
            "reserved-name" => "换一个不与内置工具、可见别名或 help 重名的命令名",
            "unknown-tool" => "把 fcmd 的第一项改成 fcmd tools 里存在的工具名",
            "duplicate-name" => "删除或重命名重复的命令，commands.yaml 与 commands/ 中不能同名",
            _ => "修复命令库后重试 fcmd cmd validate",
        }
    }

    fn render(&self) -> String {
        format!("{}：{}", self.file, self.message)
    }

    fn into_error(self) -> FcmdError {
        let code = self.code();
        let hint = self.hint();
        FcmdError::data(self.render())
            .with_code(code)
            .with_hint(hint)
    }
}

#[derive(Debug)]
struct CommandBody {
    description: Option<String>,
    fcmd: Option<Vec<String>>,
    steps: Option<Vec<Step>>,
}

#[derive(Debug)]
struct Loaded {
    commands: BTreeMap<String, Command>,
    problems: Vec<Problem>,
}

struct ToolSets {
    targets: BTreeSet<String>,
    reserved: BTreeSet<String>,
}

#[derive(Serialize)]
struct PathInfo {
    path: String,
    exists: bool,
}

#[derive(Serialize)]
struct PathReport {
    home: String,
    file: PathInfo,
    dir: PathInfo,
}

#[derive(Serialize)]
struct ListReport {
    commands: Vec<Command>,
}

pub fn run(ctx: &Ctx, args: &CmdArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    match &args.command {
        CmdCommand::Path => {
            let file = ctx.home.join(COMMANDS_FILE);
            let dir = ctx.home.join(COMMANDS_DIR);
            if printer.is_json() {
                printer.data(&PathReport {
                    home: machine_path(&ctx.home),
                    file: PathInfo {
                        path: machine_path(&file),
                        exists: file.exists(),
                    },
                    dir: PathInfo {
                        path: machine_path(&dir),
                        exists: dir.exists(),
                    },
                });
            } else {
                printer.line(file.display().to_string());
                printer.line(dir.display().to_string());
            }
            Ok(())
        }
        CmdCommand::List => {
            let commands: Vec<Command> = load_strict(&ctx.home)?.into_values().collect();
            if printer.is_json() {
                printer.data(&ListReport { commands });
            } else if commands.is_empty() {
                printer.line("无自定义命令");
            } else {
                for command in &commands {
                    let mut parts = vec![command.name.clone()];
                    if let Some(description) = &command.description
                        && !description.is_empty()
                    {
                        parts.push(description.clone());
                    }
                    parts.push(format!("[{}]", command.source));
                    printer.line(parts.join("  "));
                }
            }
            Ok(())
        }
        CmdCommand::Show { name } => {
            let commands = load_strict(&ctx.home)?;
            let Some(command) = commands.get(name) else {
                return Err(unknown_command_error(name));
            };
            if printer.is_json() {
                printer.data(command);
            } else {
                printer.line(format!("命令：{}", command.name));
                printer.line(format!("来源：{}", command.source));
                if let Some(description) = &command.description {
                    printer.line(format!("说明：{description}"));
                }
                if let Some(fcmd) = &command.fcmd {
                    printer.line(format!("调用：fcmd {}", fcmd.join(" ")));
                } else if let Some(steps) = &command.steps {
                    for (index, step) in steps.iter().enumerate() {
                        printer.line(render_step_line(index + 1, step));
                    }
                }
            }
            Ok(())
        }
        CmdCommand::Validate => {
            let loaded = load_library(&ctx.home)?;
            if loaded.problems.is_empty() {
                let count = loaded.commands.len();
                if printer.is_json() {
                    printer.data(&json!({"valid": true, "count": count}));
                } else {
                    printer.ok(format!("命令库校验通过：{count} 条命令"));
                }
                return Ok(());
            }
            if !printer.is_json() {
                for problem in &loaded.problems {
                    printer.fail(problem.render());
                }
            }
            let details = serde_json::to_value(&loaded.problems)
                .map_err(|err| FcmdError::internal(format!("序列化命令库校验明细失败：{err}")))?;
            Err(FcmdError::data_with_details(
                format!("命令库校验未通过：{} 个问题", loaded.problems.len()),
                details,
            )
            .with_code("cmd.validate-failed")
            .with_hint("按 error.details 修复命令定义后重试 fcmd cmd validate"))
        }
        CmdCommand::Run {
            name,
            dry_run,
            args: extra,
        } => {
            let commands = load_strict(&ctx.home)?;
            let Some(command) = commands.get(name) else {
                return Err(unknown_command_error(name));
            };
            match (&command.fcmd, &command.steps) {
                (Some(fcmd), None) => {
                    let expanded = expand_argv(fcmd, extra, &command.name)?;
                    if *dry_run {
                        if printer.is_json() {
                            printer.data(&json!({
                                "action": "run",
                                "name": command.name.as_str(),
                                "source": command.source.as_str(),
                                "dry_run": true,
                                "fcmd": &expanded,
                            }));
                        } else {
                            printer.line(format!("fcmd {}", expanded.join(" ")));
                        }
                        return Ok(());
                    }
                    crate::run_embedded(ctx, &expanded)
                }
                (None, Some(steps)) => {
                    if *dry_run {
                        let planned = plan_steps(steps, extra, &command.name)?;
                        if printer.is_json() {
                            printer.data(&json!({
                                "action": "run",
                                "name": command.name.as_str(),
                                "source": command.source.as_str(),
                                "dry_run": true,
                                "steps": planned,
                            }));
                        } else {
                            for step in &planned {
                                if let Some(fcmd) = &step.fcmd {
                                    printer.line(format!("fcmd {}", fcmd.join(" ")));
                                } else if let Some(exec) = &step.exec {
                                    printer.line(format!("exec {}", exec.join(" ")));
                                }
                            }
                        }
                        return Ok(());
                    }
                    if printer.is_json() {
                        run_steps_json(ctx, &printer, command, steps, extra)
                    } else {
                        run_steps_text(ctx, command, steps, extra)
                    }
                }
                _ => Err(FcmdError::internal(format!(
                    "命令 `{}` 的 fcmd / steps 状态不合法",
                    command.name
                ))),
            }
        }
    }
}
