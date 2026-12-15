//! `fcmd info`：带一句话说明的工具清单。
//!
//! 索引本身由 [`crate::tools::list`] 从 clap 命令树生成；这里只做两件事：
//! 可选地按分类收窄，并在文本模式下渲染说明。名称索引与 `--json` 归 `tools`。

use clap::Args;
use fcmd_core::{Ctx, Printer, ToolResult};

use crate::registry::Category;
use crate::tools::list;

pub const NAME: &str = "info";

#[derive(Debug, Args)]
pub struct InfoArgs {
    /// 只看一个分类（默认全部）
    #[arg(value_enum)]
    pub category: Option<Category>,
}

pub fn run(ctx: &Ctx, args: &InfoArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    if printer.is_json() {
        printer.data(&list::report(args.category));
    } else {
        printer.block(&list::render_detail(ctx.color, args.category));
    }
    Ok(())
}
