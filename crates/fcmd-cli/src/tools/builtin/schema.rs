//! `fcmd schema`：从 clap 命令树导出机器可读的工具 schema。
//!
//! 唯一事实源仍是 clap 命令树：帮助里有的参数、默认值、可选值与子命令，
//! schema 里一定有，不另维护一份字段表。`--json` 的载荷固定带
//! `schema_version`，后续加字段时只增不改。

use std::fmt::Write as _;

use clap::{Arg, ArgAction, Args, Command};
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::Serialize;

pub const NAME: &str = "schema";

/// 机器可读 schema 的版本号；字段只增不改，破坏性变更才升版本。
pub const SCHEMA_VERSION: &str = "fcmd-schema/1";

#[derive(Debug, Args)]
pub struct SchemaArgs {
    /// 只看一个工具（默认全部）
    pub tool: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Report {
    schema_version: &'static str,
    tools: Vec<ToolSchema>,
}

#[derive(Debug, Serialize)]
pub struct ToolSchema {
    name: String,
    about: String,
    usage: String,
    aliases: Vec<String>,
    args: Vec<ArgSchema>,
    subcommands: Vec<ToolSchema>,
}

#[derive(Debug, Serialize)]
pub struct ArgSchema {
    name: String,
    long: Option<String>,
    short: Option<String>,
    value_name: Option<String>,
    required: bool,
    default: Option<String>,
    possible_values: Vec<String>,
    help: String,
    position: bool,
}

/// 把单个 clap 命令节点转成 schema；子命令递归处理。
pub fn command_schema(command: &Command) -> ToolSchema {
    let mut cloned = command.clone();
    let usage = cloned.render_usage().to_string();
    let aliases = command
        .get_visible_aliases()
        .map(ToString::to_string)
        .collect();
    let args = command
        .get_arguments()
        .filter(|arg| !is_builtin_help(arg) && !arg.is_hide_set() && !arg.is_global_set())
        .map(arg_schema)
        .collect();
    let subcommands = command
        .get_subcommands()
        .filter(|sub| sub.get_name() != "help" && !sub.is_hide_set())
        .map(command_schema)
        .collect();

    ToolSchema {
        name: command.get_name().to_string(),
        about: command
            .get_about()
            .map(ToString::to_string)
            .unwrap_or_default(),
        usage,
        aliases,
        args,
        subcommands,
    }
}

fn is_builtin_help(arg: &Arg) -> bool {
    matches!(
        arg.get_action(),
        ArgAction::Help | ArgAction::HelpShort | ArgAction::HelpLong | ArgAction::Version
    )
}

fn arg_schema(arg: &Arg) -> ArgSchema {
    let name = arg.get_id().as_str().to_string();
    let long = arg.get_long().map(ToString::to_string);
    let short = arg.get_short().map(|value| value.to_string());
    let value_name = arg
        .get_value_names()
        .and_then(|names| names.first())
        .map(ToString::to_string);
    let required = arg.is_required_set();
    let default = arg
        .get_default_values()
        .first()
        .map(|value| value.to_string_lossy().into_owned());
    let possible_values = arg
        .get_possible_values()
        .into_iter()
        .map(|value| value.get_name().to_string())
        .collect();
    let help = arg.get_help().map(ToString::to_string).unwrap_or_default();
    let position = long.is_none() && short.is_none();

    ArgSchema {
        name,
        long,
        short,
        value_name,
        required,
        default,
        possible_values,
        help,
        position,
    }
}

pub fn report(only: Option<&str>) -> Result<Report, FcmdError> {
    let mut root = crate::command();
    // build 会把 bin_name 传播到子命令，usage 才是完整的 `fcmd search ...` 而不是裸 `search`。
    root.build();
    let mut tools: Vec<ToolSchema> = root
        .get_subcommands()
        .filter(|sub| sub.get_name() != "help" && !sub.is_hide_set())
        .map(command_schema)
        .collect();
    tools.sort_by(|a, b| a.name.cmp(&b.name));

    if let Some(wanted) = only {
        let found = tools
            .iter()
            .position(|tool| tool.name == wanted)
            .ok_or_else(|| {
                FcmdError::data(format!(
                    "未知工具：{wanted}（用 fcmd tools 查看已编译的工具）"
                ))
            })?;
        tools = vec![tools.remove(found)];
    }

    Ok(Report {
        schema_version: SCHEMA_VERSION,
        tools,
    })
}

pub fn render_text(report: &Report) -> String {
    let mut out = String::new();
    if report.tools.len() == 1 {
        render_tool(&report.tools[0], 0, &mut out);
    } else {
        let _ = writeln!(out, "fcmd schema（{SCHEMA_VERSION}）");
        out.push('\n');
        for tool in &report.tools {
            let _ = writeln!(out, "{}  {}", tool.name, tool.about);
        }
        let _ = writeln!(
            out,
            "\nfcmd schema <工具> 查看该工具的参数 · fcmd schema --json 输出机器可读 schema"
        );
    }
    out
}

fn render_tool(tool: &ToolSchema, depth: usize, out: &mut String) {
    let indent = "  ".repeat(depth);
    if depth == 0 {
        let _ = writeln!(out, "fcmd {} — {}", tool.name, tool.about);
    } else {
        let _ = writeln!(out, "{indent}{}  {}", tool.name, tool.about);
    }
    if depth == 0 {
        let _ = writeln!(
            out,
            "{indent}用法：{}",
            tool.usage.strip_prefix("Usage: ").unwrap_or(&tool.usage)
        );
        if !tool.aliases.is_empty() {
            let _ = writeln!(out, "{indent}别名：{}", tool.aliases.join(" / "));
        }
    }

    if !tool.args.is_empty() {
        let _ = writeln!(out, "{indent}参数：");
        for arg in tool.args.iter().filter(|arg| arg.long.is_some()) {
            let flag = match (&arg.long, &arg.short) {
                (Some(long), Some(short)) => format!("-{short}, --{long}"),
                (Some(long), None) => format!("    --{long}"),
                _ => arg.name.clone(),
            };
            let _ = writeln!(out, "{indent}  {flag:<24} {}", arg.help);
        }
    }

    if !tool.subcommands.is_empty() {
        let _ = writeln!(out, "{indent}子命令：");
        for sub in &tool.subcommands {
            let _ = writeln!(out, "{indent}  {:<16} {}", sub.name, sub.about);
        }
    }
}

pub fn run(ctx: &Ctx, args: &SchemaArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let report = report(args.tool.as_deref())?;
    if printer.is_json() {
        printer.data(&report);
    } else {
        printer.block(&render_text(&report));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect_issues(schema: &ToolSchema, path: &str, issues: &mut Vec<String>) {
        if schema.name.is_empty() {
            issues.push(format!("{path} 的 name 为空"));
        }
        if schema.about.is_empty() {
            issues.push(format!("{path} 缺少 about"));
        }
        if schema.usage.is_empty() {
            issues.push(format!("{path} 缺少 usage"));
        }
        for arg in &schema.args {
            if arg.help.is_empty() {
                issues.push(format!("{path} 的参数 {} 缺少 help", arg.name));
            }
            if arg.long.is_none() && arg.short.is_none() && !arg.position {
                issues.push(format!("{path} 的参数 {} 完全没有名字", arg.name));
            }
        }
        for sub in &schema.subcommands {
            collect_issues(sub, &format!("{path} {}", sub.name), issues);
        }
    }

    #[test]
    fn every_tool_has_complete_schema() {
        let report = report(None).expect("生成全量 schema");
        assert!(!report.tools.is_empty());
        assert_eq!(report.schema_version, SCHEMA_VERSION);
        let mut issues = Vec::new();
        for tool in &report.tools {
            collect_issues(tool, &tool.name, &mut issues);
        }
        assert!(issues.is_empty(), "schema 不完整：\n{}", issues.join("\n"));
    }

    #[test]
    fn every_tool_has_a_helpful_about() {
        for tool in report(None).expect("生成全量 schema").tools {
            assert!(!tool.about.is_empty(), "{} 缺少说明", tool.name);
        }
    }

    #[test]
    fn single_tool_filters_and_unknown_tool_is_data_error() {
        let one = report(Some("search")).expect("search 应存在");
        assert_eq!(one.tools.len(), 1);
        assert_eq!(one.tools[0].name, "search");
        assert!(one.tools[0].subcommands.len() >= 2);

        let err = report(Some("no-such-tool")).expect_err("未知工具应报错");
        assert_eq!(err.exit_code(), fcmd_core::ExitCode::Data);
    }

    #[test]
    fn global_root_args_are_not_duplicated_on_tools() {
        let schema = report(Some("hash")).expect("hash 应存在");
        // 根命令的全局开关只在根上；工具自己的参数从 clap 子命令读。
        assert!(schema.tools[0].args.iter().all(|arg| arg.name != "json"));
    }
}
