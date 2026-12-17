//! `fcmd toolchain`：按仓库画像体检外部工具链。
//!
//! 清单是代码里的常量，不读项目文件、不执行项目脚本：只回答
//! 「这台机器现在能不能跑这个仓库的 make 目标」，不修环境、不写盘。
//!
//! 画像（profile）按目录自动识别，也可以用 `--profile` 指定：
//! `fcmd` 是本仓库，`speeda` 是 Tauri 桌面 + OCI 制品仓库，
//! `wslman` 是 Tauri 桌面 + Windows 安装包（NSIS / 便携 zip）仓库。
//! 与 `fcmd release` 共用同一套识别口径，避免两个工具对「这是什么仓库」各说一套。

use fcmd_core::paths::machine_path;
use fcmd_core::process::{CommandOutputExt, decode_output};
use std::path::{Path, PathBuf};
use std::process::Command;

use clap::{Args, ValueEnum};
use fcmd_core::style::Style;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::{Deserialize, Serialize};

use crate::tools::common;
use crate::tools::gitops;
use crate::tools::repo_profile::RepoProfile;
mod checks;
mod manifest;
mod profiles;

use checks::*;
use manifest::*;
use profiles::*;

#[cfg(test)]
mod tests;

pub const NAME: &str = "toolchain";

/// bash 功能探针的固定输出：Gow 的 win-bash 会静默不执行脚本。
const BASH_PROBE: &str = "fcmd-toolchain-probe";

#[derive(Debug, Args)]
pub struct ToolchainArgs {
    /// 项目根目录（默认当前目录）
    #[arg(long, value_name = "DIR", default_value = ".")]
    pub root: PathBuf,

    /// 仓库画像（默认按目录自动识别）
    #[arg(long, value_enum, default_value_t = Profile::Auto)]
    pub profile: Profile,

    /// 项目自带的清单（TOML）；给了就忽略画像识别
    #[arg(long, value_name = "FILE")]
    pub manifest: Option<PathBuf>,

    /// 校验范围：core 最窄，all 最全
    #[arg(long, value_enum, default_value_t = Scope::All)]
    pub scope: Scope,

    /// 只报告，不因缺工具改变退出码（CI 体检用）
    #[arg(long)]
    pub advisory: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Profile {
    /// 按目录识别
    Auto,
    /// 本仓库：Cargo workspace + maturin wheel
    Fcmd,
    /// Tauri 桌面 + OCI Windows 制品
    Speeda,
    /// Tauri 桌面 + Windows 安装包（NSIS / 便携 zip）
    Wslman,
}

impl Profile {
    fn id(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Fcmd => RepoProfile::Fcmd.id(),
            Self::Speeda => RepoProfile::Speeda.id(),
            Self::Wslman => RepoProfile::Wslman.id(),
        }
    }
}

impl std::fmt::Display for Profile {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.id())
    }
}

/// 校验范围：core ⊂ build ⊂ release。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
pub enum Scope {
    /// 内环门禁（fmt / clippy / test）
    Core,
    /// 能出包
    Build,
    /// 能发版
    Release,
    /// 全部（默认）
    All,
}

impl Scope {
    fn id(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::Build => "build",
            Self::Release => "release",
            Self::All => "all",
        }
    }

    /// 当前范围是否覆盖某项声明的档位。
    fn covers(self, needed: Self) -> bool {
        match self {
            Self::All | Self::Release => true,
            Self::Build => needed != Self::Release,
            Self::Core => needed == Self::Core,
        }
    }
}

/// 只在某个平台成立的检查；`None` 表示两个平台都要。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Os {
    Windows,
    Unix,
}

impl Os {
    fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else {
            Self::Unix
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Unix => "unix",
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Check {
    /// PATH 上的命令，用 `--version` 读版本
    Cmd {
        min: Option<&'static str>,
        pin: Option<&'static str>,
    },
    /// bash 必须真的能执行脚本
    Bash,
    /// `cargo clippy --version`：clippy 不是独立命令
    CargoClippy,
    /// powershell.exe 或 pwsh
    PowerShell,
    /// Python 必须真的能起解释器（Windows 的 App Execution Alias 是假 python）
    Python,
    /// 环境变量存在（只报长度，不回显值）
    Env,
    /// git remote 至少配置一个
    GitRemote,
    /// MSVC 的 C++ 工具集（vswhere）
    Msvc,
    /// WebView2 Runtime（注册表）
    WebView2,
    /// 7-Zip 且带 7z.sfx（便携包是自解压 exe）
    SevenZip,
    /// tauri 的 NSIS 缓存
    NsisCache,
    /// 目录存在（前端依赖）
    Dir { rel: &'static str },
    /// oras：先用仓库内副本，再退回 PATH
    Oras,
}

struct SpecDef {
    id: &'static str,
    scope: Scope,
    /// 缺失只 warn，不挡退出码
    optional: bool,
    /// 只在某个平台检查
    os: Option<Os>,
    /// 缺了会怎样
    why: &'static str,
    check: Check,
    /// 装法（两个平台各写一句，用 ` / ` 分隔）
    fix: &'static str,
}

/// 运行期的工具要求：静态画像与 `toolchain.toml` 都归一到这里。
#[derive(Debug, Clone)]
struct Spec {
    id: String,
    scope: Scope,
    optional: bool,
    os: Option<Os>,
    why: String,
    check: CheckRt,
    fix: String,
}

/// 运行期检查种类：与 [`Check`] 一一对应，只把借用字符串换成 owned。
#[derive(Debug, Clone)]
enum CheckRt {
    Cmd {
        min: Option<String>,
        pin: Option<String>,
    },
    Bash,
    CargoClippy,
    PowerShell,
    Python,
    Env,
    GitRemote,
    Msvc,
    WebView2,
    SevenZip,
    NsisCache,
    Dir {
        rel: String,
    },
    Oras,
}

impl From<&SpecDef> for Spec {
    fn from(def: &SpecDef) -> Self {
        Self {
            id: def.id.to_string(),
            scope: def.scope,
            optional: def.optional,
            os: def.os,
            why: def.why.to_string(),
            check: match def.check {
                Check::Cmd { min, pin } => CheckRt::Cmd {
                    min: min.map(str::to_string),
                    pin: pin.map(str::to_string),
                },
                Check::Bash => CheckRt::Bash,
                Check::CargoClippy => CheckRt::CargoClippy,
                Check::PowerShell => CheckRt::PowerShell,
                Check::Python => CheckRt::Python,
                Check::Env => CheckRt::Env,
                Check::GitRemote => CheckRt::GitRemote,
                Check::Msvc => CheckRt::Msvc,
                Check::WebView2 => CheckRt::WebView2,
                Check::SevenZip => CheckRt::SevenZip,
                Check::NsisCache => CheckRt::NsisCache,
                Check::Dir { rel } => CheckRt::Dir {
                    rel: rel.to_string(),
                },
                Check::Oras => CheckRt::Oras,
            },
            fix: def.fix.to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Ok,
    Warn,
    Fail,
}

impl Status {
    fn id(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warn => "warn",
            Self::Fail => "fail",
        }
    }
}

impl std::fmt::Display for Status {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.id())
    }
}

#[derive(Debug, Serialize)]
struct CheckResult {
    id: String,
    status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<String>,
    detail: String,
    why: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    fix: Option<String>,
}

#[derive(Debug, Default, Serialize)]
struct Summary {
    ok: usize,
    warn: usize,
    fail: usize,
    skipped: usize,
}

#[derive(Debug, Serialize)]
struct Report {
    profile: &'static str,
    title: &'static str,
    root: String,
    scope: &'static str,
    os: &'static str,
    /// 自定义清单的路径；内置画像不出现。
    #[serde(skip_serializing_if = "Option::is_none")]
    manifest: Option<String>,
    checks: Vec<CheckResult>,
    summary: Summary,
}

struct Outcome {
    status: Status,
    version: Option<String>,
    detail: String,
    fix: Option<String>,
}

impl Outcome {
    fn ok(detail: impl Into<String>) -> Self {
        Self {
            status: Status::Ok,
            version: None,
            detail: detail.into(),
            fix: None,
        }
    }

    fn ok_version(version: Option<String>, detail: impl Into<String>) -> Self {
        Self {
            status: Status::Ok,
            version,
            detail: detail.into(),
            fix: None,
        }
    }

    fn warn(detail: impl Into<String>, fix: Option<String>) -> Self {
        Self {
            status: Status::Warn,
            version: None,
            detail: detail.into(),
            fix,
        }
    }

    fn fail(detail: impl Into<String>, fix: Option<String>) -> Self {
        Self {
            status: Status::Fail,
            version: None,
            detail: detail.into(),
            fix,
        }
    }
}

pub fn run(ctx: &Ctx, args: &ToolchainArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let root = resolve_root(&args.root)?;
    let resolved = resolve(&root, args)?;
    let os = Os::current();

    let (profile_id, title, specs, manifest) = match &resolved {
        Resolved::Builtin(profile) => (
            profile.id,
            profile.title,
            profile.specs.iter().map(Spec::from).collect::<Vec<_>>(),
            None,
        ),
        Resolved::Manifest { path, specs } => (
            "manifest",
            "自定义清单（toolchain.toml）",
            specs.clone(),
            Some(machine_path(path)),
        ),
    };

    let mut summary = Summary::default();
    let mut checks = Vec::new();

    for spec in &specs {
        if !args.scope.covers(spec.scope) || spec.os.is_some_and(|required| required != os) {
            summary.skipped += 1;
            continue;
        }

        let outcome = evaluate(spec, &root);
        match outcome.status {
            Status::Ok => summary.ok += 1,
            Status::Warn => summary.warn += 1,
            Status::Fail => summary.fail += 1,
        }
        checks.push(CheckResult {
            id: spec.id.clone(),
            status: outcome.status,
            version: outcome.version,
            detail: outcome.detail,
            why: spec.why.clone(),
            fix: outcome.fix,
        });
    }

    let report = Report {
        profile: profile_id,
        title,
        root: machine_path(&root),
        scope: args.scope.id(),
        os: os.id(),
        manifest,
        checks,
        summary,
    };

    let failing = report.summary.fail > 0 && !args.advisory;

    // 失败时只出错误信封：一次调用一个 JSON，明细走 `error.details`。
    if printer.is_json() {
        if failing {
            return Err(failure(&report));
        }
        printer.data(&report);
        return Ok(());
    }

    printer.line(format!("toolchain: {}（{}）", report.profile, report.title));
    printer.line(format!("root: {}", report.root));
    printer.line(format!("scope: {} · os: {}", report.scope, report.os));

    for check in &report.checks {
        let row = format!(
            "{:<12} {:<14} {}",
            check.id,
            check.version.as_deref().unwrap_or("-"),
            check.detail
        );
        match check.status {
            Status::Ok => printer.ok(row),
            Status::Warn => {
                let mark = printer.paint(Style::fg(33), "!");
                printer.line(format!("{mark} {row}"));
            }
            Status::Fail => printer.fail(row),
        }
        if let Some(fix) = &check.fix
            && check.status != Status::Ok
        {
            printer.line(format!("  修：{fix}"));
        }
    }

    printer.line(String::new());
    printer.line(format!(
        "共 {} 项：ok {} / warn {} / fail {} / 跳过 {}",
        report.checks.len(),
        report.summary.ok,
        report.summary.warn,
        report.summary.fail,
        report.summary.skipped
    ));

    if failing {
        return Err(FcmdError::precondition(format!(
            "{} 项必备工具未就绪，按上面的「修」补齐后重跑",
            report.summary.fail
        )));
    }

    Ok(())
}

/// 失败信封的明细：只带 fail 项，够脚本定位，也不把整份报告塞进 `error`。
fn failure(report: &Report) -> FcmdError {
    let details: Vec<serde_json::Value> = report
        .checks
        .iter()
        .filter(|check| check.status == Status::Fail)
        .map(|check| {
            serde_json::json!({
                "id": check.id,
                "detail": check.detail,
                "fix": check.fix,
                "why": check.why,
            })
        })
        .collect();
    FcmdError::precondition_with_details(
        format!("{} 项必备工具未就绪", report.summary.fail),
        serde_json::Value::Array(details),
    )
}

fn resolve_root(given: &Path) -> Result<PathBuf, FcmdError> {
    let current = || {
        std::env::current_dir().map_err(|err| FcmdError::failure(format!("取不到当前目录：{err}")))
    };
    // `.` 不拼进路径：显示成 `F:\Dev\fcmd\.` 既不美观也不便于复制。
    let root = if given == Path::new(".") {
        current()?
    } else if given.is_absolute() {
        given.to_path_buf()
    } else {
        current()?.join(given)
    };
    if root.is_dir() {
        Ok(root)
    } else {
        Err(FcmdError::data(format!("目录不存在：{}", root.display())))
    }
}

enum Resolved {
    Builtin(&'static ProfileDef),
    Manifest { path: PathBuf, specs: Vec<Spec> },
}

/// 解析口径：`--manifest` > `--profile` > 已知仓库布局 > `<root>/toolchain.toml`。
fn resolve(root: &Path, args: &ToolchainArgs) -> Result<Resolved, FcmdError> {
    if let Some(path) = &args.manifest {
        let path = if path.is_absolute() {
            path.clone()
        } else {
            std::env::current_dir()
                .map_err(|err| FcmdError::failure(format!("取不到当前目录：{err}")))?
                .join(path)
        };
        return Ok(Resolved::Manifest {
            specs: load_manifest(&path)?,
            path,
        });
    }

    match args.profile {
        Profile::Fcmd => return Ok(Resolved::Builtin(&FCMD_PROFILE)),
        Profile::Speeda => return Ok(Resolved::Builtin(&SPEEDA_PROFILE)),
        Profile::Wslman => return Ok(Resolved::Builtin(&WSLMAN_PROFILE)),
        Profile::Auto => {}
    }

    if let Some(profile) = RepoProfile::detect(root) {
        return Ok(Resolved::Builtin(match profile {
            RepoProfile::Speeda => &SPEEDA_PROFILE,
            RepoProfile::Wslman => &WSLMAN_PROFILE,
            RepoProfile::Fcmd => &FCMD_PROFILE,
        }));
    }

    let manifest = root.join("toolchain.toml");
    if manifest.is_file() {
        let specs = load_manifest(&manifest)?;
        return Ok(Resolved::Manifest {
            path: manifest,
            specs,
        });
    }

    Err(FcmdError::precondition(format!(
        "{} 既不是 fcmd、speeda 也不是 wslman 仓库，也没有 toolchain.toml；\
         用 `--profile` 指定内置画像，或用 `--manifest` 指定清单",
        root.display()
    )))
}
