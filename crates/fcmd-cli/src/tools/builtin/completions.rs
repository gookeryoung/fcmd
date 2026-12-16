//! `fcmd completions`：生成 shell 补全脚本。
//!
//! 只负责输出，不替用户改 `.bashrc` / `$PROFILE`——写用户配置目录属于副作用，
//! 需要用户明确执行重定向。`--json` 下把脚本放进信封，方便 agent 落盘。

use std::io::Write;

use clap::Args;
use clap_complete::{Shell, generate};
use fcmd_core::{Ctx, Printer, ToolResult};
use serde::Serialize;

pub const NAME: &str = "completions";

#[derive(Debug, Args)]
pub struct CompletionsArgs {
    /// 目标 shell
    #[arg(value_enum)]
    pub shell: Shell,
}

#[derive(Debug, Serialize)]
struct Report {
    shell: String,
    script: String,
}

pub fn run(ctx: &Ctx, args: &CompletionsArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let mut command = crate::command();
    let mut buffer = Vec::new();
    generate(args.shell, &mut command, "fcmd", &mut buffer);

    printer.emit(
        &Report {
            shell: args.shell.to_string(),
            script: String::from_utf8_lossy(&buffer).into_owned(),
        },
        |_| {
            if !ctx.quiet {
                let _ = std::io::stdout().write_all(&buffer);
            }
        },
    );
    Ok(())
}
