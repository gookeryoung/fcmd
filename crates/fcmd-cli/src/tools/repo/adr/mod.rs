//! `fcmd adr`：ADR 一览、落地校验与起草。
//!
//! 视图只读、宽容（格式坏的文件跳过），校验严格（一条不满足即失败）。
//! 结论通过 `--json` 的 `error.details` 给出可定位的明细；口径见 ADR 0015。
//! 只读 `docs/adr/*.md` 与文件系统：不调 git、不联网；写入只发生在 `init` / `new`。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use fcmd_core::style::Style;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::Serialize;

use crate::tools::common::strip_bom;
mod check;
mod model;
mod new;
mod view;

use check::*;
pub(crate) use model::*;
use new::*;
use view::*;

#[cfg(test)]
mod tests;

pub const NAME: &str = "adr";

/// 不是 ADR 的两份说明文件。
const SKIP: [&str; 2] = ["README.md", "TEMPLATE.md"];
/// `adr init` 生成的两份文件；`adr new` 优先用目录里的模板。
const TEMPLATE_FILE: &str = "TEMPLATE.md";
const README_FILE: &str = "README.md";
/// slug 的最大长度：文件名要留在 `NNNN-` 之后还好读。
const SLUG_LIMIT: usize = 60;
/// 代码落点里认得的扩展名：与旧版 `check_adr.py` 保持一致。
const CODE_EXTS: [&str; 10] = [
    "rs", "toml", "py", "md", "yml", "yaml", "sh", "ps1", "json", "lock",
];
const LANDING: &str = "落地状态";
const HANDOVER: &str = "交接";
const LANDING_HEADER: [&str; 5] = ["期", "状态", "代码落点", "测试", "提交"];
const VALID_STATUS: [&str; 3] = ["Proposed", "Accepted", "Implemented"];
const RETIRED_STATUS: [&str; 2] = ["Superseded", "Deprecated"];
/// 文本视图里代码落点的最大显示宽度（字符）。
const CODE_LIMIT: usize = 72;

#[derive(Debug, Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct AdrArgs {
    /// 仓库根目录：代码落点相对它解析
    #[arg(long, value_name = "DIR", default_value = ".")]
    pub root: PathBuf,

    /// ADR 目录；默认 <root>/docs/adr
    #[arg(long, value_name = "DIR")]
    pub dir: Option<PathBuf>,

    /// 连已收口的 ADR 也列出来（只影响文本视图）
    #[arg(long)]
    pub all: bool,

    #[command(subcommand)]
    pub command: Option<AdrCommand>,
}

#[derive(Debug, Subcommand)]
pub enum AdrCommand {
    /// 校验落地表：Status、代码落点、提交号、交接
    Check(CheckArgs),
    /// 建目录骨架：写入 TEMPLATE.md 与 README.md（已存在则保留）
    Init(InitArgs),
    /// 按下一号新建一份 ADR 草稿
    New(NewArgs),
}

#[derive(Debug, Args)]
pub struct CheckArgs {
    /// 仓库根目录：代码落点相对它解析
    #[arg(long, value_name = "DIR", default_value = ".")]
    pub root: PathBuf,

    /// ADR 目录；默认 <root>/docs/adr
    #[arg(long, value_name = "DIR")]
    pub dir: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct InitArgs {
    /// 仓库根目录：ADR 目录相对它解析
    #[arg(long, value_name = "DIR", default_value = ".")]
    pub root: PathBuf,

    /// ADR 目录；默认 <root>/docs/adr
    #[arg(long, value_name = "DIR")]
    pub dir: Option<PathBuf>,

    /// 覆盖已存在的 TEMPLATE.md 与 README.md
    #[arg(long)]
    pub force: bool,
}

#[derive(Debug, Args)]
pub struct NewArgs {
    /// 主题：小写 kebab-case，落在 NNNN-<slug>.md
    #[arg(value_name = "SLUG")]
    pub slug: String,

    /// 仓库根目录：ADR 目录相对它解析
    #[arg(long, value_name = "DIR", default_value = ".")]
    pub root: PathBuf,

    /// ADR 目录；默认 <root>/docs/adr
    #[arg(long, value_name = "DIR")]
    pub dir: Option<PathBuf>,

    /// 标题；默认把 slug 的短横线换成空格
    #[arg(long, value_name = "TEXT")]
    pub title: Option<String>,

    /// 写入 Date 行的日期；不给就不写这一行
    #[arg(long, value_name = "YYYY-MM-DD")]
    pub date: Option<String>,
}

pub fn run(ctx: &Ctx, args: &AdrArgs) -> ToolResult {
    match &args.command {
        Some(AdrCommand::Check(check)) => run_check(ctx, &check.root, check.dir.as_deref()),
        Some(AdrCommand::Init(init)) => run_init(ctx, init),
        Some(AdrCommand::New(new)) => run_new(ctx, new),
        None => run_view(ctx, &args.root, args.dir.as_deref(), args.all),
    }
}

// ---------------------------------------------------------------- 文件与目录

// ---------------------------------------------------------------- Markdown 解析

// ---------------------------------------------------------------- 视图

// ---------------------------------------------------------------- 校验

// ---------------------------------------------------------------- 起草
