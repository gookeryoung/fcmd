//! `crab` 命令入口。
//!
//! 这一层的边界很窄：**只做解析与分发**，一行业务逻辑都不放（H4）。
//! 每个工具是 `tools/` 下的一个模块，暴露 `Args` / `run` / `about`，
//! 在 `Commands` 枚举里登记一次即可同时获得 clap 帮助、`crab tools` 索引与 E2E 覆盖。

use std::ffi::OsString;

use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use crab_core::{ColorMode, Ctx, ExitCode, Printer, runtime};

pub mod tools;

/// 颜色策略。`Auto` 还要同时满足「stdout 是终端」与「未设置 NO_COLOR」。
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ColorWhen {
    Auto,
    Always,
    Never,
}

#[derive(Debug, Parser)]
#[command(
    name = "crab",
    version,
    about = "crab：Rust + Python 的命令行工具集",
    long_about = "crab 是一组可组合的命令行工具，统一入口、统一退出码、统一 JSON 输出。\n\
                  用 `crab tools` 查看全部工具，用 `crab <工具> --help` 查看单个工具的用法。",
    propagate_version = true,
    arg_required_else_help = true
)]
pub struct Cli {
    /// 以 JSON 信封输出（脚本与 agent 用）
    #[arg(long, global = true)]
    pub json: bool,

    /// 增加诊断输出（可重复）
    #[arg(short, long, global = true, action = clap::ArgAction::Count)]
    pub verbose: u8,

    /// 只输出错误
    #[arg(short, long, global = true)]
    pub quiet: bool,

    /// 颜色策略
    #[arg(long, global = true, value_enum, default_value_t = ColorWhen::Auto)]
    pub color: ColorWhen,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// 环境自检：运行形态、数据目录、解释器
    Doctor(tools::doctor::DoctorArgs),
    /// 计算摘要：文件、目录批量或标准输入
    Hash(tools::hash::HashArgs),
    /// 校验、格式化或压缩 JSON
    Json(tools::json::JsonArgs),
    /// 统计行数、词数、字节数
    Wc(tools::wc::WcArgs),
    /// 列出全部工具及其一句话说明
    Tools,
}

impl Commands {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Doctor(_) => tools::doctor::NAME,
            Self::Hash(_) => tools::hash::NAME,
            Self::Json(_) => tools::json::NAME,
            Self::Wc(_) => tools::wc::NAME,
            Self::Tools => tools::list::NAME,
        }
    }
}

/// 供 `crab-py` 与测试复用：构造完整的 clap 命令树。
pub fn command() -> clap::Command {
    Cli::command()
}

/// 进程入口。`args` 为 `None` 时读取真实 argv（跳过程序名）。
///
/// 返回退出码而不是 `std::process::exit`：PyO3 侧不能直接终止解释器。
pub fn run(args: Option<Vec<String>>) -> i32 {
    let argv: Vec<OsString> = match args {
        Some(list) => list.into_iter().map(OsString::from).collect(),
        None => std::env::args_os().skip(1).collect(),
    };

    // PyO3 跨 FFI 展开 panic 是未定义行为，统一在这里拦成 ExitCode::Internal。
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_inner(argv))) {
        Ok(code) => code,
        Err(payload) => {
            let message = panic_message(&payload);
            eprintln!("[crab] 内部错误：{message}");
            ExitCode::Internal.as_i32()
        }
    }
}

fn run_inner(argv: Vec<OsString>) -> i32 {
    let cli = match Cli::try_parse_from(std::iter::once(OsString::from("crab")).chain(argv)) {
        Ok(cli) => cli,
        Err(err) => {
            // clap 自己决定退出码：--help / --version 为 0，用法错误为 2。
            let code = err.exit_code();
            let _ = err.print();
            return code;
        }
    };

    let color = match cli.color {
        ColorWhen::Auto => ColorMode::Auto,
        ColorWhen::Always => ColorMode::Always,
        ColorWhen::Never => ColorMode::Never,
    };
    let ctx = Ctx::resolve(cli.json, cli.quiet, cli.verbose, color);
    let tool = cli.command.name();

    let result = match &cli.command {
        Commands::Doctor(args) => tools::doctor::run(&ctx, args, cli.verbose),
        Commands::Hash(args) => tools::hash::run(&ctx, args, cli.verbose),
        Commands::Json(args) => tools::json::run(&ctx, args),
        Commands::Wc(args) => tools::wc::run(&ctx, args),
        Commands::Tools => tools::list::run(&ctx),
    };

    match result {
        Ok(()) => ExitCode::Ok.as_i32(),
        Err(err) => {
            Printer::new(&ctx, tool).error(&err);
            err.exit_code().as_i32()
        }
    }
}

fn panic_message(payload: &Box<dyn std::any::Any + Send>) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_string()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "未知 panic".to_string()
    }
}

/// 供工具实现读取的全局开关；后续工具需要时再扩展，先留一个薄封装避免各自读环境。
pub fn is_python_runtime() -> bool {
    runtime::runtime() == crab_core::Runtime::Python
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_tree_is_valid() {
        // clap 在 debug 下会校验参数冲突与重复，这里提前暴露。
        command().debug_assert();
    }

    #[test]
    fn every_subcommand_has_about() {
        for sub in command().get_subcommands() {
            assert!(
                sub.get_about().is_some(),
                "子命令 {} 缺少一句话说明（会是空的 `crab tools` 输出）",
                sub.get_name()
            );
        }
    }
}
