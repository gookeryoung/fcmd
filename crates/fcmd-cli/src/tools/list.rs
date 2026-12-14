//! `fcmd tools`：工具索引。
//!
//! 索引不手工维护——直接遍历 clap 命令树。这样「帮助里有的工具」与「索引里有的工具」
//! 不可能漂开；新增工具只改一处（`Commands` 枚举）。

use fcmd_core::{Ctx, Printer, ToolResult};
use serde::Serialize;

pub const NAME: &str = "tools";

#[derive(Debug, Serialize)]
struct ToolInfo {
    name: String,
    about: String,
}

#[derive(Debug, Serialize)]
struct Report {
    tools: Vec<ToolInfo>,
}

pub fn run(ctx: &Ctx) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let command = crate::command();

    let tools: Vec<ToolInfo> = command
        .get_subcommands()
        .filter(|sub| sub.get_name() != "help")
        .map(|sub| ToolInfo {
            name: sub.get_name().to_string(),
            about: sub
                .get_about()
                .map(|about| about.to_string())
                .unwrap_or_default(),
        })
        .collect();

    if printer.is_json() {
        printer.data(&Report { tools });
    } else {
        let width = tools.iter().map(|tool| tool.name.len()).max().unwrap_or(0);
        printer.line("可用工具（`fcmd <工具> --help` 看细节）：");
        for tool in &tools {
            printer.line(format!("  {:<width$}  {}", tool.name, tool.about));
        }
    }

    Ok(())
}
