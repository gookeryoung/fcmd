//! `fcmd` 命令入口。
//!
//! 这一层的边界很窄：**只做解析与分发**，一行业务逻辑都不放（H4）。
//! 每个工具是 `tools/` 下的一个模块，暴露 `Args` / `run` / `about`，
//! 在 `Commands` 枚举里登记、并在 `registry` 选分类，即可同时获得 clap 帮助、
//! `fcmd tools` 索引与 E2E 覆盖。

use std::ffi::OsString;

use clap::builder::styling::{AnsiColor, Styles};
use clap::{ColorChoice, CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use fcmd_core::{ColorMode, Ctx, ExitCode, Printer, runtime};

pub mod tools;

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

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// 环境自检：运行形态、数据目录、解释器
    #[cfg(feature = "tool-doctor")]
    Doctor(tools::doctor::DoctorArgs),
    /// 计算摘要：文件、目录批量或标准输入
    #[cfg(feature = "tool-hash")]
    Hash(tools::hash::HashArgs),
    /// 校验、格式化或压缩 JSON
    #[cfg(feature = "tool-json")]
    Json(tools::json::JsonArgs),
    /// Base64 / Hex / URL / HTML / ROT13 编解码
    #[cfg(feature = "tool-code")]
    #[command(visible_aliases = ["codetool"])]
    Code(tools::code::CodeArgs),
    /// CSV 预览、JSON 转换、列筛选与合并
    #[cfg(feature = "tool-csv")]
    #[command(visible_aliases = ["csvtool"])]
    Csv(tools::csv::CsvArgs),
    /// 文本文件 unified diff 与目录差异
    #[cfg(feature = "tool-diff")]
    #[command(visible_aliases = ["textdiff"])]
    Diff(tools::diff::DiffArgs),
    /// UUID、时间戳与随机字符串
    #[cfg(feature = "tool-id")]
    #[command(visible_aliases = ["idtool"])]
    Id(tools::id::IdArgs),
    /// 读写 INI 文件：取值、段列表、键列表与设置
    #[cfg(feature = "tool-ini")]
    #[command(visible_aliases = ["inifile"])]
    Ini(tools::ini::IniArgs),
    /// IP 地址解析、子网计算与格式校验
    #[cfg(feature = "tool-ip")]
    #[command(visible_aliases = ["iptool"])]
    Ip(tools::ip::IpArgs),
    /// 强密码、随机整数、随机字符串与随机字节
    #[cfg(feature = "tool-rand")]
    #[command(visible_aliases = ["randtool"])]
    Rand(tools::rand::RandArgs),
    /// ISO 日期加减、工作日、差值与比较
    #[cfg(feature = "tool-date")]
    #[command(visible_aliases = ["calcdate"])]
    Date(tools::date::DateArgs),
    /// 长度、重量、温度与数据大小换算
    #[cfg(feature = "tool-conv")]
    #[command(visible_aliases = ["convtool"])]
    Conv(tools::conv::ConvArgs),
    /// HEX / RGB / HSL 颜色换算
    #[cfg(feature = "tool-color")]
    #[command(visible_aliases = ["colortool"])]
    Color(tools::color::ColorArgs),
    /// 命名风格转换：snake / camel / pascal / kebab
    #[cfg(feature = "tool-case")]
    #[command(visible_aliases = ["casetool"])]
    Case(tools::case::CaseArgs),
    /// 文本文件行排序、去重与大小写转换
    #[cfg(feature = "tool-text")]
    #[command(visible_aliases = ["txttool"])]
    Text(tools::text::TextArgs),
    /// 安全表达式求值、平方根、幂与阶乘
    #[cfg(feature = "tool-math")]
    #[command(visible_aliases = ["mathtool"])]
    Math(tools::math::MathArgs),
    /// TOML 取值、顶层键、JSON 格式化与语法校验
    #[cfg(feature = "tool-toml")]
    #[command(visible_aliases = ["tomltool"])]
    Toml(tools::toml::TomlArgs),
    /// YAML 取值、顶层键、JSON 转换与语法校验
    #[cfg(feature = "tool-yaml")]
    #[command(visible_aliases = ["yamltool"])]
    Yaml(tools::yaml::YamlArgs),
    /// URL 拆分、查询参数与基础 URL 提取
    #[cfg(feature = "tool-url")]
    #[command(visible_aliases = ["urltool"])]
    Url(tools::url::UrlArgs),
    /// XML 格式化、压缩、XPath 子集提取与良构校验
    #[cfg(feature = "tool-xml")]
    #[command(visible_aliases = ["xmltool"])]
    Xml(tools::xml::XmlArgs),
    /// 正则匹配、查找、替换与分割
    #[cfg(feature = "tool-regex")]
    #[command(visible_aliases = ["regextool"])]
    Regex(tools::regex::RegexArgs),
    /// 按文件名或内容递归搜索目录
    #[cfg(feature = "tool-search")]
    #[command(visible_aliases = ["filesearch"])]
    Search(tools::search::SearchArgs),
    /// 批量重命名文件名主干
    #[cfg(feature = "tool-rename")]
    #[command(visible_aliases = ["filerename"])]
    Rename(tools::rename::RenameArgs),
    /// ADR 一览、落地校验与起草（docs/adr）
    Adr(tools::adr::AdrArgs),
    /// 仓库治理门禁：文档链接 / 锚点 / 表格 / 引用，硬约束台账，ADR 落地表
    #[cfg(feature = "tool-check")]
    Check(tools::check::CheckArgs),
    /// 同步版本号：workspace 版本与 Cargo.lock（默认 patch+1）
    Bump(tools::bump::BumpArgs),
    /// 外部工具链体检：按仓库画像检查 make 目标需要的命令与版本
    #[cfg(feature = "tool-toolchain")]
    Toolchain(tools::toolchain::ToolchainArgs),
    /// Git 仓库：初始化、提交、清理、推送、拉取
    #[cfg(feature = "tool-git")]
    #[command(visible_aliases = ["gitt", "gittool"])]
    Git(tools::git::GitArgs),
    /// 发布新版本：预检、版本同步、说明骨架、门禁、提交、tag、推送
    Release(tools::release::ReleaseArgs),
    /// 统计行数、词数、字节数
    #[cfg(feature = "tool-wc")]
    Wc(tools::wc::WcArgs),
    /// 统计数据：均值、中位数、百分位、样本方差与标准差
    #[cfg(feature = "tool-stat")]
    #[command(visible_aliases = ["stattool"])]
    Stat(tools::stat::StatArgs),
    /// 路径：拼接、规范化、相对化、拆分与差异比较
    #[cfg(feature = "tool-path")]
    #[command(visible_aliases = ["pathtool"])]
    Path(tools::path::PathArgs),
    /// 查找可执行命令路径
    #[cfg(feature = "tool-which")]
    #[command(visible_aliases = ["wch"])]
    Which(tools::which::WhichArgs),
    /// 管理项目 .env 环境变量：列出、读取、设置、删除、导出与校验
    #[cfg(feature = "tool-env")]
    Env(tools::env::EnvArgs),
    /// 读取与设置文件时间戳（modified / accessed / created）
    #[cfg(feature = "tool-filetime")]
    Filetime(tools::filetime::FiletimeArgs),
    /// 读写 $FCMD_HOME/config.toml
    #[cfg(feature = "tool-config")]
    Config(tools::config::ConfigArgs),
    /// 持久化用户命令库：列出、校验与运行命令预设（commands.yaml / commands/）
    #[cfg(feature = "tool-cmd")]
    Cmd(tools::cmd::CmdArgs),
    /// 生成 bash / zsh / fish / PowerShell 补全脚本
    #[cfg(feature = "tool-completions")]
    Completions(tools::completions::CompletionsArgs),
    /// 列出全部工具及一句话说明（可按分类筛选）
    Info(tools::info::InfoArgs),
    /// 列出全部工具名称（说明见 `info`，可按分类筛选）
    Tools(tools::list::ToolsArgs),
    /// 机器可读的工具 schema（参数、默认值、可选值与子命令）
    Schema(tools::schema::SchemaArgs),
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

impl Commands {
    pub fn name(&self) -> &'static str {
        match self {
            #[cfg(feature = "tool-doctor")]
            Self::Doctor(_) => tools::doctor::NAME,
            #[cfg(feature = "tool-hash")]
            Self::Hash(_) => tools::hash::NAME,
            #[cfg(feature = "tool-json")]
            Self::Json(_) => tools::json::NAME,
            #[cfg(feature = "tool-code")]
            Self::Code(_) => tools::code::NAME,
            #[cfg(feature = "tool-csv")]
            Self::Csv(_) => tools::csv::NAME,
            #[cfg(feature = "tool-diff")]
            Self::Diff(_) => tools::diff::NAME,
            #[cfg(feature = "tool-id")]
            Self::Id(_) => tools::id::NAME,
            #[cfg(feature = "tool-ini")]
            Self::Ini(_) => tools::ini::NAME,
            #[cfg(feature = "tool-ip")]
            Self::Ip(_) => tools::ip::NAME,
            #[cfg(feature = "tool-rand")]
            Self::Rand(_) => tools::rand::NAME,
            #[cfg(feature = "tool-date")]
            Self::Date(_) => tools::date::NAME,
            #[cfg(feature = "tool-conv")]
            Self::Conv(_) => tools::conv::NAME,
            #[cfg(feature = "tool-color")]
            Self::Color(_) => tools::color::NAME,
            #[cfg(feature = "tool-case")]
            Self::Case(_) => tools::case::NAME,
            #[cfg(feature = "tool-text")]
            Self::Text(_) => tools::text::NAME,
            #[cfg(feature = "tool-math")]
            Self::Math(_) => tools::math::NAME,
            #[cfg(feature = "tool-toml")]
            Self::Toml(_) => tools::toml::NAME,
            #[cfg(feature = "tool-yaml")]
            Self::Yaml(_) => tools::yaml::NAME,
            #[cfg(feature = "tool-url")]
            Self::Url(_) => tools::url::NAME,
            #[cfg(feature = "tool-xml")]
            Self::Xml(_) => tools::xml::NAME,
            #[cfg(feature = "tool-regex")]
            Self::Regex(_) => tools::regex::NAME,
            #[cfg(feature = "tool-search")]
            Self::Search(_) => tools::search::NAME,
            #[cfg(feature = "tool-rename")]
            Self::Rename(_) => tools::rename::NAME,
            Self::Adr(_) => tools::adr::NAME,
            #[cfg(feature = "tool-check")]
            Self::Check(_) => tools::check::NAME,
            Self::Bump(_) => tools::bump::NAME,
            #[cfg(feature = "tool-toolchain")]
            Self::Toolchain(_) => tools::toolchain::NAME,
            #[cfg(feature = "tool-git")]
            Self::Git(_) => tools::git::NAME,
            Self::Release(_) => tools::release::NAME,
            #[cfg(feature = "tool-wc")]
            Self::Wc(_) => tools::wc::NAME,
            #[cfg(feature = "tool-stat")]
            Self::Stat(_) => tools::stat::NAME,
            #[cfg(feature = "tool-path")]
            Self::Path(_) => tools::path::NAME,
            #[cfg(feature = "tool-which")]
            Self::Which(_) => tools::which::NAME,
            #[cfg(feature = "tool-config")]
            Self::Config(_) => tools::config::NAME,
            #[cfg(feature = "tool-cmd")]
            Self::Cmd(_) => tools::cmd::NAME,
            #[cfg(feature = "tool-env")]
            Self::Env(_) => tools::env::NAME,
            #[cfg(feature = "tool-filetime")]
            Self::Filetime(_) => tools::filetime::NAME,
            #[cfg(feature = "tool-completions")]
            Self::Completions(_) => tools::completions::NAME,
            Self::Info(_) => tools::info::NAME,
            Self::Tools(_) => tools::list::NAME,
            Self::Schema(_) => tools::schema::NAME,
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
        .mut_subcommands(|sub| sub.styles(styles.clone()))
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
        Printer::new(&ctx, tools::list::NAME).block_err(&tools::list::render_map(
            ctx.color,
            tools::list::terminal_width(),
            None,
        ));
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

/// 把已解析的子命令分发到工具实现；`cmd run` 的进程内转派也走这里。
fn dispatch(ctx: &Ctx, subcommand: &Commands) -> fcmd_core::ToolResult {
    match subcommand {
        #[cfg(feature = "tool-doctor")]
        Commands::Doctor(args) => tools::doctor::run(ctx, args, ctx.verbosity),
        #[cfg(feature = "tool-hash")]
        Commands::Hash(args) => tools::hash::run(ctx, args, ctx.verbosity),
        #[cfg(feature = "tool-json")]
        Commands::Json(args) => tools::json::run(ctx, args),
        #[cfg(feature = "tool-code")]
        Commands::Code(args) => tools::code::run(ctx, args),
        #[cfg(feature = "tool-csv")]
        Commands::Csv(args) => tools::csv::run(ctx, args),
        #[cfg(feature = "tool-diff")]
        Commands::Diff(args) => tools::diff::run(ctx, args),
        #[cfg(feature = "tool-id")]
        Commands::Id(args) => tools::id::run(ctx, args),
        #[cfg(feature = "tool-ini")]
        Commands::Ini(args) => tools::ini::run(ctx, args),
        #[cfg(feature = "tool-ip")]
        Commands::Ip(args) => tools::ip::run(ctx, args),
        #[cfg(feature = "tool-rand")]
        Commands::Rand(args) => tools::rand::run(ctx, args),
        #[cfg(feature = "tool-date")]
        Commands::Date(args) => tools::date::run(ctx, args),
        #[cfg(feature = "tool-conv")]
        Commands::Conv(args) => tools::conv::run(ctx, args),
        #[cfg(feature = "tool-color")]
        Commands::Color(args) => tools::color::run(ctx, args),
        #[cfg(feature = "tool-case")]
        Commands::Case(args) => tools::case::run(ctx, args),
        #[cfg(feature = "tool-text")]
        Commands::Text(args) => tools::text::run(ctx, args),
        #[cfg(feature = "tool-math")]
        Commands::Math(args) => tools::math::run(ctx, args),
        #[cfg(feature = "tool-toml")]
        Commands::Toml(args) => tools::toml::run(ctx, args),
        #[cfg(feature = "tool-yaml")]
        Commands::Yaml(args) => tools::yaml::run(ctx, args),
        #[cfg(feature = "tool-url")]
        Commands::Url(args) => tools::url::run(ctx, args),
        #[cfg(feature = "tool-xml")]
        Commands::Xml(args) => tools::xml::run(ctx, args),
        #[cfg(feature = "tool-regex")]
        Commands::Regex(args) => tools::regex::run(ctx, args),
        #[cfg(feature = "tool-search")]
        Commands::Search(args) => tools::search::run(ctx, args),
        #[cfg(feature = "tool-rename")]
        Commands::Rename(args) => tools::rename::run(ctx, args),
        Commands::Adr(args) => tools::adr::run(ctx, args),
        #[cfg(feature = "tool-check")]
        Commands::Check(args) => tools::check::run(ctx, args),
        Commands::Bump(args) => tools::bump::run(ctx, args),
        #[cfg(feature = "tool-toolchain")]
        Commands::Toolchain(args) => tools::toolchain::run(ctx, args, ctx.verbosity),
        #[cfg(feature = "tool-git")]
        Commands::Git(args) => tools::git::run(ctx, args),
        Commands::Release(args) => tools::release::run(ctx, args),
        #[cfg(feature = "tool-wc")]
        Commands::Wc(args) => tools::wc::run(ctx, args),
        #[cfg(feature = "tool-stat")]
        Commands::Stat(args) => tools::stat::run(ctx, args),
        #[cfg(feature = "tool-path")]
        Commands::Path(args) => tools::path::run(ctx, args),
        #[cfg(feature = "tool-which")]
        Commands::Which(args) => tools::which::run(ctx, args),
        #[cfg(feature = "tool-config")]
        Commands::Config(args) => tools::config::run(ctx, args),
        #[cfg(feature = "tool-cmd")]
        Commands::Cmd(args) => tools::cmd::run(ctx, args),
        #[cfg(feature = "tool-env")]
        Commands::Env(args) => tools::env::run(ctx, args),
        #[cfg(feature = "tool-filetime")]
        Commands::Filetime(args) => tools::filetime::run(ctx, args),
        #[cfg(feature = "tool-completions")]
        Commands::Completions(args) => tools::completions::run(ctx, args),
        Commands::Info(args) => tools::info::run(ctx, args),
        Commands::Tools(args) => tools::list::run(ctx, args),
        Commands::Schema(args) => tools::schema::run(ctx, args),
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
