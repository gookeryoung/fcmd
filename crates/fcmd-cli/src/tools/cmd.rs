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

fn load_strict(home: &Path) -> Result<BTreeMap<String, Command>, FcmdError> {
    let loaded = load_library(home)?;
    if let Some(problem) = loaded.problems.first() {
        return Err(problem.clone().into_error());
    }
    Ok(loaded.commands)
}

fn expand_argv(argv: &[String], extra: &[String], name: &str) -> Result<Vec<String>, FcmdError> {
    let (expanded, has_placeholder) = expand_tokens(argv, extra);
    if !has_placeholder && !extra.is_empty() {
        return Err(unexpected_args_error(name));
    }
    Ok(expanded)
}

fn check_args_placeholder(steps: &[Step], extra: &[String], name: &str) -> Result<(), FcmdError> {
    let has_placeholder = steps.iter().any(step_has_args_placeholder);
    if !has_placeholder && !extra.is_empty() {
        return Err(unexpected_args_error(name));
    }
    Ok(())
}

fn step_has_args_placeholder(step: &Step) -> bool {
    step.argv()
        .is_some_and(|argv| argv.iter().any(|token| token == ARGS_PLACEHOLDER))
}

fn plan_steps(steps: &[Step], extra: &[String], name: &str) -> Result<Vec<PlannedStep>, FcmdError> {
    check_args_placeholder(steps, extra, name)?;
    Ok(steps
        .iter()
        .enumerate()
        .map(|(idx, step)| PlannedStep {
            index: idx + 1,
            id: step.id.clone(),
            fcmd: step.fcmd.as_ref().map(|argv| preview_tokens(argv, extra)),
            exec: step.exec.as_ref().map(|argv| preview_tokens(argv, extra)),
            stdin: step.stdin.clone(),
            timeout_ms: step.timeout_ms,
            when: step.when.clone(),
            retry: step.retry.clone(),
            allow_failure: step.allow_failure,
        })
        .collect())
}

fn preview_tokens(argv: &[String], extra: &[String]) -> Vec<String> {
    expand_tokens(argv, extra).0
}

fn render_step_line(index: usize, step: &Step) -> String {
    let mut line = format!("步骤 {index}：");
    if let Some(id) = &step.id {
        line.push_str(&format!("[{id}] "));
    }
    if let Some(fcmd) = &step.fcmd {
        line.push_str(&format!("fcmd {}", fcmd.join(" ")));
    } else if let Some(exec) = &step.exec {
        line.push_str(&format!("exec {}", exec.join(" ")));
    }
    if let Some(stdin) = &step.stdin {
        line.push_str(&format!(" stdin={stdin}"));
    }
    if let Some(timeout_ms) = step.timeout_ms {
        line.push_str(&format!(" timeout_ms={timeout_ms}"));
    }
    if let Some(retry) = &step.retry {
        line.push_str(&format!(
            " retry={}x/{}ms",
            retry.max_attempts, retry.delay_ms
        ));
    }
    if step.allow_failure == Some(true) {
        line.push_str(" allow_failure");
    }
    if let Some(when) = &step.when {
        line.push_str(&format!(" when={}", render_condition(when)));
    }
    line
}

fn render_condition(condition: &Condition) -> String {
    let value = match &condition.value {
        ConditionValue::Int(value) => value.to_string(),
        ConditionValue::Text(value) => format!("{value:?}"),
    };
    format!(
        "{}.{} {} {}",
        condition.step, condition.field, condition.op, value
    )
}

fn expand_tokens(argv: &[String], extra: &[String]) -> (Vec<String>, bool) {
    let mut has_placeholder = false;
    let mut expanded = Vec::new();
    for token in argv {
        if token == ARGS_PLACEHOLDER {
            has_placeholder = true;
            expanded.extend(extra.iter().cloned());
        } else {
            expanded.push(token.clone());
        }
    }
    (expanded, has_placeholder)
}

fn unexpected_args_error(name: &str) -> FcmdError {
    FcmdError::data(format!(
        "命令 `{name}` 没有 {ARGS_PLACEHOLDER} 占位符，不能传附加参数"
    ))
    .with_code("cmd.unexpected-args")
    .with_hint("在命令定义里加 {args} 占位符，或去掉 -- 后的附加参数")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StepStatus {
    Ok,
    Failed,
    Skipped,
}

#[derive(Debug, Clone)]
struct StepState {
    status: StepStatus,
    exit_code: Option<i32>,
    stdout: Option<Vec<u8>>,
    stderr: Option<Vec<u8>>,
    truncated: bool,
}

impl StepState {
    fn skipped() -> Self {
        Self {
            status: StepStatus::Skipped,
            exit_code: None,
            stdout: None,
            stderr: None,
            truncated: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AttemptKind {
    Ok,
    Failed,
    Clap(ExitCode),
}

#[derive(Debug)]
struct AttemptOutcome {
    kind: AttemptKind,
    exit_code: i32,
    error_kind: &'static str,
    message: String,
    error: Option<Value>,
    tool: Option<&'static str>,
    data: Option<Value>,
    reported_inner: bool,
    stdout: Option<Vec<u8>>,
    stderr: Option<Vec<u8>>,
    truncated: bool,
    attempts: usize,
}

impl AttemptOutcome {
    fn ok(
        tool: Option<&'static str>,
        data: Option<Value>,
        stdout: Option<Vec<u8>>,
        stderr: Option<Vec<u8>>,
        truncated: bool,
    ) -> Self {
        Self {
            kind: AttemptKind::Ok,
            exit_code: 0,
            error_kind: "ok",
            message: String::new(),
            error: None,
            tool,
            data,
            reported_inner: false,
            stdout,
            stderr,
            truncated,
            attempts: 0,
        }
    }

    fn from_error(
        err: &FcmdError,
        tool: Option<&'static str>,
        data: Option<Value>,
        stdout: Option<Vec<u8>>,
        stderr: Option<Vec<u8>>,
        truncated: bool,
    ) -> Self {
        Self {
            kind: AttemptKind::Failed,
            exit_code: err.exit_code().as_i32(),
            error_kind: err.kind(),
            message: err.to_string(),
            error: Some(error_json(err)),
            tool,
            data,
            reported_inner: false,
            stdout,
            stderr,
            truncated,
            attempts: 0,
        }
    }

    fn failed_capture(
        tool: &'static str,
        exit_code: i32,
        error_kind: &'static str,
        message: String,
        error: Option<Value>,
    ) -> Self {
        let error = error.unwrap_or_else(|| error_object(error_kind, &message, None, None, None));
        Self {
            kind: AttemptKind::Failed,
            exit_code,
            error_kind,
            message,
            error: Some(error),
            tool: Some(tool),
            data: None,
            reported_inner: false,
            stdout: None,
            stderr: None,
            truncated: false,
            attempts: 0,
        }
    }

    fn failed_inner_reported(exit: ExitCode) -> Self {
        Self {
            kind: AttemptKind::Failed,
            exit_code: exit.as_i32(),
            error_kind: kind_for_exit_code(exit.as_i32()),
            message: format!("内层工具返回退出码 {}", exit.as_i32()),
            error: None,
            tool: None,
            data: None,
            reported_inner: true,
            stdout: None,
            stderr: None,
            truncated: false,
            attempts: 0,
        }
    }

    fn clap(exit_code: ExitCode) -> Self {
        Self {
            kind: AttemptKind::Clap(exit_code),
            exit_code: exit_code.as_i32(),
            error_kind: "failure",
            message: String::new(),
            error: None,
            tool: None,
            data: None,
            reported_inner: false,
            stdout: None,
            stderr: None,
            truncated: false,
            attempts: 0,
        }
    }
}

enum StepAttempt {
    Skipped(&'static str),
    PreError {
        argv: Vec<String>,
        outcome: AttemptOutcome,
    },
    Executed {
        argv: Vec<String>,
        outcome: AttemptOutcome,
    },
}

fn run_steps_json(
    ctx: &Ctx,
    printer: &Printer,
    command: &Command,
    steps: &[Step],
    extra: &[String],
) -> ToolResult {
    run_steps_engine(ctx, printer, command, steps, extra)
}

fn run_steps_text(ctx: &Ctx, command: &Command, steps: &[Step], extra: &[String]) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    run_steps_engine(ctx, &printer, command, steps, extra)
}

fn run_steps_engine(
    ctx: &Ctx,
    printer: &Printer,
    command: &Command,
    steps: &[Step],
    extra: &[String],
) -> ToolResult {
    check_args_placeholder(steps, extra, &command.name)?;
    let json_mode = printer.is_json();
    let total = steps.len();
    let mut outcomes: BTreeMap<String, StepState> = BTreeMap::new();
    let mut records: Vec<Value> = Vec::with_capacity(total);
    let mut ok_count = 0usize;
    let mut failed_count = 0usize;
    let mut skipped_count = 0usize;

    for (idx, step) in steps.iter().enumerate() {
        let index = idx + 1;
        let kind = step.kind().ok_or_else(|| {
            FcmdError::internal(format!(
                "命令 `{}` 第 {index} 步缺少 fcmd/exec",
                command.name
            ))
        })?;

        let attempt = 'step: {
            if let Some(condition) = &step.when {
                match eval_condition(condition, &outcomes) {
                    Ok(true) => {}
                    Ok(false) => break 'step StepAttempt::Skipped("condition"),
                    Err(err) => {
                        let argv = preview_step_argv(step, extra);
                        break 'step StepAttempt::PreError {
                            argv,
                            outcome: AttemptOutcome::from_error(
                                &err, None, None, None, None, false,
                            ),
                        };
                    }
                }
            }

            let resolved = resolve_inputs(step, kind, extra, &outcomes);
            let (argv, stdin) = match resolved {
                Ok(value) => value,
                Err(err) => {
                    let argv = preview_step_argv(step, extra);
                    break 'step StepAttempt::PreError {
                        argv,
                        outcome: AttemptOutcome::from_error(&err, None, None, None, None, false),
                    };
                }
            };

            let max_attempts = step
                .retry
                .as_ref()
                .map(|retry| retry.max_attempts as usize)
                .unwrap_or(1);
            let delay_ms = step.retry.as_ref().map(|retry| retry.delay_ms).unwrap_or(0);
            let mut attempts = 0usize;
            loop {
                attempts += 1;
                let mut outcome =
                    execute_step_once(ctx, step, kind, &argv, stdin.as_deref(), json_mode)?;
                if let AttemptKind::Clap(exit_code) = outcome.kind {
                    return Err(FcmdError::already_reported(exit_code));
                }
                if outcome.kind == AttemptKind::Failed && attempts < max_attempts {
                    if delay_ms > 0 {
                        std::thread::sleep(Duration::from_millis(delay_ms));
                    }
                    continue;
                }
                outcome.attempts = attempts;
                break 'step StepAttempt::Executed { argv, outcome };
            }
        };

        match attempt {
            StepAttempt::Skipped(reason) => {
                if let Some(id) = &step.id {
                    outcomes.insert(id.clone(), StepState::skipped());
                }
                records.push(skipped_step_record(index, step, extra, reason));
                skipped_count += 1;
                continue;
            }
            StepAttempt::PreError { argv, outcome } | StepAttempt::Executed { argv, outcome } => {
                let is_exec = kind == StepKind::Exec;
                if !json_mode && is_exec {
                    if !ctx.quiet
                        && let Some(bytes) = &outcome.stdout
                    {
                        let _ = io::stdout().write_all(bytes);
                        let _ = io::stdout().flush();
                    }
                    if let Some(bytes) = &outcome.stderr {
                        let _ = io::stderr().write_all(bytes);
                        let _ = io::stderr().flush();
                    }
                }

                records.push(executed_step_record(index, step, &argv, &outcome));
                let state = StepState {
                    status: match outcome.kind {
                        AttemptKind::Ok => StepStatus::Ok,
                        AttemptKind::Failed => StepStatus::Failed,
                        AttemptKind::Clap(_) => StepStatus::Failed,
                    },
                    exit_code: Some(outcome.exit_code),
                    stdout: outcome.stdout.clone(),
                    stderr: outcome.stderr.clone(),
                    truncated: outcome.truncated,
                };
                if let Some(id) = &step.id {
                    outcomes.insert(id.clone(), state);
                }

                match outcome.kind {
                    AttemptKind::Ok => {
                        ok_count += 1;
                    }
                    AttemptKind::Clap(_) => {
                        return Err(FcmdError::internal("clap 结果不应进入步骤汇总"));
                    }
                    AttemptKind::Failed => {
                        failed_count += 1;
                        if step.allow_failure.unwrap_or(false) {
                            if !json_mode && is_exec {
                                printer.fail(format!(
                                    "命令 `{}` 第 {index} 步失败（allow_failure）：{}",
                                    command.name, outcome.message
                                ));
                            }
                            continue;
                        }
                        if json_mode {
                            for (skip_idx, skip_step) in steps.iter().enumerate().skip(idx + 1) {
                                records.push(skipped_step_record(
                                    skip_idx + 1,
                                    skip_step,
                                    extra,
                                    "upstream-failed",
                                ));
                            }
                        }
                        let outer_message = format!(
                            "命令 `{}` 第 {index} 步失败：{}",
                            command.name, outcome.message
                        );
                        if !json_mode && outcome.reported_inner {
                            return Err(FcmdError::already_reported(exit_code_from_i32(
                                outcome.exit_code,
                            )));
                        }
                        return Err(step_failed_error(
                            outcome.error_kind,
                            outer_message,
                            Value::Array(records),
                        ));
                    }
                }
            }
        }
    }

    if json_mode {
        printer.data(&json!({
            "action": "run",
            "name": command.name.as_str(),
            "source": command.source.as_str(),
            "steps": records,
            "summary": {
                "total": total,
                "ok": ok_count,
                "failed": failed_count,
                "skipped": skipped_count,
            },
        }));
    }
    Ok(())
}

fn execute_step_once(
    ctx: &Ctx,
    step: &Step,
    kind: StepKind,
    argv: &[String],
    stdin: Option<&[u8]>,
    json_mode: bool,
) -> Result<AttemptOutcome, FcmdError> {
    match kind {
        StepKind::Fcmd => {
            if json_mode {
                Ok(match crate::run_embedded_capture(ctx, argv) {
                    crate::EmbeddedCapture::Ok { tool, data } => {
                        AttemptOutcome::ok(Some(tool), Some(data), None, None, false)
                    }
                    crate::EmbeddedCapture::Failed {
                        tool,
                        exit_code,
                        kind,
                        message,
                        error,
                    } => AttemptOutcome::failed_capture(
                        tool,
                        exit_code.as_i32(),
                        kind,
                        message,
                        error,
                    ),
                    crate::EmbeddedCapture::Clap { exit_code } => AttemptOutcome::clap(exit_code),
                })
            } else {
                match crate::run_embedded(ctx, argv) {
                    Ok(()) => Ok(AttemptOutcome::ok(None, None, None, None, false)),
                    Err(err) => {
                        if let Some(exit) = err.reported_exit() {
                            if exit == ExitCode::Ok {
                                Ok(AttemptOutcome::ok(None, None, None, None, false))
                            } else if exit == ExitCode::Usage {
                                Ok(AttemptOutcome::clap(ExitCode::Usage))
                            } else {
                                Ok(AttemptOutcome::failed_inner_reported(exit))
                            }
                        } else {
                            Err(err)
                        }
                    }
                }
            }
        }
        StepKind::Exec => run_exec_once(step, argv, stdin),
    }
}

fn run_exec_once(
    step: &Step,
    argv: &[String],
    stdin: Option<&[u8]>,
) -> Result<AttemptOutcome, FcmdError> {
    let Some(program) = argv.first() else {
        return Err(FcmdError::internal("exec 步骤缺少程序名"));
    };
    let timeout_ms = step.timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS);
    let mut command = std::process::Command::new(program);
    command.args(&argv[1..]);
    match fcmd_core::process::output_limited(
        &mut command,
        Duration::from_millis(timeout_ms),
        EXEC_CAPTURE_LIMIT,
        stdin,
    ) {
        Err(err) => {
            let error = FcmdError::precondition(format!("启动外部程序 `{program}` 失败：{err}"))
                .with_code("cmd.external-spawn-failed")
                .with_hint("确认程序存在且可执行，或改成绝对路径后重试");
            Ok(AttemptOutcome::from_error(
                &error,
                Some("exec"),
                None,
                None,
                None,
                false,
            ))
        }
        Ok(output) => {
            let data = json!({
                "stdout": String::from_utf8_lossy(&output.stdout),
                "stderr": String::from_utf8_lossy(&output.stderr),
                "program_exit_code": output.code,
                "timed_out": output.timed_out,
                "truncated": output.truncated,
            });
            let stdout = Some(output.stdout.clone());
            let stderr = Some(output.stderr.clone());
            if output.timed_out {
                let error =
                    FcmdError::failure(format!("外部程序 `{program}` 超时（{timeout_ms} ms）"))
                        .with_code("cmd.external-timeout")
                        .with_hint("调大 timeout_ms 或检查外部程序是否卡住后重试");
                Ok(AttemptOutcome::from_error(
                    &error,
                    Some("exec"),
                    Some(data),
                    stdout,
                    stderr,
                    output.truncated,
                ))
            } else if output.code == Some(0) {
                Ok(AttemptOutcome::ok(
                    Some("exec"),
                    Some(data),
                    stdout,
                    stderr,
                    output.truncated,
                ))
            } else {
                let detail = match output.code {
                    Some(code) => format!("退出码 {code}"),
                    None => "被信号终止".to_string(),
                };
                let error = FcmdError::failure(format!("外部程序 `{program}` {detail}"))
                    .with_code("cmd.external-failed")
                    .with_hint("检查外部程序的退出码与 stderr 后修复命令或重试");
                Ok(AttemptOutcome::from_error(
                    &error,
                    Some("exec"),
                    Some(data),
                    stdout,
                    stderr,
                    output.truncated,
                ))
            }
        }
    }
}

fn resolve_inputs(
    step: &Step,
    kind: StepKind,
    extra: &[String],
    outcomes: &BTreeMap<String, StepState>,
) -> Result<(Vec<String>, Option<Vec<u8>>), FcmdError> {
    let source = step
        .argv()
        .ok_or_else(|| FcmdError::internal("步骤缺少 fcmd 或 exec"))?;
    let argv = resolve_argv(source, extra, outcomes)?;
    let stdin = if kind == StepKind::Exec {
        resolve_stdin(step, outcomes)?
    } else {
        None
    };
    Ok((argv, stdin))
}

fn resolve_argv(
    argv: &[String],
    extra: &[String],
    outcomes: &BTreeMap<String, StepState>,
) -> Result<Vec<String>, FcmdError> {
    let mut resolved = Vec::new();
    for token in argv {
        if token == ARGS_PLACEHOLDER {
            resolved.extend(extra.iter().cloned());
            continue;
        }
        if let Some((id, field)) = parse_step_ref(token) {
            let state = outcomes
                .get(id)
                .filter(|state| state.status == StepStatus::Ok)
                .ok_or_else(|| step_value_unavailable(id))?;
            if state.truncated {
                return Err(step_output_invalid(id, "输出超过 1 MiB 捕获上限，已截断"));
            }
            let bytes = match field {
                "stdout" => state.stdout.as_deref(),
                "stderr" => state.stderr.as_deref(),
                _ => None,
            }
            .unwrap_or(&[]);
            let text = std::str::from_utf8(bytes)
                .map_err(|_| step_output_invalid(id, "输出不是合法 UTF-8"))?;
            resolved.push(trim_trailing_newlines(text).to_string());
            continue;
        }
        resolved.push(token.clone());
    }
    Ok(resolved)
}

fn resolve_stdin(
    step: &Step,
    outcomes: &BTreeMap<String, StepState>,
) -> Result<Option<Vec<u8>>, FcmdError> {
    let Some(reference) = &step.stdin else {
        return Ok(None);
    };
    let id = parse_stdin_ref(reference)
        .ok_or_else(|| FcmdError::internal("stdin 引用格式未通过加载校验"))?;
    let state = outcomes
        .get(id)
        .filter(|state| state.status == StepStatus::Ok)
        .ok_or_else(|| step_value_unavailable(id))?;
    if state.truncated {
        return Err(step_output_invalid(id, "输出超过 1 MiB 捕获上限，已截断"));
    }
    Ok(Some(state.stdout.clone().unwrap_or_default()))
}

fn eval_condition(
    condition: &Condition,
    outcomes: &BTreeMap<String, StepState>,
) -> Result<bool, FcmdError> {
    let Some(state) = outcomes.get(&condition.step) else {
        return Err(FcmdError::internal(format!(
            "when 引用的步骤 `{}` 没有运行记录",
            condition.step
        )));
    };
    if state.status == StepStatus::Skipped {
        return Ok(false);
    }
    match condition.field.as_str() {
        "exit_code" => {
            let actual = state.exit_code.unwrap_or(0) as i64;
            let ConditionValue::Int(expected) = &condition.value else {
                return Err(FcmdError::internal("exit_code 条件值不是整数"));
            };
            Ok(match condition.op.as_str() {
                "eq" => actual == *expected,
                "ne" => actual != *expected,
                _ => false,
            })
        }
        "stdout" | "stderr" => {
            let text = state_text(state, &condition.field, &condition.step)?;
            let ConditionValue::Text(expected) = &condition.value else {
                return Err(FcmdError::internal("文本条件值不是字符串"));
            };
            Ok(match condition.op.as_str() {
                "eq" => text == *expected,
                "ne" => text != *expected,
                "contains" => text.contains(expected.as_str()),
                "starts_with" => text.starts_with(expected.as_str()),
                "ends_with" => text.ends_with(expected.as_str()),
                _ => false,
            })
        }
        _ => Err(FcmdError::internal("when 条件字段未通过加载校验")),
    }
}

fn state_text(state: &StepState, field: &str, id: &str) -> Result<String, FcmdError> {
    if state.truncated {
        return Err(step_output_invalid(id, "输出超过 1 MiB 捕获上限，已截断"));
    }
    let bytes = match field {
        "stdout" => state.stdout.as_deref(),
        "stderr" => state.stderr.as_deref(),
        _ => None,
    }
    .unwrap_or(&[]);
    let text =
        std::str::from_utf8(bytes).map_err(|_| step_output_invalid(id, "输出不是合法 UTF-8"))?;
    Ok(trim_trailing_newlines(text).to_string())
}

fn trim_trailing_newlines(text: &str) -> &str {
    text.trim_end_matches(['\r', '\n'])
}

fn parse_step_ref(token: &str) -> Option<(&str, &str)> {
    let rest = token.strip_prefix("{steps.")?;
    let rest = rest.strip_suffix('}')?;
    let (id, field) = rest.split_once('.')?;
    if field == "stdout" || field == "stderr" {
        Some((id, field))
    } else {
        None
    }
}

fn parse_stdin_ref(reference: &str) -> Option<&str> {
    let (id, field) = parse_step_ref(reference)?;
    if field == "stdout" { Some(id) } else { None }
}

fn preview_step_argv(step: &Step, extra: &[String]) -> Vec<String> {
    step.argv()
        .map(|argv| preview_tokens(argv, extra))
        .unwrap_or_default()
}

fn executed_step_record(
    index: usize,
    step: &Step,
    argv: &[String],
    outcome: &AttemptOutcome,
) -> Value {
    let mut map = Map::new();
    map.insert("index".to_string(), json!(index));
    if let Some(id) = &step.id {
        map.insert("id".to_string(), json!(id));
    }
    if step.fcmd.is_some() {
        map.insert("fcmd".to_string(), json!(argv));
    } else {
        map.insert("exec".to_string(), json!(argv));
    }
    if let Some(tool) = outcome.tool {
        map.insert("tool".to_string(), json!(tool));
    }
    map.insert(
        "status".to_string(),
        json!(if outcome.kind == AttemptKind::Ok {
            "ok"
        } else {
            "failed"
        }),
    );
    map.insert("attempts".to_string(), json!(outcome.attempts));
    map.insert("exit_code".to_string(), json!(outcome.exit_code));
    if let Some(data) = &outcome.data {
        map.insert("data".to_string(), data.clone());
    }
    if let Some(error) = &outcome.error {
        map.insert("error".to_string(), error.clone());
    }
    Value::Object(map)
}

fn skipped_step_record(index: usize, step: &Step, extra: &[String], reason: &str) -> Value {
    let mut map = Map::new();
    map.insert("index".to_string(), json!(index));
    if let Some(id) = &step.id {
        map.insert("id".to_string(), json!(id));
    }
    if let Some(fcmd) = &step.fcmd {
        map.insert("fcmd".to_string(), json!(preview_tokens(fcmd, extra)));
    } else if let Some(exec) = &step.exec {
        map.insert("exec".to_string(), json!(preview_tokens(exec, extra)));
    }
    map.insert("status".to_string(), json!("skipped"));
    map.insert("reason".to_string(), json!(reason));
    Value::Object(map)
}

fn error_object(
    kind: &str,
    message: &str,
    code: Option<&str>,
    hint: Option<&str>,
    details: Option<&Value>,
) -> Value {
    let mut map = Map::new();
    map.insert("kind".to_string(), json!(kind));
    map.insert("message".to_string(), json!(message));
    if let Some(code) = code {
        map.insert("code".to_string(), json!(code));
    }
    if let Some(hint) = hint {
        map.insert("hint".to_string(), json!(hint));
    }
    if let Some(details) = details {
        map.insert("details".to_string(), details.clone());
    }
    Value::Object(map)
}

fn error_json(err: &FcmdError) -> Value {
    error_object(
        err.kind(),
        &err.to_string(),
        err.code(),
        err.hint(),
        err.details(),
    )
}

fn kind_for_exit_code(code: i32) -> &'static str {
    match code {
        3 => "precondition",
        4 => "data",
        5 => "check_failed",
        70 => "internal",
        _ => "failure",
    }
}

fn exit_code_from_i32(code: i32) -> ExitCode {
    match code {
        0 => ExitCode::Ok,
        2 => ExitCode::Usage,
        3 => ExitCode::Precondition,
        4 => ExitCode::Data,
        5 => ExitCode::CheckFailed,
        70 => ExitCode::Internal,
        _ => ExitCode::Failure,
    }
}

fn step_value_unavailable(id: &str) -> FcmdError {
    FcmdError::data(format!(
        "无法引用步骤 `{id}` 的值：该步骤未成功执行或不可用"
    ))
    .with_code("cmd.step-value-unavailable")
    .with_hint("只引用已成功执行且声明了 id 的前置 exec 步骤")
}

fn step_output_invalid(id: &str, detail: &str) -> FcmdError {
    FcmdError::data(format!("无法引用步骤 `{id}` 的输出：{detail}"))
        .with_code("cmd.step-output-invalid")
        .with_hint("确保引用步骤的输出是合法 UTF-8 且未超过 1 MiB 捕获上限")
}

fn step_failed_error(kind: &str, message: String, details: serde_json::Value) -> FcmdError {
    let error = match kind {
        "precondition" => FcmdError::precondition(message),
        "data" => FcmdError::data(message),
        "check_failed" => FcmdError::check_failed(message),
        "internal" => FcmdError::internal(message),
        _ => FcmdError::failure(message),
    };
    error
        .with_details(details)
        .with_code("cmd.step-failed")
        .with_hint("查看 error.details 中失败步骤的输出并修复后重试")
}

fn unknown_command_error(name: &str) -> FcmdError {
    FcmdError::data(format!("命令 `{name}` 不存在"))
        .with_code("cmd.unknown-command")
        .with_hint("先用 fcmd cmd list 查看已有自定义命令")
}

fn load_library(home: &Path) -> Result<Loaded, FcmdError> {
    let tools = tool_sets();
    let mut loaded = Loaded {
        commands: BTreeMap::new(),
        problems: Vec::new(),
    };

    let aggregate_path = home.join(COMMANDS_FILE);
    match fs::metadata(&aggregate_path) {
        Ok(meta) if meta.is_dir() => {
            return Err(invalid_path_error(
                &aggregate_path,
                "commands.yaml 必须是普通文件，不能是目录",
            ));
        }
        Ok(_) => {
            let bytes =
                fs::read(&aggregate_path).map_err(|err| read_error(&aggregate_path, &err))?;
            load_aggregate(&bytes, &tools, &mut loaded);
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(read_error(&aggregate_path, &err)),
    }

    let dir_path = home.join(COMMANDS_DIR);
    match fs::metadata(&dir_path) {
        Ok(meta) if !meta.is_dir() => {
            return Err(invalid_path_error(
                &dir_path,
                "commands 必须是目录，不能是普通文件",
            ));
        }
        Ok(_) => load_dir(&dir_path, &tools, &mut loaded)?,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(read_error(&dir_path, &err)),
    }

    Ok(loaded)
}

fn load_aggregate(bytes: &[u8], tools: &ToolSets, loaded: &mut Loaded) {
    let source = COMMANDS_FILE;
    let Some(text) = decode_utf8(bytes, source, &mut loaded.problems) else {
        return;
    };
    let Some(document) = parse_yaml(text, source, true, &mut loaded.problems) else {
        return;
    };
    let YamlValue::Mapping(mapping) = &document else {
        loaded.problems.push(Problem::new(
            source,
            None,
            "invalid-schema",
            "顶层必须是包含 commands 的映射",
        ));
        return;
    };

    let mut commands_value = None;
    for (key, value) in mapping {
        match yaml_str(key) {
            Some("commands") => commands_value = Some(value),
            Some(other) => loaded.problems.push(Problem::new(
                source,
                None,
                "invalid-schema",
                format!("未知顶层字段 `{other}`"),
            )),
            None => loaded.problems.push(Problem::new(
                source,
                None,
                "invalid-schema",
                "顶层字段名必须是字符串",
            )),
        }
    }
    let Some(commands_value) = commands_value else {
        loaded.problems.push(Problem::new(
            source,
            None,
            "invalid-schema",
            "缺少 commands 字段",
        ));
        return;
    };
    let YamlValue::Mapping(commands) = commands_value else {
        loaded.problems.push(Problem::new(
            source,
            None,
            "invalid-schema",
            "commands 必须是映射",
        ));
        return;
    };

    for (key, value) in commands {
        let Some(raw_name) = yaml_str(key) else {
            loaded.problems.push(Problem::new(
                source,
                None,
                "invalid-name",
                "命令名必须是字符串",
            ));
            continue;
        };
        let name = raw_name.to_string();
        if !validate_name(&name, source, tools, &mut loaded.problems) {
            continue;
        }
        let Some(body) = parse_body(value, source, &name, tools, &mut loaded.problems) else {
            continue;
        };
        insert_command(
            loaded,
            Command {
                name,
                description: body.description,
                source: source.to_string(),
                fcmd: body.fcmd,
                steps: body.steps,
            },
        );
    }
}

fn load_dir(dir: &Path, tools: &ToolSets, loaded: &mut Loaded) -> Result<(), FcmdError> {
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    for entry in fs::read_dir(dir).map_err(|err| read_error(dir, &err))? {
        let entry = entry.map_err(|err| read_error(dir, &err))?;
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str().map(str::to_string) else {
            loaded.problems.push(Problem::new(
                format!("{COMMANDS_DIR}/{}", file_name.to_string_lossy()),
                None,
                "invalid-name",
                "命令文件名必须是 UTF-8 字符串",
            ));
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let is_file = fs::metadata(&path)
            .map(|meta| meta.is_file())
            .unwrap_or(false);
        if !is_file {
            continue;
        }
        let is_yaml = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("yaml"));
        if !is_yaml {
            continue;
        }
        files.push((name, path));
    }
    files.sort_by(|left, right| left.0.cmp(&right.0));

    for (filename, path) in files {
        let source = format!("{COMMANDS_DIR}/{filename}");
        let stem = path
            .file_stem()
            .and_then(|value| value.to_str())
            .unwrap_or("")
            .to_string();
        let bytes = fs::read(&path).map_err(|err| read_error(&path, &err))?;
        let Some(text) = decode_utf8(&bytes, &source, &mut loaded.problems) else {
            continue;
        };
        let Some(document) = parse_yaml(text, &source, false, &mut loaded.problems) else {
            continue;
        };
        if !validate_name(&stem, &source, tools, &mut loaded.problems) {
            continue;
        }
        let Some(body) = parse_body(&document, &source, &stem, tools, &mut loaded.problems) else {
            continue;
        };
        insert_command(
            loaded,
            Command {
                name: stem,
                description: body.description,
                source,
                fcmd: body.fcmd,
                steps: body.steps,
            },
        );
    }
    Ok(())
}

fn decode_utf8<'a>(bytes: &'a [u8], source: &str, problems: &mut Vec<Problem>) -> Option<&'a str> {
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text),
        Err(_) => {
            problems.push(Problem::new(
                source,
                None,
                "invalid-utf8",
                "文件不是合法 UTF-8",
            ));
            None
        }
    }
}

fn parse_yaml(
    text: &str,
    source: &str,
    aggregate: bool,
    problems: &mut Vec<Problem>,
) -> Option<YamlValue> {
    match serde_yaml_ng::from_str::<YamlValue>(common::strip_bom(text)) {
        Ok(value) => Some(value),
        Err(err) => {
            let raw = err.to_string();
            let (rule, message) = if raw.contains("duplicate entry") {
                let schema_key = [
                    "commands",
                    "description",
                    "fcmd",
                    "steps",
                    "id",
                    "exec",
                    "stdin",
                    "timeout_ms",
                    "when",
                    "retry",
                    "allow_failure",
                    "step",
                    "field",
                    "op",
                    "value",
                    "max_attempts",
                    "delay_ms",
                ]
                .iter()
                .any(|key| raw.contains(&format!("with key \"{key}\"")));
                if aggregate && !schema_key {
                    ("duplicate-name", format!("命令名重复：{raw}"))
                } else {
                    ("invalid-schema", format!("字段重复：{raw}"))
                }
            } else {
                ("invalid-yaml", format!("不是合法 YAML：{raw}"))
            };
            problems.push(Problem::new(source, None, rule, message));
            None
        }
    }
}

fn validate_name(name: &str, source: &str, tools: &ToolSets, problems: &mut Vec<Problem>) -> bool {
    if !valid_name(name) {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-name",
            format!("命令名 `{name}` 不合法：需匹配 ^[a-z][a-z0-9_-]{{0,31}}$"),
        ));
        return false;
    }
    if tools.reserved.contains(name) {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "reserved-name",
            format!("命令名 `{name}` 与内置工具、可见别名或 help 重名"),
        ));
        return false;
    }
    true
}

fn parse_body(
    value: &YamlValue,
    source: &str,
    name: &str,
    tools: &ToolSets,
    problems: &mut Vec<Problem>,
) -> Option<CommandBody> {
    let before = problems.len();
    let YamlValue::Mapping(mapping) = value else {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 必须是映射"),
        ));
        return None;
    };

    let mut description = None;
    let mut fcmd_value = None;
    let mut steps_value = None;
    for (key, value) in mapping {
        let Some(field) = yaml_str(key) else {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 的字段名必须是字符串"),
            ));
            continue;
        };
        match field {
            "description" => match yaml_str(value) {
                Some(text) => {
                    if text.contains('\n') || text.contains('\r') {
                        problems.push(Problem::new(
                            source,
                            Some(name.to_string()),
                            "invalid-schema",
                            format!("命令 `{name}` 的 description 必须是单行文本"),
                        ));
                    } else {
                        let trimmed = text.trim();
                        description = if trimmed.is_empty() {
                            None
                        } else {
                            Some(trimmed.to_string())
                        };
                    }
                }
                None => problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!("命令 `{name}` 的 description 必须是字符串"),
                )),
            },
            "fcmd" => {
                if fcmd_value.replace(value).is_some() {
                    problems.push(Problem::new(
                        source,
                        Some(name.to_string()),
                        "invalid-schema",
                        format!("命令 `{name}` 重复定义 fcmd 字段"),
                    ));
                }
            }
            "steps" => {
                if steps_value.replace(value).is_some() {
                    problems.push(Problem::new(
                        source,
                        Some(name.to_string()),
                        "invalid-schema",
                        format!("命令 `{name}` 重复定义 steps 字段"),
                    ));
                }
            }
            other => problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 含未知字段 `{other}`"),
            )),
        }
    }

    let (fcmd, steps) = match (fcmd_value, steps_value) {
        (Some(_), Some(_)) => {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 不能同时定义 fcmd 与 steps 字段"),
            ));
            return None;
        }
        (None, None) => {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 缺少 fcmd 或 steps 字段"),
            ));
            return None;
        }
        (Some(value), None) => {
            let argv = parse_argv(value, source, name, "fcmd", problems)?;
            validate_target(&argv, source, name, None, tools, problems);
            (Some(argv), None)
        }
        (None, Some(value)) => {
            let steps = parse_steps(value, source, name, tools, problems)?;
            (None, Some(steps))
        }
    };
    if problems.len() > before {
        return None;
    }
    Some(CommandBody {
        description,
        fcmd,
        steps,
    })
}

fn parse_steps(
    value: &YamlValue,
    source: &str,
    name: &str,
    tools: &ToolSets,
    problems: &mut Vec<Problem>,
) -> Option<Vec<Step>> {
    let before = problems.len();
    let YamlValue::Sequence(items) = value else {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的 steps 必须是数组"),
        ));
        return None;
    };
    if items.is_empty() {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的 steps 不能为空数组"),
        ));
        return None;
    }
    let mut steps = Vec::with_capacity(items.len());
    let mut seen: BTreeMap<String, StepKind> = BTreeMap::new();
    for (index, item) in items.iter().enumerate() {
        let step_no = index + 1;
        if let Some(step) = parse_step(item, source, name, step_no, tools, &seen, problems) {
            if let (Some(id), Some(kind)) = (&step.id, step.kind()) {
                seen.insert(id.clone(), kind);
            }
            steps.push(step);
        }
    }
    if problems.len() > before {
        None
    } else {
        Some(steps)
    }
}

#[allow(clippy::too_many_arguments)]
fn parse_step(
    value: &YamlValue,
    source: &str,
    name: &str,
    step_no: usize,
    tools: &ToolSets,
    seen: &BTreeMap<String, StepKind>,
    problems: &mut Vec<Problem>,
) -> Option<Step> {
    let before = problems.len();
    let YamlValue::Mapping(mapping) = value else {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的第 {step_no} 步必须是映射"),
        ));
        return None;
    };
    let mut id_value = None;
    let mut fcmd_value = None;
    let mut exec_value = None;
    let mut stdin_value = None;
    let mut timeout_value = None;
    let mut when_value = None;
    let mut retry_value = None;
    let mut allow_value = None;
    for (key, value) in mapping {
        let Some(field) = yaml_str(key) else {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 的第 {step_no} 步字段名必须是字符串"),
            ));
            continue;
        };
        let slot = match field {
            "id" => &mut id_value,
            "fcmd" => &mut fcmd_value,
            "exec" => &mut exec_value,
            "stdin" => &mut stdin_value,
            "timeout_ms" => &mut timeout_value,
            "when" => &mut when_value,
            "retry" => &mut retry_value,
            "allow_failure" => &mut allow_value,
            other => {
                problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!("命令 `{name}` 的第 {step_no} 步含未知字段 `{other}`"),
                ));
                continue;
            }
        };
        if slot.replace(value).is_some() {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 的第 {step_no} 步重复定义 {field} 字段"),
            ));
        }
    }

    let id = if let Some(raw) = id_value {
        match yaml_str(raw) {
            Some(text) if valid_name(text) => {
                if seen.contains_key(text) {
                    problems.push(Problem::new(
                        source,
                        Some(name.to_string()),
                        "invalid-schema",
                        format!("命令 `{name}` 的第 {step_no} 步 id `{text}` 与前面步骤重复"),
                    ));
                    None
                } else {
                    Some(text.to_string())
                }
            }
            Some(text) => {
                problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!(
                        "命令 `{name}` 的第 {step_no} 步 id `{text}` 不合法：需匹配 ^[a-z][a-z0-9_-]{{0,31}}$"
                    ),
                ));
                None
            }
            None => {
                problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!("命令 `{name}` 的第 {step_no} 步 id 必须是字符串"),
                ));
                None
            }
        }
    } else {
        None
    };

    let (fcmd, exec, kind) = match (fcmd_value, exec_value) {
        (Some(_), Some(_)) => {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 的第 {step_no} 步不能同时定义 fcmd 与 exec"),
            ));
            (None, None, None)
        }
        (None, None) => {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 的第 {step_no} 步缺少 fcmd 或 exec 字段"),
            ));
            (None, None, None)
        }
        (Some(raw), None) => {
            let label = format!("第 {step_no} 步 fcmd");
            let argv = parse_argv(raw, source, name, &label, problems);
            if let Some(argv) = &argv {
                if let Some(target) = argv.first()
                    && is_placeholder_program(target)
                {
                    problems.push(Problem::new(
                        source,
                        Some(name.to_string()),
                        "invalid-schema",
                        format!(
                            "命令 `{name}` 的第 {step_no} 步 fcmd 第 1 项必须是工具名，不能是占位符：`{target}`"
                        ),
                    ));
                } else {
                    validate_target(argv, source, name, Some(step_no), tools, problems);
                }
                validate_step_placeholders(argv, source, name, step_no, seen, problems);
            }
            let kind = argv.as_ref().map(|_| StepKind::Fcmd);
            (argv, None, kind)
        }
        (None, Some(raw)) => {
            let label = format!("第 {step_no} 步 exec");
            let argv = parse_argv(raw, source, name, &label, problems);
            if let Some(argv) = &argv {
                if let Some(program) = argv.first()
                    && is_placeholder_program(program)
                {
                    problems.push(Problem::new(
                        source,
                        Some(name.to_string()),
                        "invalid-schema",
                        format!(
                            "命令 `{name}` 的第 {step_no} 步 exec 程序名不能是占位符：`{program}`"
                        ),
                    ));
                }
                validate_step_placeholders(argv, source, name, step_no, seen, problems);
            }
            let kind = argv.as_ref().map(|_| StepKind::Exec);
            (None, argv, kind)
        }
    };

    let timeout_ms = match timeout_value {
        Some(raw) => match kind {
            Some(StepKind::Fcmd) => {
                problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!("命令 `{name}` 的第 {step_no} 步 timeout_ms 仅 exec 步骤可用"),
                ));
                None
            }
            Some(StepKind::Exec) => match yaml_u64(raw) {
                Some(value) if (1..=MAX_TIMEOUT_MS).contains(&value) => Some(value),
                _ => {
                    problems.push(Problem::new(
                        source,
                        Some(name.to_string()),
                        "invalid-schema",
                        format!(
                            "命令 `{name}` 的第 {step_no} 步 timeout_ms 必须是 1..={MAX_TIMEOUT_MS} 的整数"
                        ),
                    ));
                    None
                }
            },
            None => None,
        },
        None => None,
    };

    let stdin = match stdin_value {
        Some(raw) => match kind {
            Some(StepKind::Fcmd) => {
                problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!("命令 `{name}` 的第 {step_no} 步 stdin 仅 exec 步骤可用"),
                ));
                None
            }
            Some(StepKind::Exec) => match yaml_str(raw) {
                Some(reference) => match parse_stdin_ref(reference) {
                    Some(id) => match seen.get(id) {
                        Some(StepKind::Exec) => Some(reference.to_string()),
                        Some(StepKind::Fcmd) => {
                            problems.push(Problem::new(
                                source,
                                Some(name.to_string()),
                                "invalid-schema",
                                format!(
                                    "命令 `{name}` 的第 {step_no} 步 stdin 只能引用前置 exec 步骤 `{id}` 的输出"
                                ),
                            ));
                            None
                        }
                        None => {
                            problems.push(Problem::new(
                                source,
                                Some(name.to_string()),
                                "invalid-schema",
                                format!(
                                    "命令 `{name}` 的第 {step_no} 步 stdin 引用了未声明或更晚的步骤 id `{id}`"
                                ),
                            ));
                            None
                        }
                    },
                    None => {
                        problems.push(Problem::new(
                            source,
                            Some(name.to_string()),
                            "invalid-schema",
                            format!(
                                "命令 `{name}` 的第 {step_no} 步 stdin 必须是 {{steps.<id>.stdout}} 形式的完整占位符"
                            ),
                        ));
                        None
                    }
                },
                None => {
                    problems.push(Problem::new(
                        source,
                        Some(name.to_string()),
                        "invalid-schema",
                        format!("命令 `{name}` 的第 {step_no} 步 stdin 必须是字符串"),
                    ));
                    None
                }
            },
            None => None,
        },
        None => None,
    };

    let when =
        when_value.and_then(|raw| parse_condition(raw, source, name, step_no, seen, problems));
    let retry = retry_value.and_then(|raw| parse_retry(raw, source, name, step_no, problems));
    let allow_failure = match allow_value {
        Some(raw) => match raw {
            YamlValue::Bool(value) => Some(*value),
            _ => {
                problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!("命令 `{name}` 的第 {step_no} 步 allow_failure 必须是布尔值"),
                ));
                None
            }
        },
        None => None,
    };

    if problems.len() > before {
        return None;
    }
    Some(Step {
        id,
        fcmd,
        exec,
        stdin,
        timeout_ms,
        when,
        retry,
        allow_failure,
    })
}

fn is_placeholder_program(program: &str) -> bool {
    program.contains(ARGS_PLACEHOLDER) || program.contains("{steps.")
}

fn validate_step_placeholders(
    argv: &[String],
    source: &str,
    name: &str,
    step_no: usize,
    seen: &BTreeMap<String, StepKind>,
    problems: &mut Vec<Problem>,
) {
    for (idx, token) in argv.iter().enumerate().skip(1) {
        if token == ARGS_PLACEHOLDER || !token.contains("{steps.") {
            continue;
        }
        let Some((id, _field)) = parse_step_ref(token) else {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!(
                    "命令 `{name}` 的第 {step_no} 步第 {} 项占位符必须独占一个 argv 元素且格式为 {{steps.<id>.stdout}} 或 {{steps.<id>.stderr}}",
                    idx + 1
                ),
            ));
            continue;
        };
        match seen.get(id) {
            Some(StepKind::Exec) => {}
            Some(StepKind::Fcmd) => problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 的第 {step_no} 步只能引用前置 exec 步骤 `{id}` 的输出"),
            )),
            None => problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 的第 {step_no} 步引用了未声明或更晚的步骤 id `{id}`"),
            )),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn parse_condition(
    value: &YamlValue,
    source: &str,
    name: &str,
    step_no: usize,
    seen: &BTreeMap<String, StepKind>,
    problems: &mut Vec<Problem>,
) -> Option<Condition> {
    let before = problems.len();
    let YamlValue::Mapping(mapping) = value else {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的第 {step_no} 步 when 必须是映射"),
        ));
        return None;
    };
    let mut step_value = None;
    let mut field_value = None;
    let mut op_value = None;
    let mut val_value = None;
    for (key, value) in mapping {
        let Some(field) = yaml_str(key) else {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 的第 {step_no} 步 when 字段名必须是字符串"),
            ));
            continue;
        };
        let slot = match field {
            "step" => &mut step_value,
            "field" => &mut field_value,
            "op" => &mut op_value,
            "value" => &mut val_value,
            other => {
                problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!("命令 `{name}` 的第 {step_no} 步 when 含未知字段 `{other}`"),
                ));
                continue;
            }
        };
        if slot.replace(value).is_some() {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 的第 {step_no} 步 when 重复定义 {field} 字段"),
            ));
        }
    }
    let Some(step_id) = step_value.and_then(yaml_str) else {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的第 {step_no} 步 when 需要字符串 step 字段"),
        ));
        return None;
    };
    let Some(field) = field_value.and_then(yaml_str) else {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的第 {step_no} 步 when 需要字符串 field 字段"),
        ));
        return None;
    };
    let Some(op) = op_value.and_then(yaml_str) else {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的第 {step_no} 步 when 需要字符串 op 字段"),
        ));
        return None;
    };
    let Some(raw_value) = val_value else {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的第 {step_no} 步 when 缺少 value 字段"),
        ));
        return None;
    };
    match seen.get(step_id) {
        None => problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的第 {step_no} 步 when 引用了未声明或更晚的步骤 id `{step_id}`"),
        )),
        Some(StepKind::Fcmd) if field == "stdout" || field == "stderr" => {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!(
                    "命令 `{name}` 的第 {step_no} 步 when 的 {field} 只能引用 exec 步骤 `{step_id}`"
                ),
            ));
        }
        Some(_) => {}
    }
    let condition_value = match field {
        "exit_code" => {
            if op != "eq" && op != "ne" {
                problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!("命令 `{name}` 的第 {step_no} 步 when 在 exit_code 字段只支持 eq/ne"),
                ));
            }
            match yaml_i64(raw_value) {
                Some(value) => Some(ConditionValue::Int(value)),
                None => {
                    problems.push(Problem::new(
                        source,
                        Some(name.to_string()),
                        "invalid-schema",
                        format!(
                            "命令 `{name}` 的第 {step_no} 步 when 在 exit_code 字段的 value 必须是整数"
                        ),
                    ));
                    None
                }
            }
        }
        "stdout" | "stderr" => {
            if !matches!(op, "eq" | "ne" | "contains" | "starts_with" | "ends_with") {
                problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!(
                        "命令 `{name}` 的第 {step_no} 步 when 在 {field} 字段只支持 eq/ne/contains/starts_with/ends_with"
                    ),
                ));
            }
            match yaml_str(raw_value) {
                Some(text) => Some(ConditionValue::Text(text.to_string())),
                None => {
                    problems.push(Problem::new(
                        source,
                        Some(name.to_string()),
                        "invalid-schema",
                        format!(
                            "命令 `{name}` 的第 {step_no} 步 when 在 {field} 字段的 value 必须是字符串"
                        ),
                    ));
                    None
                }
            }
        }
        other => {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!(
                    "命令 `{name}` 的第 {step_no} 步 when 的 field `{other}` 不合法：只能是 exit_code/stdout/stderr"
                ),
            ));
            None
        }
    };
    if problems.len() > before {
        return None;
    }
    Some(Condition {
        step: step_id.to_string(),
        field: field.to_string(),
        op: op.to_string(),
        value: condition_value?,
    })
}

fn parse_retry(
    value: &YamlValue,
    source: &str,
    name: &str,
    step_no: usize,
    problems: &mut Vec<Problem>,
) -> Option<Retry> {
    let before = problems.len();
    let YamlValue::Mapping(mapping) = value else {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的第 {step_no} 步 retry 必须是映射"),
        ));
        return None;
    };
    let mut max_value = None;
    let mut delay_value = None;
    for (key, value) in mapping {
        let Some(field) = yaml_str(key) else {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 的第 {step_no} 步 retry 字段名必须是字符串"),
            ));
            continue;
        };
        match field {
            "max_attempts" => {
                if max_value.replace(value).is_some() {
                    problems.push(Problem::new(
                        source,
                        Some(name.to_string()),
                        "invalid-schema",
                        format!("命令 `{name}` 的第 {step_no} 步 retry 重复定义 max_attempts 字段"),
                    ));
                }
            }
            "delay_ms" => {
                if delay_value.replace(value).is_some() {
                    problems.push(Problem::new(
                        source,
                        Some(name.to_string()),
                        "invalid-schema",
                        format!("命令 `{name}` 的第 {step_no} 步 retry 重复定义 delay_ms 字段"),
                    ));
                }
            }
            other => problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!(
                    "命令 `{name}` 的第 {step_no} 步 retry 含未知字段 `{other}`：只支持 max_attempts/delay_ms"
                ),
            )),
        }
    }
    let max_attempts = match max_value {
        Some(raw) => match yaml_u64(raw) {
            Some(value) if (1..=MAX_RETRY_ATTEMPTS as u64).contains(&value) => value as u8,
            _ => {
                problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!(
                        "命令 `{name}` 的第 {step_no} 步 retry.max_attempts 必须是 1..={MAX_RETRY_ATTEMPTS} 的整数"
                    ),
                ));
                DEFAULT_RETRY_ATTEMPTS
            }
        },
        None => DEFAULT_RETRY_ATTEMPTS,
    };
    let delay_ms = match delay_value {
        Some(raw) => match yaml_u64(raw) {
            Some(value) if value <= MAX_RETRY_DELAY_MS => value,
            _ => {
                problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!(
                        "命令 `{name}` 的第 {step_no} 步 retry.delay_ms 必须是 0..={MAX_RETRY_DELAY_MS} 的整数"
                    ),
                ));
                DEFAULT_RETRY_DELAY_MS
            }
        },
        None => DEFAULT_RETRY_DELAY_MS,
    };
    if problems.len() > before {
        return None;
    }
    Some(Retry {
        max_attempts,
        delay_ms,
    })
}

fn yaml_u64(value: &YamlValue) -> Option<u64> {
    match value {
        YamlValue::Number(number) => number.as_u64().or_else(|| {
            number
                .as_i64()
                .filter(|value| *value >= 0)
                .map(|v| v as u64)
        }),
        _ => None,
    }
}

fn yaml_i64(value: &YamlValue) -> Option<i64> {
    match value {
        YamlValue::Number(number) => number.as_i64(),
        _ => None,
    }
}

fn validate_target(
    argv: &[String],
    source: &str,
    name: &str,
    step: Option<usize>,
    tools: &ToolSets,
    problems: &mut Vec<Problem>,
) {
    let Some(target) = argv.first() else {
        return;
    };
    let location = match step {
        Some(step_no) => format!("第 {step_no} 步 fcmd"),
        None => "fcmd".to_string(),
    };
    if target == NAME {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的 {location} 不能指向 `cmd` 自身"),
        ));
        return;
    }
    if !tools.targets.contains(target) {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "unknown-tool",
            format!("命令 `{name}` 的 {location} 引用了当前构建未编译或不存在的工具 `{target}`"),
        ));
    }
}

fn parse_argv(
    value: &YamlValue,
    source: &str,
    name: &str,
    label: &str,
    problems: &mut Vec<Problem>,
) -> Option<Vec<String>> {
    let YamlValue::Sequence(items) = value else {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的 {label} 必须是字符串数组"),
        ));
        return None;
    };
    if items.is_empty() {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的 {label} 不能为空数组"),
        ));
        return None;
    }
    let mut argv = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        match yaml_str(item) {
            Some(text) => argv.push(text.to_string()),
            None => {
                problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!("命令 `{name}` 的 {label} 第 {} 项必须是字符串", index + 1),
                ));
                return None;
            }
        }
    }
    Some(argv)
}

fn yaml_str(value: &YamlValue) -> Option<&str> {
    match value {
        YamlValue::String(text) => Some(text),
        _ => None,
    }
}

fn valid_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > 32 {
        return false;
    }
    if !bytes[0].is_ascii_lowercase() {
        return false;
    }
    bytes.iter().all(|byte| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_' || *byte == b'-'
    })
}

fn tool_sets() -> ToolSets {
    let mut targets = BTreeSet::new();
    for sub in crate::command().get_subcommands() {
        if sub.get_name() == "help" {
            continue;
        }
        targets.insert(sub.get_name().to_string());
        for alias in sub.get_visible_aliases() {
            targets.insert(alias.to_string());
        }
    }
    let mut reserved = targets.clone();
    reserved.insert("help".to_string());
    ToolSets { targets, reserved }
}

fn insert_command(loaded: &mut Loaded, command: Command) {
    if let Some(existing) = loaded.commands.get(&command.name) {
        let existing_source = existing.source.clone();
        let source = command.source.clone();
        let name = command.name.clone();
        loaded.problems.push(Problem::new(
            source.clone(),
            Some(name.clone()),
            "duplicate-name",
            format!("命令 `{name}` 重复定义：{existing_source} 与 {source}"),
        ));
        return;
    }
    loaded.commands.insert(command.name.clone(), command);
}

fn read_error(path: &Path, err: &std::io::Error) -> FcmdError {
    FcmdError::failure(format!("读取命令库失败 {}：{err}", path.display()))
        .with_code("cmd.read-failed")
        .with_hint("检查命令库路径与读取权限后重试")
}

fn invalid_path_error(path: &Path, detail: &str) -> FcmdError {
    FcmdError::precondition(format!("{}：{detail}", path.display()))
        .with_code("cmd.invalid-path")
        .with_hint("commands 必须是目录、commands.yaml 必须是普通文件；修正路径类型后重试")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempHome(PathBuf);

    impl TempHome {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "fcmd-cmd-unit-{}-{label}-{}",
                std::process::id(),
                SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("建临时目录");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }

        fn write(&self, relative: &str, content: &str) {
            let path = self.0.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("建父目录");
            }
            fs::write(path, content).expect("写文件");
        }

        fn write_bytes(&self, relative: &str, content: &[u8]) {
            let path = self.0.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("建父目录");
            }
            fs::write(path, content).expect("写文件");
        }
    }

    impl Drop for TempHome {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn rules(problems: &[Problem]) -> Vec<&'static str> {
        problems.iter().map(|problem| problem.rule).collect()
    }

    #[test]
    fn both_layouts_merge_and_dir_file_stem_is_name() {
        let home = TempHome::new("both");
        home.write(
            "commands.yaml",
            "commands:\n  zeta:\n    description: 最后\n    fcmd: [hash, README.md]\n",
        );
        home.write("commands/alpha.yaml", "description: 最前\nfcmd: [check]\n");

        let loaded = load_library(home.path()).expect("加载命令库");
        assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
        let names: Vec<&str> = loaded.commands.keys().map(String::as_str).collect();
        assert_eq!(names, ["alpha", "zeta"]);
        assert_eq!(loaded.commands["alpha"].source, "commands/alpha.yaml");
        assert_eq!(loaded.commands["zeta"].source, "commands.yaml");
        assert_eq!(
            loaded.commands["alpha"].description.as_deref(),
            Some("最前")
        );
        assert_eq!(
            loaded.commands["zeta"].fcmd,
            Some(vec!["hash".to_string(), "README.md".to_string()])
        );
        assert!(loaded.commands["zeta"].steps.is_none());
    }

    #[test]
    fn bom_crlf_and_missing_description_are_accepted() {
        let home = TempHome::new("bom");
        home.write_bytes(
            "commands.yaml",
            b"\xef\xbb\xbfcommands:\r\n  ok:\r\n    fcmd: [hash, README.md]\r\n",
        );
        let loaded = load_library(home.path()).expect("加载命令库");
        assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
        assert_eq!(loaded.commands["ok"].description, None);
    }

    #[test]
    fn missing_library_is_an_empty_library() {
        let home = TempHome::new("empty");
        let loaded = load_library(home.path()).expect("加载命令库");
        assert!(loaded.problems.is_empty());
        assert!(loaded.commands.is_empty());
    }

    #[test]
    fn unknown_fields_missing_fields_and_bad_types_are_schema_errors() {
        let home = TempHome::new("schema");
        home.write(
            "commands.yaml",
            "commands:\n  extra:\n    fcmd: [hash]\n    color: red\n  missing: {}\n  empty:\n    fcmd: []\n  notlist:\n    fcmd: hash\n  number:\n    fcmd: [json, 2]\n  multiline:\n    description: |\n      a\n      b\n    fcmd: [hash]\n",
        );
        let loaded = load_library(home.path()).expect("加载命令库");
        assert_eq!(rules(&loaded.problems), ["invalid-schema"; 6]);
        assert!(loaded.commands.is_empty());
        assert!(loaded.problems.iter().all(|problem| problem.name.is_some()));
    }

    #[test]
    fn target_tool_must_be_compiled_and_not_cmd_itself() {
        let home = TempHome::new("target");
        home.write(
            "commands.yaml",
            "commands:\n  missing:\n    fcmd: [no-such-tool]\n  recursive:\n    fcmd: [cmd, list]\n  alias:\n    fcmd: [filesearch]\n",
        );
        let loaded = load_library(home.path()).expect("加载命令库");
        assert_eq!(rules(&loaded.problems), ["unknown-tool", "invalid-schema"]);
        assert!(loaded.commands.contains_key("alias"));
    }

    #[test]
    fn names_must_match_ascii_lowercase_pattern_and_not_shadow_builtins() {
        let home = TempHome::new("names");
        home.write(
            "commands.yaml",
            "commands:\n  Upper:\n    fcmd: [hash]\n  1abc:\n    fcmd: [hash]\n  a.b:\n    fcmd: [hash]\n  this-name-is-way-too-long-to-be-valid-x:\n    fcmd: [hash]\n  hash:\n    fcmd: [hash]\n  filesearch:\n    fcmd: [search]\n  help:\n    fcmd: [hash]\n  cmd:\n    fcmd: [hash]\n  good-name_1:\n    fcmd: [hash]\n",
        );
        let loaded = load_library(home.path()).expect("加载命令库");
        let names: BTreeSet<&str> = loaded
            .problems
            .iter()
            .filter_map(|p| p.name.as_deref())
            .collect();
        assert_eq!(
            names,
            BTreeSet::from([
                "Upper",
                "1abc",
                "a.b",
                "this-name-is-way-too-long-to-be-valid-x",
                "hash",
                "filesearch",
                "help",
                "cmd",
            ])
        );
        assert_eq!(loaded.problems.len(), 8);
        assert!(loaded.commands.contains_key("good-name_1"));
    }

    #[test]
    fn invalid_yaml_and_invalid_utf8_have_stable_rules() {
        let home = TempHome::new("syntax");
        home.write("commands.yaml", "commands: [unclosed\n");
        let loaded = load_library(home.path()).expect("加载命令库");
        assert_eq!(rules(&loaded.problems), ["invalid-yaml"]);

        let home = TempHome::new("utf8");
        home.write_bytes("commands/todo.yaml", &[0xff, 0xfe, 0x00]);
        let loaded = load_library(home.path()).expect("加载命令库");
        assert_eq!(rules(&loaded.problems), ["invalid-utf8"]);
    }

    #[test]
    fn duplicate_names_are_errors_without_silent_override() {
        let home = TempHome::new("dup-same");
        home.write(
            "commands.yaml",
            "commands:\n  todo:\n    fcmd: [hash]\n  todo:\n    fcmd: [wc]\n",
        );
        let loaded = load_library(home.path()).expect("加载命令库");
        assert_eq!(rules(&loaded.problems), ["duplicate-name"]);
        assert!(loaded.commands.is_empty());

        let home = TempHome::new("dup-cross");
        home.write("commands.yaml", "commands:\n  todo:\n    fcmd: [hash]\n");
        home.write("commands/todo.yaml", "fcmd: [wc]\n");
        let loaded = load_library(home.path()).expect("加载命令库");
        assert_eq!(rules(&loaded.problems), ["duplicate-name"]);
        assert_eq!(loaded.commands["todo"].source, "commands.yaml");
        assert!(
            loaded.problems[0].message.contains("commands.yaml")
                && loaded.problems[0].message.contains("commands/todo.yaml")
        );
    }

    #[test]
    fn directory_scan_ignores_other_files_and_rejects_bad_stems() {
        let home = TempHome::new("dir");
        home.write("commands/good.yaml", "fcmd: [hash]\n");
        home.write("commands/ignore.txt", "fcmd: [hash]\n");
        home.write("commands/.hidden.yaml", "fcmd: [hash]\n");
        home.write("commands/nested/child.yaml", "fcmd: [hash]\n");
        let loaded = load_library(home.path()).expect("加载命令库");
        assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
        assert_eq!(loaded.commands.len(), 1);
        assert!(loaded.commands.contains_key("good"));

        let home = TempHome::new("dir-bad");
        home.write("commands/Bad.yaml", "fcmd: [hash]\n");
        let loaded = load_library(home.path()).expect("加载命令库");
        assert_eq!(rules(&loaded.problems), ["invalid-name"]);
    }

    #[test]
    fn wrong_path_types_are_precondition_errors() {
        let home = TempHome::new("path");
        fs::create_dir_all(home.path().join("commands.yaml")).expect("建目录");
        let err = load_library(home.path()).expect_err("commands.yaml 是目录应失败");
        assert_eq!(err.code(), Some("cmd.invalid-path"));
        assert_eq!(err.exit_code().as_i32(), 3);

        let home = TempHome::new("path-2");
        home.write("commands", "not a directory");
        let err = load_library(home.path()).expect_err("commands 是文件应失败");
        assert_eq!(err.code(), Some("cmd.invalid-path"));
        assert_eq!(err.exit_code().as_i32(), 3);
    }

    #[test]
    fn strict_load_returns_first_problem_as_data_error() {
        let home = TempHome::new("strict");
        home.write("commands.yaml", "commands:\n  ok:\n    fcmd: [hash]\n");
        home.write("commands/bad.yaml", "fcmd: [no-such-tool]\n");
        let err = load_strict(home.path()).expect_err("坏命令应失败");
        assert_eq!(err.code(), Some("cmd.unknown-tool"));
        assert_eq!(err.kind(), "data");
        assert_eq!(err.exit_code().as_i32(), 4);
        assert!(err.hint().is_some());
    }

    #[test]
    fn expand_argv_replaces_whole_args_tokens() {
        let argv: Vec<String> = ["json", "--indent", "2", "{args}"]
            .into_iter()
            .map(str::to_string)
            .collect();
        let expanded = expand_argv(
            &argv,
            &["a.json".to_string(), "b.json".to_string()],
            "pretty",
        )
        .expect("展开成功");
        assert_eq!(expanded, ["json", "--indent", "2", "a.json", "b.json"]);
        let expanded = expand_argv(&argv, &[], "pretty").expect("无附加参数可展开");
        assert_eq!(expanded, ["json", "--indent", "2"]);

        let twice: Vec<String> = ["json", "{args}", "--get", "{args}"]
            .into_iter()
            .map(str::to_string)
            .collect();
        let expanded =
            expand_argv(&twice, &["x".to_string()], "twice").expect("多处占位符都可展开");
        assert_eq!(expanded, ["json", "x", "--get", "x"]);

        let fixed: Vec<String> = ["hash", "README.md"]
            .into_iter()
            .map(str::to_string)
            .collect();
        let err = expand_argv(&fixed, &["extra".to_string()], "fixed")
            .expect_err("无占位符应拒绝附加参数");
        assert_eq!(err.code(), Some("cmd.unexpected-args"));
        assert_eq!(err.kind(), "data");
        assert_eq!(err.exit_code().as_i32(), 4);
        assert!(expand_argv(&fixed, &[], "fixed").is_ok());
    }

    #[test]
    fn steps_body_is_parsed_in_both_layouts_and_serializes_without_fcmd() {
        let home = TempHome::new("steps");
        home.write(
            "commands.yaml",
            "commands:\n  flow:\n    description: 两步\n    steps:\n      - fcmd: [check]\n      - fcmd: [hash, README.md]\n",
        );
        home.write(
            "commands/pretty.yaml",
            "steps:\n  - fcmd: [json, --indent, \"2\", \"{args}\"]\n",
        );
        let loaded = load_library(home.path()).expect("加载命令库");
        assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
        let flow = &loaded.commands["flow"];
        assert_eq!(flow.fcmd, None);
        let flow_steps = flow.steps.as_ref().expect("应有 steps");
        assert_eq!(flow_steps.len(), 2);
        assert_eq!(flow_steps[0].fcmd, Some(vec!["check".to_string()]));
        assert_eq!(
            flow_steps[1].fcmd,
            Some(vec!["hash".to_string(), "README.md".to_string()])
        );
        assert_eq!(loaded.commands["pretty"].source, "commands/pretty.yaml");
        let value = serde_json::to_value(flow).expect("序列化");
        assert!(
            value.get("fcmd").is_none(),
            "多步不应输出 fcmd 字段：{value}"
        );
        assert_eq!(
            value["steps"],
            json!([
                {"fcmd": ["check"]},
                {"fcmd": ["hash", "README.md"]}
            ])
        );
    }

    #[test]
    fn fcmd_and_steps_are_mutually_exclusive_and_strictly_typed() {
        let home = TempHome::new("steps-schema");
        home.write(
            "commands.yaml",
            "commands:\n  both:\n    fcmd: [hash]\n    steps:\n      - fcmd: [hash]\n  neither: {}\n  empty:\n    steps: []\n  notlist:\n    steps:\n      fcmd: [hash]\n  baditem: [hash]\n  unknown-field:\n    steps:\n      - fcmd: [hash]\n        color: red\n  missing-step:\n    steps:\n      - {}\n  empty-step:\n    steps:\n      - fcmd: []\n  bad-step-type:\n    steps:\n      - fcmd: hash\n  number-step:\n    steps:\n      - fcmd: [json, 2]\n",
        );
        let loaded = load_library(home.path()).expect("加载命令库");
        assert_eq!(rules(&loaded.problems), ["invalid-schema"; 10]);
        assert!(loaded.commands.is_empty());
        assert!(loaded.problems.iter().all(|problem| problem.name.is_some()));
    }

    #[test]
    fn step_targets_are_validated_for_unknown_tool_and_cmd_recursion() {
        let home = TempHome::new("steps-target");
        home.write(
            "commands.yaml",
            "commands:\n  bad-tool:\n    steps:\n      - fcmd: [hash]\n      - fcmd: [no-such-tool]\n  recursive:\n    steps:\n      - fcmd: [cmd, list]\n  alias:\n    steps:\n      - fcmd: [filesearch]\n",
        );
        let loaded = load_library(home.path()).expect("加载命令库");
        assert_eq!(rules(&loaded.problems), ["unknown-tool", "invalid-schema"]);
        assert!(loaded.commands.contains_key("alias"));
    }

    fn test_step(fcmd: &[&str]) -> Step {
        Step {
            id: None,
            fcmd: Some(fcmd.iter().map(|s| s.to_string()).collect()),
            exec: None,
            stdin: None,
            timeout_ms: None,
            when: None,
            retry: None,
            allow_failure: None,
        }
    }

    #[test]
    fn plan_and_resolve_steps_apply_args_and_step_refs() {
        let steps = vec![
            test_step(&["json", "--get", "a", "{args}"]),
            test_step(&["hash", "{args}"]),
        ];
        let extra = vec!["x.json".to_string(), "y.json".to_string()];
        let planned = plan_steps(&steps, &extra, "flow").expect("展开成功");
        assert_eq!(
            planned[0].fcmd,
            Some(vec![
                "json".to_string(),
                "--get".to_string(),
                "a".to_string(),
                "x.json".to_string(),
                "y.json".to_string()
            ])
        );
        assert_eq!(
            planned[1].fcmd,
            Some(vec![
                "hash".to_string(),
                "x.json".to_string(),
                "y.json".to_string()
            ])
        );
        assert!(plan_steps(&steps, &[], "flow").is_ok());

        let fixed = vec![test_step(&["hash", "README.md"])];
        let err = plan_steps(&fixed, &["extra".to_string()], "fixed")
            .expect_err("没有占位符应拒绝附加参数");
        assert_eq!(err.code(), Some("cmd.unexpected-args"));
        assert_eq!(err.exit_code().as_i32(), 4);
        assert!(plan_steps(&fixed, &[], "fixed").is_ok());

        let mut outcomes = BTreeMap::new();
        outcomes.insert(
            "produce".to_string(),
            StepState {
                status: StepStatus::Ok,
                exit_code: Some(0),
                stdout: Some(b"hello\r\n".to_vec()),
                stderr: Some(b"warn\n".to_vec()),
                truncated: false,
            },
        );
        let argv = vec![
            "exec".to_string(),
            "echo".to_string(),
            "{steps.produce.stdout}".to_string(),
        ];
        let resolved = resolve_argv(&argv, &[], &outcomes).expect("解析引用成功");
        assert_eq!(resolved, ["exec", "echo", "hello"]);
        let text_ref = vec!["{steps.produce.stderr}".to_string()];
        assert_eq!(
            resolve_argv(&text_ref, &[], &outcomes).expect("stderr 引用"),
            ["warn"]
        );
        outcomes.get_mut("produce").expect("存在").status = StepStatus::Skipped;
        let err = resolve_argv(&["{steps.produce.stdout}".to_string()], &[], &outcomes)
            .expect_err("已跳过步骤的值不可用");
        assert_eq!(err.code(), Some("cmd.step-value-unavailable"));
        assert_eq!(err.exit_code().as_i32(), 4);
    }

    #[test]
    fn new_step_fields_parse_and_serialize_stably() {
        let home = TempHome::new("orchestration");
        home.write(
            "commands.yaml",
            "commands:\n  flow:\n    steps:\n      - id: seed\n        exec: [echo, hello]\n        timeout_ms: 500\n      - id: copy\n        exec: [cat]\n        stdin: \"{steps.seed.stdout}\"\n        allow_failure: true\n        retry: {max_attempts: 3, delay_ms: 10}\n        when: {step: seed, field: stdout, op: eq, value: hello}\n",
        );
        let loaded = load_library(home.path()).expect("加载命令库");
        assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
        let steps = loaded.commands["flow"].steps.as_ref().expect("steps");
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0].id.as_deref(), Some("seed"));
        assert_eq!(steps[0].timeout_ms, Some(500));
        assert_eq!(steps[1].stdin.as_deref(), Some("{steps.seed.stdout}"));
        assert_eq!(steps[1].allow_failure, Some(true));
        assert_eq!(
            steps[1].retry,
            Some(Retry {
                max_attempts: 3,
                delay_ms: 10
            })
        );
        assert_eq!(steps[1].when.as_ref().expect("when").step, "seed");
        let value = serde_json::to_value(&loaded.commands["flow"]).expect("序列化");
        assert_eq!(value["steps"][0]["id"], "seed");
        assert_eq!(value["steps"][1]["stdin"], "{steps.seed.stdout}");
        assert_eq!(value["steps"][1]["when"]["field"], "stdout");
    }

    #[test]
    fn invalid_orchestration_schema_is_rejected_with_step_context() {
        let home = TempHome::new("orchestration-bad");
        home.write(
            "commands.yaml",
            "commands:\n  both:\n    steps:\n      - fcmd: [hash]\n        exec: [echo]\n  neither:\n    steps:\n      - id: only\n  bad-id:\n    steps:\n      - id: Bad\n        exec: [echo]\n  duplicate-id:\n    steps:\n      - id: a\n        exec: [echo]\n      - id: a\n        exec: [echo]\n  forward:\n    steps:\n      - fcmd: [hash, \"{steps.later.stdout}\"]\n      - id: later\n        exec: [echo]\n  fcmd-ref:\n    steps:\n      - id: tool\n        fcmd: [hash]\n      - exec: [echo, \"{steps.tool.stdout}\"]\n  stdin-stderr:\n    steps:\n      - id: a\n        exec: [echo]\n      - exec: [cat]\n        stdin: \"{steps.a.stderr}\"\n  stdin-on-fcmd:\n    steps:\n      - fcmd: [hash]\n        stdin: \"{steps.a.stdout}\"\n  timeout-on-fcmd:\n    steps:\n      - fcmd: [hash]\n        timeout_ms: 10\n  bad-timeout:\n    steps:\n      - exec: [echo]\n        timeout_ms: 0\n  bad-when-op:\n    steps:\n      - id: a\n        exec: [echo]\n      - exec: [echo]\n        when: {step: a, field: exit_code, op: contains, value: 0}\n  bad-when-value:\n    steps:\n      - id: a\n        exec: [echo]\n      - exec: [echo]\n        when: {step: a, field: stdout, op: eq, value: 1}\n  bad-when-extra:\n    steps:\n      - id: a\n        exec: [echo]\n      - exec: [echo]\n        when: {step: a, field: exit_code, op: eq, value: 0, and: []}\n  bad-retry:\n    steps:\n      - exec: [echo]\n        retry: {max_attempts: 11}\n  bad-allow:\n    steps:\n      - exec: [echo]\n        allow_failure: \"yes\"\n  program-placeholder:\n    steps:\n      - exec: [\"{args}\", echo]\n  fcmd-placeholder-target:\n    steps:\n      - fcmd: [\"{steps.a.stdout}\"]\n  embedded-placeholder:\n    steps:\n      - id: a\n        exec: [echo]\n      - exec: [echo, \"--x={steps.a.stdout}\"]\n  unknown-field:\n    steps:\n      - exec: [echo]\n        cwd: /tmp\n",
        );
        let loaded = load_library(home.path()).expect("加载命令库");
        assert_eq!(rules(&loaded.problems), ["invalid-schema"; 19]);
        assert!(loaded.commands.is_empty());
        assert!(
            loaded
                .problems
                .iter()
                .all(|problem| problem.message.contains("第") || problem.message.contains("steps"))
        );
    }

    #[test]
    fn retry_condition_and_placeholder_edge_parsing() {
        let home = TempHome::new("orchestration-valid");
        home.write(
            "commands.yaml",
            "commands:\n  flow:\n    steps:\n      - id: a\n        exec: [echo, \"{args}\"]\n      - exec: [cat]\n        stdin: \"{steps.a.stdout}\"\n        retry: {}\n        when: {step: a, field: stderr, op: contains, value: err}\n",
        );
        let loaded = load_library(home.path()).expect("加载命令库");
        assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
        let steps = loaded.commands["flow"].steps.as_ref().expect("steps");
        assert_eq!(
            steps[1].retry,
            Some(Retry {
                max_attempts: 2,
                delay_ms: 0
            })
        );
        assert_eq!(
            steps[1].when.as_ref().map(|c| c.op.as_str()),
            Some("contains")
        );
        assert_eq!(steps[1].stdin.as_deref(), Some("{steps.a.stdout}"));
    }

    #[test]
    fn truncated_or_non_utf8_exec_output_is_invalid_when_referenced() {
        let mut outcomes = BTreeMap::new();
        outcomes.insert(
            "big".to_string(),
            StepState {
                status: StepStatus::Ok,
                exit_code: Some(0),
                stdout: Some(b"abc".to_vec()),
                stderr: None,
                truncated: true,
            },
        );
        let err = resolve_argv(&["{steps.big.stdout}".to_string()], &[], &outcomes)
            .expect_err("截断输出不可引用");
        assert_eq!(err.code(), Some("cmd.step-output-invalid"));
        assert_eq!(err.exit_code().as_i32(), 4);
        let condition = Condition {
            step: "big".to_string(),
            field: "stdout".to_string(),
            op: "eq".to_string(),
            value: ConditionValue::Text("abc".to_string()),
        };
        let err = eval_condition(&condition, &outcomes).expect_err("截断输出不可比较");
        assert_eq!(err.code(), Some("cmd.step-output-invalid"));

        outcomes.insert(
            "bad".to_string(),
            StepState {
                status: StepStatus::Ok,
                exit_code: Some(0),
                stdout: Some(vec![0xff, 0xfe]),
                stderr: Some(vec![0xff, 0xfe]),
                truncated: false,
            },
        );
        let err = resolve_argv(&["{steps.bad.stderr}".to_string()], &[], &outcomes)
            .expect_err("非 UTF-8 stderr 不可引用");
        assert_eq!(err.code(), Some("cmd.step-output-invalid"));
        let err = resolve_argv(&["{steps.bad.stdout}".to_string()], &[], &outcomes)
            .expect_err("非 UTF-8 stdout 不可引用");
        assert_eq!(err.code(), Some("cmd.step-output-invalid"));

        outcomes.get_mut("big").expect("存在").status = StepStatus::Skipped;
        let condition = Condition {
            step: "big".to_string(),
            field: "stdout".to_string(),
            op: "eq".to_string(),
            value: ConditionValue::Text("abc".to_string()),
        };
        assert!(
            !eval_condition(&condition, &outcomes).expect("跳过步骤条件按假处理"),
            "引用已跳过步骤时条件应为假"
        );
    }

    #[test]
    fn problem_codes_keep_tool_prefix_and_hints() {
        let problem = Problem::new(
            "commands/x.yaml",
            Some("x".to_string()),
            "invalid-yaml",
            "bad",
        );
        let err = problem.into_error();
        assert_eq!(err.code(), Some("cmd.invalid-yaml"));
        assert_eq!(err.kind(), "data");
        assert_eq!(err.exit_code().as_i32(), 4);
        assert!(err.hint().is_some());
    }
}
