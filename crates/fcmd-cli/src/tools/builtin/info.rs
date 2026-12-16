//! `fcmd info`：带一句话说明的工具清单。
//!
//! 索引本身由 [`crate::tools::builtin::list`] 从 clap 命令树生成；这里只做两件事：
//! 可选地按分类收窄，并在文本模式下渲染说明。名称索引与 `--json` 归 `tools`。

use clap::Args;
use fcmd_core::{Ctx, Printer, ToolResult};

use crate::registry::Category;
use crate::tools::builtin::list;

pub const NAME: &str = "info";

#[derive(Debug, Args)]
pub struct InfoArgs {
    /// 只看一个分类（默认全部）
    #[arg(value_enum)]
    pub category: Option<Category>,

    /// 只输出名称与分类（`--json` 时同时省略说明与示例）
    #[arg(long)]
    pub brief: bool,
}

pub fn run(ctx: &Ctx, args: &InfoArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    if printer.is_json() {
        if args.brief {
            printer.data(&list::info_brief_report(args.category));
        } else {
            printer.data(&list::info_report(args.category));
        }
    } else if args.brief {
        printer.block(&list::render_map(
            ctx.color,
            list::terminal_width(),
            args.category,
        ));
    } else {
        printer.block(&list::render_detail(ctx.color, args.category));
    }
    Ok(())
}
