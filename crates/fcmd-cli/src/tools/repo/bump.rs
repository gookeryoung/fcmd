//! `fcmd bump`：只同步版本号，不进入发版流程。
//!
//! 与 `release --apply` 共用仓库画像和版本落点，但不写说明、不跑门禁、
//! 不提交、不打 tag。默认在当前版本上 +1 patch，也可以显式指定 x.y.z。

use std::path::PathBuf;

use clap::Args;
use fcmd_core::{Ctx, Printer, ToolResult};

use super::release;

pub const NAME: &str = "bump";

#[derive(Debug, Args)]
#[command(disable_version_flag = true)]
pub struct BumpArgs {
    /// 目标版本（默认当前版本 patch+1）
    #[arg(value_name = "X.Y.Z")]
    pub version: Option<String>,

    /// 仓库根目录
    #[arg(long, value_name = "DIR", default_value = ".")]
    pub root: PathBuf,

    /// 只打印将要改写的文件，不写盘
    #[arg(long)]
    pub dry_run: bool,

    /// 允许同版本重写或降级
    #[arg(long)]
    pub force: bool,
}

pub fn run(ctx: &Ctx, args: &BumpArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let outcome = release::bump(
        &ctx.home,
        &args.root,
        args.version.as_deref(),
        args.dry_run,
        args.force,
    )?;

    printer.emit(&outcome, |printer| {
        let prefix = if outcome.dry_run { "[dry-run] " } else { "" };
        if outcome.from == outcome.to {
            printer.line(format!("{prefix}版本已是 {}", outcome.to));
        } else {
            printer.line(format!("{prefix}bump {} -> {}", outcome.from, outcome.to));
        }

        if outcome.files.is_empty() {
            printer.line("没有需要改写的版本落点");
        } else {
            let label = if outcome.dry_run {
                "将改写"
            } else {
                "已改写"
            };
            printer.line(format!("{label}：{}", outcome.files.join("、")));
        }

        if !outcome.dry_run && outcome.project == "fcmd" && !outcome.files.is_empty() {
            printer.line(format!(
                "下一步：补 docs/releases/v{}.md，再按 docs/releasing.md 发版。",
                outcome.to
            ));
        }
    });
    Ok(())
}