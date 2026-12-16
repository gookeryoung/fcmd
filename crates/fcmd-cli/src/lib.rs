//! `fcmd` 命令入口。
//!
//! 这一层的边界很窄：**只做解析与分发**，一行业务逻辑都不放（H4）。
//! 每个工具是 `tools/` 下的一个模块，暴露 `Args` / `run` / `about`，
//! 在 `Commands` 枚举里登记、并在 `registry` 选分类，即可同时获得 clap 帮助、
//! `fcmd tools` 索引与 E2E 覆盖。

use std::ffi::OsString;

use clap::builder::styling::{AnsiColor, Styles};
use clap::{ColorChoice, CommandFactory, FromArgMatches, Parser, ValueEnum};
use fcmd_core::{ColorMode, Ctx, ExitCode, Printer, runtime};

pub mod tools;

pub use tools::Commands;
pub(crate) use tools::dispatch;

mod registry;

/// 颜色策略。`Auto` 还要通过 `NO_COLOR` / `CLICOLOR_FORCE` / `TERM` 与终端判定。
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ColorWhen {
    Auto,
    Always,
    Never,
}

#[derive(Debug, Parser)]
#[command(
    name = "fcmd",
    version,
    about = "fcmd：Rust + Python 的命令行工具集",
    long_about = "fcmd 是一组可组合的命令行工具，统一入口、统一退出码、统一 JSON 输出。\n\
                  用 `fcmd tools` 看工具名称索引、`fcmd info` 看一句话说明，用 `fcmd <工具> --help` 查看单个工具的用法。",
    override_usage = "fcmd [OPTIONS] <COMMAND>",
    propagate_version = true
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

    /// 颜色策略（默认 auto；配置文件可提供默认值）
    #[arg(long, global = true, value_enum)]
    pub color: Option<ColorWhen>,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

impl From<ColorWhen> for ColorMode {
    fn from(value: ColorWhen) -> Self {
        match value {
            ColorWhen::Auto => ColorMode::Auto,
            ColorWhen::Always => ColorMode::Always,
            ColorWhen::Never => ColorMode::Never,
        }
    }
}

/// 这些命令必须在「配置是坏的」前提下也能运行：doctor 用于诊断，config 用于修。
/// 两者都可能被 feature 裁掉，所以用 cfg 分支而不是 `matches!`。
fn needs_raw_config(command: &Commands) -> bool {
    match command {
        #[cfg(feature = "tool-doctor")]
        Commands::Doctor(_) => true,
        #[cfg(feature = "tool-config")]
        Commands::Config(_) => true,
        _ => false,
    }
}

/// 供 `fcmd-py` 与测试复用：构造完整的 clap 命令树。
///
/// 主题要逐个子命令设置：clap 的 `styles` 不随 `global_setting` 传播，
/// 只设在根上会让 `fcmd hash --help` 退回默认配色。
pub fn command() -> clap::Command {
    let styles = theme();
    Cli::command()
        .styles(styles.clone())
        .mut_subcommands(|sub| {
            let aliases = tools::CATEGORIES
                .iter()
                .find(|meta| meta.name == sub.get_name())
                .map_or(&[][..], |meta| meta.aliases);
            sub.visible_aliases(aliases.iter().copied())
                .styles(styles.clone())
        })
}

/// 与 `fcmd tools` 同源的配色：标题青、字面量青、错误红、无效值黄。
fn theme() -> Styles {
    Styles::styled()
        .header(AnsiColor::Cyan.on_default().bold())
        .literal(AnsiColor::Cyan.on_default())
        .placeholder(AnsiColor::BrightBlack.on_default())
        .error(AnsiColor::Red.on_default().bold())
        .valid(AnsiColor::Green.on_default())
        .invalid(AnsiColor::Yellow.on_default())
}

/// 解析前先读一遍 `--color`，让 `--help` / 用法错误与 `fcmd tools` 用同一套颜色策略。
///
/// 只认 `--color` 本身（含 `--color=value`），扫到 `--` 停止；取值非法时交给 clap 报错。
/// 配置文件里的 `color` 不参与这一步：解析前读配置会让「配置坏了连帮助都出不来」。
fn prescan_color(argv: &[OsString]) -> ColorChoice {
    let mut args = argv.iter();
    while let Some(arg) = args.next() {
        let Some(text) = arg.to_str() else {
            continue;
        };
        if text == "--" {
            break;
        }

        let value = if let Some(value) = text.strip_prefix("--color=") {
            Some(value)
        } else if text == "--color" {
            args.next().and_then(|value| value.to_str())
        } else {
            None
        };

        match value {
            Some("always") => return ColorChoice::Always,
            Some("never") => return ColorChoice::Never,
            Some("auto") => return ColorChoice::Auto,
            _ => {}
        }
    }
    ColorChoice::Auto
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
            eprintln!("[fcmd] 内部错误：{message}");
            ExitCode::Internal.as_i32()
        }
    }
}

fn run_inner(argv: Vec<OsString>) -> i32 {
    let matches = match command()
        .color(prescan_color(&argv))
        .try_get_matches_from(std::iter::once(OsString::from("fcmd")).chain(argv))
    {
        Ok(matches) => matches,
        Err(err) => return print_clap_error(err),
    };

    let cli = match Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(err) => return print_clap_error(err),
    };

    let mode = cli.color.map(ColorMode::from);

    // 不给子命令时打印分类索引，退出 2（与 clap 的「缺子命令」语义一致）。
    // 帮助优先：配置坏掉也照常出索引，别让人连命令列表都看不到。
    let Some(subcommand) = cli.command.as_ref() else {
        let ctx = Ctx::resolve(cli.json, cli.quiet, cli.verbose, mode)
            .unwrap_or_else(|_| Ctx::without_config(cli.json, cli.quiet, cli.verbose, mode));
        Printer::new(&ctx, tools::builtin::list::NAME).block_err(
            &tools::builtin::list::render_map(
                ctx.color,
                tools::builtin::list::terminal_width(),
                None,
            ),
        );
        return ExitCode::Usage.as_i32();
    };

    // doctor 与 config 必须能在「配置是坏的」前提下运行：
    // 前者用来诊断，后者用来修。其余命令遇到坏配置直接退出 3，不静默忽略。
    let diagnostics = needs_raw_config(subcommand);
    let tool = subcommand.name();
    let ctx = if diagnostics {
        Ctx::without_config(cli.json, cli.quiet, cli.verbose, mode)
    } else {
        match Ctx::resolve(cli.json, cli.quiet, cli.verbose, mode) {
            Ok(ctx) => ctx,
            Err(err) => {
                let fallback = Ctx::without_config(cli.json, cli.quiet, cli.verbose, mode);
                Printer::new(&fallback, tool).error(&err);
                return err.exit_code().as_i32();
            }
        }
    };

    let result = dispatch(&ctx, subcommand);

    match result {
        Ok(()) => ExitCode::Ok.as_i32(),
        Err(err) => {
            if let Some(code) = err.reported_exit() {
                return code.as_i32();
            }
            Printer::new(&ctx, tool).error(&err);
            err.exit_code().as_i32()
        }
    }
}

/// 供 `cmd run` 进程内转派：按 `argv` 解析内置工具并执行，
/// 保持被调工具的 `tool` 字段、输出与退出码；调用方不再二次包装错误。
#[cfg(feature = "tool-cmd")]
pub(crate) fn run_embedded(parent: &Ctx, argv: &[String]) -> fcmd_core::ToolResult {
    let mut full: Vec<OsString> = Vec::with_capacity(argv.len() + 1);
    full.push(OsString::from("fcmd"));
    full.extend(argv.iter().map(OsString::from));
    let color = if parent.color {
        ColorChoice::Always
    } else {
        ColorChoice::Never
    };

    let matches = match command().color(color).try_get_matches_from(full) {
        Ok(matches) => matches,
        Err(err) => return reported_clap_error(err),
    };
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(err) => return reported_clap_error(err),
    };
    let Some(subcommand) = cli.command.as_ref() else {
        return Err(fcmd_core::FcmdError::internal(
            "cmd run 转派时缺少内置工具子命令",
        ));
    };

    let inner_ctx = embedded_ctx(parent, &cli);
    let tool = subcommand.name();
    match dispatch(&inner_ctx, subcommand) {
        Ok(()) => Ok(()),
        Err(err) => {
            Printer::new(&inner_ctx, tool).error(&err);
            Err(fcmd_core::FcmdError::already_reported(err.exit_code()))
        }
    }
}

/// 供 `cmd run` 多步 JSON 聚合：捕获单个步骤的工具信封，不外泄到 stdout。
#[cfg(feature = "tool-cmd")]
pub(crate) enum EmbeddedCapture {
    /// 步骤成功；`data` 为被调工具信封里的 `data`。
    Ok {
        tool: &'static str,
        data: serde_json::Value,
    },
    /// 步骤失败；保留被调工具的错误分类、退出码、消息与错误信封对象。
    Failed {
        tool: &'static str,
        exit_code: ExitCode,
        kind: &'static str,
        message: String,
        error: Option<serde_json::Value>,
    },
    /// clap 在解析阶段已向 stderr/stdout 输出（用法错误或 `--help`）。
    Clap { exit_code: ExitCode },
}

/// 与 [`run_embedded`] 同源解析并执行，但捕获 JSON 输出，供多步命令汇总为单个外层信封。
#[cfg(feature = "tool-cmd")]
pub(crate) fn run_embedded_capture(parent: &Ctx, argv: &[String]) -> EmbeddedCapture {
    let mut full: Vec<OsString> = Vec::with_capacity(argv.len() + 1);
    full.push(OsString::from("fcmd"));
    full.extend(argv.iter().map(OsString::from));
    let color = if parent.color {
        ColorChoice::Always
    } else {
        ColorChoice::Never
    };

    let matches = match command().color(color).try_get_matches_from(full) {
        Ok(matches) => matches,
        Err(err) => {
            let code = err.exit_code();
            let _ = err.print();
            let exit = if code == ExitCode::Ok.as_i32() {
                ExitCode::Ok
            } else {
                ExitCode::Usage
            };
            return EmbeddedCapture::Clap { exit_code: exit };
        }
    };
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(err) => {
            let code = err.exit_code();
            let _ = err.print();
            let exit = if code == ExitCode::Ok.as_i32() {
                ExitCode::Ok
            } else {
                ExitCode::Usage
            };
            return EmbeddedCapture::Clap { exit_code: exit };
        }
    };
    let Some(subcommand) = cli.command.as_ref() else {
        return EmbeddedCapture::Failed {
            tool: "fcmd",
            exit_code: ExitCode::Internal,
            kind: "internal",
            message: "cmd run 转派时缺少内置工具子命令".to_string(),
            error: None,
        };
    };

    let mut inner_ctx = embedded_ctx(parent, &cli);
    inner_ctx.json = true;
    let tool = subcommand.name();
    let (result, lines) = fcmd_core::capture_json(|| {
        let result = dispatch(&inner_ctx, subcommand);
        if let Err(err) = &result {
            Printer::new(&inner_ctx, tool).error(err);
        }
        result
    });
    let captured = lines.iter().rev().find_map(|line| {
        serde_json::from_str::<serde_json::Value>(line.trim())
            .ok()
            .filter(|value| value.get("ok").is_some())
    });

    match result {
        Ok(()) => {
            let data = captured
                .and_then(|value| value.get("data").cloned())
                .unwrap_or(serde_json::Value::Null);
            EmbeddedCapture::Ok { tool, data }
        }
        Err(err) => {
            let error = captured.and_then(|value| value.get("error").cloned());
            EmbeddedCapture::Failed {
                tool,
                exit_code: err.exit_code(),
                kind: err.kind(),
                message: err.to_string(),
                error,
            }
        }
    }
}

#[cfg(feature = "tool-cmd")]
fn reported_clap_error(err: clap::Error) -> fcmd_core::ToolResult {
    let code = err.exit_code();
    let _ = err.print();
    if code == ExitCode::Ok.as_i32() {
        Ok(())
    } else {
        Err(fcmd_core::FcmdError::already_reported(ExitCode::Usage))
    }
}

/// 转派后的内层上下文：继承外层全局开关，再合并命令预设里附带的全局开关。
#[cfg(feature = "tool-cmd")]
fn embedded_ctx(parent: &Ctx, cli: &Cli) -> Ctx {
    let quiet = parent.quiet || cli.quiet;
    let json = parent.json || cli.json;
    let verbosity = parent.verbosity.saturating_add(cli.verbose);
    let color = !quiet
        && match cli.color {
            Some(ColorWhen::Always) => true,
            Some(ColorWhen::Never) => false,
            Some(ColorWhen::Auto) | None => parent.color,
        };
    Ctx {
        home: parent.home.clone(),
        json,
        quiet,
        verbosity,
        color,
    }
}

fn print_clap_error(err: clap::Error) -> i32 {
    // clap 自己决定退出码：--help / --version 为 0，用法错误为 2。
    let code = err.exit_code();
    let _ = err.print();
    code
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
    runtime::runtime() == fcmd_core::Runtime::Python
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
                "子命令 {} 缺少一句话说明（会是空的 `fcmd tools` 输出）",
                sub.get_name()
            );
        }
    }

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn prescan_reads_color_flag() {
        assert_eq!(
            prescan_color(&args(&["tools", "--color", "never"])),
            ColorChoice::Never
        );
        assert_eq!(
            prescan_color(&args(&["--color=always", "tools"])),
            ColorChoice::Always
        );
        assert_eq!(
            prescan_color(&args(&["--color", "auto", "tools"])),
            ColorChoice::Auto
        );
    }

    #[test]
    fn prescan_stops_at_double_dash() {
        assert_eq!(
            prescan_color(&args(&["hash", "--", "--color=always"])),
            ColorChoice::Auto
        );
    }
}
