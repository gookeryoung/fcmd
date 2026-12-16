//! `fcmd toolchain`：按仓库画像体检外部工具链。
//!
//! 清单是代码里的常量，不读项目文件、不执行项目脚本：只回答
//! 「这台机器现在能不能跑这个仓库的 make 目标」，不修环境、不写盘。
//!
//! 画像（profile）按目录自动识别，也可以用 `--profile` 指定：
//! `fcmd` 是本仓库，`speeda` 是 Tauri 桌面 + OCI 制品仓库。
//! 与 `fcmd release` 共用同一套识别口径，避免两个工具对「这是什么仓库」各说一套。

use fcmd_core::paths::machine_path;
use fcmd_core::process::CommandOutputExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use clap::{Args, ValueEnum};
use fcmd_core::style::Style;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::{Deserialize, Serialize};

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
}

impl Profile {
    fn id(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Fcmd => "fcmd",
            Self::Speeda => "speeda",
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

const SPEEDA_SPECS: &[SpecDef] = &[
    SpecDef {
        id: "bash",
        scope: Scope::Core,
        optional: false,
        os: None,
        why: "Makefile 的入口（Git Bash）",
        check: Check::Bash,
        fix: "winget install --id Git.Git -e（提供 Git Bash） / apt-get install -y bash",
    },
    SpecDef {
        id: "make",
        scope: Scope::Core,
        optional: false,
        os: None,
        why: "所有目标的分发入口",
        check: Check::Cmd {
            min: Some("3.81"),
            pin: None,
        },
        fix: "scoop install make / choco install make / apt-get install -y make",
    },
    SpecDef {
        id: "git",
        scope: Scope::Core,
        optional: false,
        os: None,
        why: "提交、打 tag、git archive、pre-commit 钩子",
        check: Check::Cmd {
            min: Some("2.20"),
            pin: None,
        },
        fix: "winget install --id Git.Git -e / apt-get install -y git",
    },
    SpecDef {
        id: "node",
        scope: Scope::Core,
        optional: false,
        os: None,
        why: "门禁脚本、make dev / ui",
        check: Check::Cmd {
            min: Some("22.19"),
            pin: None,
        },
        fix: "winget install --id OpenJS.NodeJS.LTS -e / nvm install 22",
    },
    SpecDef {
        id: "npm",
        scope: Scope::Core,
        optional: false,
        os: None,
        why: "前端依赖安装、tauri CLI",
        check: Check::Cmd {
            min: Some("9"),
            pin: None,
        },
        fix: "随 Node 安装",
    },
    SpecDef {
        id: "cargo",
        scope: Scope::Core,
        optional: false,
        os: None,
        why: "workspace 构建 / fmt / clippy / test",
        check: Check::Cmd {
            min: Some("1.90"),
            pin: Some("1.100.0"),
        },
        fix: "bash scripts/install-rust.sh（或 rustup）",
    },
    SpecDef {
        id: "rustc",
        scope: Scope::Core,
        optional: false,
        os: None,
        why: "编译器，与 rust-toolchain.toml 同步",
        check: Check::Cmd {
            min: Some("1.90"),
            pin: Some("1.100.0"),
        },
        fix: "rustup（或 bash scripts/install-rust.sh）",
    },
    SpecDef {
        id: "rustfmt",
        scope: Scope::Core,
        optional: false,
        os: None,
        why: "make check 的 fmt 步",
        check: Check::Cmd {
            min: None,
            pin: None,
        },
        fix: "rustup component add rustfmt",
    },
    SpecDef {
        id: "clippy",
        scope: Scope::Core,
        optional: false,
        os: None,
        why: "make check 的 clippy 步",
        check: Check::CargoClippy,
        fix: "rustup component add clippy",
    },
    SpecDef {
        id: "webview2",
        scope: Scope::Core,
        optional: true,
        os: Some(Os::Windows),
        why: "make dev 的窗口要它",
        check: Check::WebView2,
        fix: "winget install --id Microsoft.EdgeWebView2Runtime -e",
    },
    SpecDef {
        id: "git-remote",
        scope: Scope::Core,
        optional: true,
        os: None,
        why: "push / tag / ship",
        check: Check::GitRemote,
        fix: "git remote add origin <url>",
    },
    SpecDef {
        id: "powershell",
        scope: Scope::Build,
        optional: false,
        os: Some(Os::Windows),
        why: "打包与发版脚本是 .ps1",
        check: Check::PowerShell,
        fix: "装 Windows PowerShell 5.1 或 pwsh 7（winget install --id Microsoft.PowerShell -e）",
    },
    SpecDef {
        id: "msvc",
        scope: Scope::Build,
        optional: false,
        os: Some(Os::Windows),
        why: "Rust msvc target 的链接器",
        check: Check::Msvc,
        fix: "winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override \"--add Microsoft.VisualStudio.Workload.VCTools\"",
    },
    SpecDef {
        id: "7z",
        scope: Scope::Build,
        optional: false,
        os: Some(Os::Windows),
        why: "便携包是自解压 exe，需要 7z.sfx",
        check: Check::SevenZip,
        fix: "winget install --id 7zip.7zip -e（完整安装包含 SFX 模块）",
    },
    SpecDef {
        id: "nsis",
        scope: Scope::Build,
        optional: true,
        os: Some(Os::Windows),
        why: "首次 tauri build 会自动下载",
        check: Check::NsisCache,
        fix: "联网跑一次 tauri build（缓存到 %LOCALAPPDATA%\\tauri\\NSIS）",
    },
    SpecDef {
        id: "ui-deps",
        scope: Scope::Build,
        optional: true,
        os: None,
        why: "make dev / ui / b 的 svelte-check",
        check: Check::Dir {
            rel: "apps/desktop/node_modules",
        },
        fix: "npm --prefix apps/desktop ci",
    },
    SpecDef {
        id: "oras",
        scope: Scope::Release,
        optional: false,
        os: None,
        why: "OCI 制品推拉与发版",
        check: Check::Oras,
        fix: "首次 make publish 自动下载，或 scoop install oras",
    },
    SpecDef {
        id: "CNB_TOKEN",
        scope: Scope::Release,
        optional: true,
        os: None,
        why: "推 OCI、发版",
        check: Check::Env,
        fix: "CNB 个人设置里建 registry-package 读写令牌，再设为环境变量",
    },
    SpecDef {
        id: "tar",
        scope: Scope::Build,
        optional: false,
        os: Some(Os::Unix),
        why: "Linux 打包要打 tar.gz",
        check: Check::Cmd {
            min: None,
            pin: None,
        },
        fix: "apt-get install -y tar",
    },
    SpecDef {
        id: "cc",
        scope: Scope::Build,
        optional: false,
        os: Some(Os::Unix),
        why: "Rust 链接要系统 C 工具链",
        check: Check::Cmd {
            min: None,
            pin: None,
        },
        fix: "apt-get install -y build-essential",
    },
];

const FCMD_SPECS: &[SpecDef] = &[
    SpecDef {
        id: "bash",
        scope: Scope::Core,
        optional: false,
        os: None,
        why: "Makefile 的入口（Git Bash）",
        check: Check::Bash,
        fix: "winget install --id Git.Git -e（提供 Git Bash） / apt-get install -y bash",
    },
    SpecDef {
        id: "make",
        scope: Scope::Core,
        optional: false,
        os: None,
        why: "所有目标的分发入口",
        check: Check::Cmd {
            min: Some("3.81"),
            pin: None,
        },
        fix: "scoop install make / choco install make / apt-get install -y make",
    },
    SpecDef {
        id: "git",
        scope: Scope::Core,
        optional: false,
        os: None,
        why: "提交、打 tag、git archive、pre-commit 钩子",
        check: Check::Cmd {
            min: Some("2.20"),
            pin: None,
        },
        fix: "winget install --id Git.Git -e / apt-get install -y git",
    },
    SpecDef {
        id: "cargo",
        scope: Scope::Core,
        optional: false,
        os: None,
        why: "构建 / fmt / clippy / test",
        check: Check::Cmd {
            min: Some("1.90"),
            pin: None,
        },
        fix: "rustup（MSRV 1.90）",
    },
    SpecDef {
        id: "rustc",
        scope: Scope::Core,
        optional: false,
        os: None,
        why: "编译器，与 rust-toolchain.toml 同步",
        check: Check::Cmd {
            min: Some("1.90"),
            pin: None,
        },
        fix: "rustup（MSRV 1.90）",
    },
    SpecDef {
        id: "rustfmt",
        scope: Scope::Core,
        optional: false,
        os: None,
        why: "make check 的 fmt 步",
        check: Check::Cmd {
            min: None,
            pin: None,
        },
        fix: "rustup component add rustfmt",
    },
    SpecDef {
        id: "clippy",
        scope: Scope::Core,
        optional: false,
        os: None,
        why: "make check 的 clippy 步",
        check: Check::CargoClippy,
        fix: "rustup component add clippy",
    },
    SpecDef {
        id: "git-remote",
        scope: Scope::Core,
        optional: true,
        os: None,
        why: "push / tag / release",
        check: Check::GitRemote,
        fix: "git remote add origin <url>",
    },
    SpecDef {
        id: "python",
        scope: Scope::Build,
        optional: true,
        os: None,
        why: "治理脚本与 make wheel 的解释器",
        check: Check::Python,
        fix: "装 Python 3.9+（或让 uv 提供：make wheel 走 uv）",
    },
    SpecDef {
        id: "uv",
        scope: Scope::Build,
        optional: true,
        os: None,
        why: "make wheel / wheel-smoke 的构建与安装",
        check: Check::Cmd {
            min: None,
            pin: None,
        },
        fix: "winget install --id astral-sh.uv -e / curl -LsSf https://astral.sh/uv/install.sh | sh",
    },
    SpecDef {
        id: "cargo-audit",
        scope: Scope::Release,
        optional: true,
        os: None,
        why: "make audit 的漏洞审计",
        check: Check::Cmd {
            min: None,
            pin: None,
        },
        fix: "cargo install cargo-audit --locked",
    },
];

struct ProfileDef {
    id: &'static str,
    title: &'static str,
    specs: &'static [SpecDef],
}

const FCMD_PROFILE: ProfileDef = ProfileDef {
    id: "fcmd",
    title: "Cargo workspace + maturin wheel",
    specs: FCMD_SPECS,
};

const SPEEDA_PROFILE: ProfileDef = ProfileDef {
    id: "speeda",
    title: "Tauri 桌面 + OCI Windows 制品",
    specs: SPEEDA_SPECS,
};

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

pub fn run(ctx: &Ctx, args: &ToolchainArgs, _verbosity: u8) -> ToolResult {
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
        Profile::Auto => {}
    }

    if let Some(profile) = detect(root) {
        return Ok(Resolved::Builtin(match profile {
            Profile::Speeda => &SPEEDA_PROFILE,
            _ => &FCMD_PROFILE,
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
        "{} 既不是 fcmd 也不是 speeda 仓库，也没有 toolchain.toml；\
         用 `--profile` 指定内置画像，或用 `--manifest` 指定清单",
        root.display()
    )))
}

fn detect(root: &Path) -> Option<Profile> {
    let is_speeda = root
        .join("apps/desktop/src-tauri/tauri.conf.json")
        .is_file()
        && root.join("crates/core/Cargo.toml").is_file();
    if is_speeda {
        return Some(Profile::Speeda);
    }
    let is_fcmd =
        root.join("crates/fcmd-core/Cargo.toml").is_file() && root.join("pyproject.toml").is_file();
    if is_fcmd {
        return Some(Profile::Fcmd);
    }
    None
}

/// `toolchain.toml`：项目自己声明要检查什么，不必往 fcmd 里加画像。
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestDoc {
    #[serde(default)]
    tool: Vec<ManifestTool>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestTool {
    id: String,
    #[serde(default)]
    min: Option<String>,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    optional: bool,
    #[serde(default)]
    why: Option<String>,
    #[serde(default)]
    fix: Option<String>,
    #[serde(default)]
    os: Option<String>,
    #[serde(default)]
    env: bool,
    #[serde(default)]
    dir: Option<String>,
}

fn load_manifest(path: &Path) -> Result<Vec<Spec>, FcmdError> {
    let text = std::fs::read_to_string(path)
        .map_err(|err| FcmdError::failure(format!("读不了 {}：{err}", path.display())))?;
    let doc: ManifestDoc = toml::from_str(&text).map_err(|err| {
        FcmdError::data(format!(
            "{} 不是合法的 toolchain.toml：{err}",
            path.display()
        ))
    })?;
    if doc.tool.is_empty() {
        return Err(FcmdError::data(format!(
            "{} 里没有 [[tool]] 条目",
            path.display()
        )));
    }

    let mut specs = Vec::with_capacity(doc.tool.len());
    for (index, item) in doc.tool.into_iter().enumerate() {
        let spec = build_spec(item, index)?;
        if specs.iter().any(|existing: &Spec| existing.id == spec.id) {
            return Err(FcmdError::data(format!("[[tool]] 的 id 重复：{}", spec.id)));
        }
        specs.push(spec);
    }
    Ok(specs)
}

fn build_spec(item: ManifestTool, index: usize) -> Result<Spec, FcmdError> {
    let id = item.id.trim().to_string();
    if id.is_empty() {
        return Err(FcmdError::data(format!(
            "第 {} 个 [[tool]] 缺少 id",
            index + 1
        )));
    }

    let scope = match item.scope.as_deref().unwrap_or("core") {
        "core" => Scope::Core,
        "build" => Scope::Build,
        "release" => Scope::Release,
        other => {
            return Err(FcmdError::data(format!(
                "{id}：scope 只能是 core / build / release，收到 {other}"
            )));
        }
    };

    let os = match item.os.as_deref().unwrap_or("any") {
        "any" => None,
        "windows" => Some(Os::Windows),
        "unix" => Some(Os::Unix),
        other => {
            return Err(FcmdError::data(format!(
                "{id}：os 只能是 any / windows / unix，收到 {other}"
            )));
        }
    };

    if item.env && item.dir.is_some() {
        return Err(FcmdError::data(format!("{id}：env 与 dir 不能同时设置")));
    }
    if item.min.is_some() && (item.env || item.dir.is_some()) {
        return Err(FcmdError::data(format!("{id}：min 只用于命令检查")));
    }

    let check = if item.env {
        CheckRt::Env
    } else if let Some(dir) = item.dir {
        CheckRt::Dir { rel: dir }
    } else {
        CheckRt::Cmd {
            min: item.min,
            pin: None,
        }
    };

    Ok(Spec {
        why: item
            .why
            .unwrap_or_else(|| format!("{id} 是项目声明的外部依赖")),
        fix: item
            .fix
            .unwrap_or_else(|| format!("装好 {id} 后重试（按项目文档）")),
        id,
        scope,
        optional: item.optional,
        os,
        check,
    })
}

fn evaluate(spec: &Spec, root: &Path) -> Outcome {
    match &spec.check {
        CheckRt::Cmd { min, pin } => check_command(spec, min.as_deref(), pin.as_deref()),
        CheckRt::Bash => check_bash(spec),
        CheckRt::CargoClippy => check_cargo_clippy(spec),
        CheckRt::PowerShell => check_powershell(spec),
        CheckRt::Python => check_python(spec),
        CheckRt::Env => check_env(spec),
        CheckRt::GitRemote => check_git_remote(spec, root),
        CheckRt::Msvc => check_msvc(spec),
        CheckRt::WebView2 => check_webview2(spec),
        CheckRt::SevenZip => check_seven_zip(spec, root),
        CheckRt::NsisCache => check_nsis(spec),
        CheckRt::Dir { rel } => check_dir(spec, root, rel),
        CheckRt::Oras => check_oras(spec, root),
    }
}

fn missing(spec: &Spec, detail: impl Into<String>) -> Outcome {
    if spec.optional {
        Outcome::warn(detail, Some(spec.fix.to_string()))
    } else {
        Outcome::fail(detail, Some(spec.fix.to_string()))
    }
}

fn check_command(spec: &Spec, min: Option<&str>, pin: Option<&str>) -> Outcome {
    let Some(path) = which(&spec.id) else {
        return missing(spec, format!("未安装（{}）", spec.why));
    };
    let line = capture(&path, &["--version"]);
    let Some(version) = line.as_deref().and_then(first_version) else {
        return Outcome::warn(
            format!("{}｜读不到版本号", path.display()),
            Some(format!("确认 `{} --version` 能正常输出", spec.id)),
        );
    };

    if let Some(min) = min
        && !version_at_least(&version, min)
    {
        let detail = format!("{}｜{version} 低于 {min}", path.display());
        return if spec.optional {
            Outcome::warn(detail, Some(spec.fix.to_string()))
        } else {
            Outcome::fail(detail, Some(spec.fix.to_string()))
        };
    }

    if let Some(pin) = pin
        && version != pin
    {
        return Outcome::warn(
            format!("{}｜仓库钉的是 {pin}", path.display()),
            Some(format!(
                "rustup override set {pin}（或改 rust-toolchain.toml 后重装）"
            )),
        );
    }

    Outcome::ok_version(Some(version), path.display().to_string())
}

fn check_bash(spec: &Spec) -> Outcome {
    let Some(path) = which("bash") else {
        return missing(spec, format!("未安装（{}）", spec.why));
    };

    let executed = Command::new(&path)
        .args(["-c", "printf fcmd-toolchain-probe"])
        .fcmd_output()
        .map(|output| {
            output.success() && String::from_utf8_lossy(&output.stdout).trim() == BASH_PROBE
        })
        .unwrap_or(false);

    let version = capture(&path, &["--version"]).and_then(|line| first_version(&line));

    if executed {
        Outcome::ok_version(version, path.display().to_string())
    } else {
        Outcome::warn(
            format!(
                "{}｜PATH 上的 bash 静默不执行脚本（Gow win-bash / WSL 存根）",
                path.display()
            ),
            Some("把 Git\\bin 放到 PATH 最前，或始终用 make 而不是直接 bash scripts/…".to_string()),
        )
    }
}

fn check_cargo_clippy(spec: &Spec) -> Outcome {
    let Some(cargo) = which("cargo") else {
        return missing(spec, format!("未安装（随 cargo：{}）", spec.why));
    };

    let output = Command::new(&cargo)
        .args(["clippy", "--version"])
        .fcmd_output();
    match output {
        Ok(output) if output.success() => {
            let text = String::from_utf8_lossy(&output.stdout).to_string();
            let version = first_line(&text).and_then(|line| first_version(&line));
            Outcome::ok_version(version, cargo.display().to_string())
        }
        _ => missing(spec, "cargo clippy 跑不起来（组件没装？）".to_string()),
    }
}

fn check_powershell(spec: &Spec) -> Outcome {
    for name in ["powershell", "pwsh"] {
        let Some(path) = which(name) else {
            continue;
        };
        let Some(version) = capture(
            &path,
            &[
                "-NoProfile",
                "-Command",
                "$PSVersionTable.PSVersion.ToString()",
            ],
        )
        .and_then(|line| first_version(&line)) else {
            continue;
        };
        if version_at_least(&version, "5.1") {
            return Outcome::ok_version(Some(version), path.display().to_string());
        }
        return Outcome::fail(
            format!("{}｜{version} 低于 5.1", path.display()),
            Some(spec.fix.to_string()),
        );
    }
    missing(spec, format!("未安装（{}）", spec.why))
}

fn check_python(spec: &Spec) -> Outcome {
    for name in ["python3", "python"] {
        let Some(path) = which(name) else {
            continue;
        };
        // 用 output() 而不是 status()：Windows 的假 python 会把商店提示打到 stderr，
        // 体检不该把这种噪声漏到用户的终端里。
        let usable = Command::new(&path)
            .args(["-c", "import sys; sys.exit(0)"])
            .fcmd_output()
            .map(|output| output.success())
            .unwrap_or(false);
        if usable {
            let version = capture(&path, &["--version"]).and_then(|line| first_version(&line));
            return Outcome::ok_version(version, path.display().to_string());
        }
    }

    if which("uv").is_some() {
        return Outcome::ok("由 uv 提供（make wheel 走 uv run）");
    }

    missing(spec, format!("未安装（{}）", spec.why))
}

fn check_env(spec: &Spec) -> Outcome {
    match std::env::var_os(&spec.id) {
        Some(value) if !value.is_empty() => Outcome::ok(format!("已设置（{} 字符）", value.len())),
        _ => missing(spec, format!("未设置（{}）", spec.why)),
    }
}

fn check_git_remote(spec: &Spec, root: &Path) -> Outcome {
    let Some(git) = which("git") else {
        return Outcome::warn(
            "git 未安装，无法检查远端".to_string(),
            Some(spec.fix.to_string()),
        );
    };

    let remotes: Vec<String> = Command::new(&git)
        .arg("-C")
        .arg(root)
        .arg("remote")
        .fcmd_output()
        .ok()
        .map(|output| {
            String::from_utf8_lossy(&output.stdout)
                .split_whitespace()
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    if remotes.is_empty() {
        Outcome::warn(
            format!("没有配置远端（{}）", spec.why),
            Some(spec.fix.to_string()),
        )
    } else {
        Outcome::ok(remotes.join(" "))
    }
}

#[cfg(windows)]
fn check_msvc(spec: &Spec) -> Outcome {
    let program_files = std::env::var("ProgramFiles(x86)")
        .unwrap_or_else(|_| r"C:\Program Files (x86)".to_string());
    let vswhere = Path::new(&program_files)
        .join("Microsoft Visual Studio")
        .join("Installer")
        .join("vswhere.exe");

    if vswhere.is_file() {
        let version = capture(
            &vswhere,
            &[
                "-latest",
                "-products",
                "*",
                "-requires",
                "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
                "-property",
                "installationVersion",
            ],
        )
        .and_then(|line| first_version(&line));
        if let Some(version) = version {
            return Outcome::ok_version(
                Some(version),
                "Visual Studio Build Tools（VC.Tools.x86.x64）".to_string(),
            );
        }
    }

    missing(spec, format!("未装 VC.Tools（{}）", spec.why))
}

#[cfg(not(windows))]
fn check_msvc(spec: &Spec) -> Outcome {
    missing(spec, format!("仅 Windows 需要（{}）", spec.why))
}

#[cfg(windows)]
fn check_webview2(spec: &Spec) -> Outcome {
    const KEY: &str = r"HKLM\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";

    let version = Command::new("reg")
        .args(["query", KEY, "/v", "pv"])
        .fcmd_output()
        .ok()
        .filter(|output| output.success())
        .and_then(|output| {
            let text = String::from_utf8_lossy(&output.stdout).to_string();
            text.lines()
                .find(|line| line.contains("REG_SZ"))
                .and_then(|line| line.split_whitespace().last().map(str::to_string))
                .and_then(|value| first_version(&value))
        });

    match version {
        Some(version) => Outcome::ok_version(Some(version), "WebView2 Runtime 已安装".to_string()),
        None => missing(spec, format!("未检测到 WebView2（{}）", spec.why)),
    }
}

#[cfg(not(windows))]
fn check_webview2(spec: &Spec) -> Outcome {
    missing(spec, format!("仅 Windows 需要（{}）", spec.why))
}

#[cfg(windows)]
fn check_seven_zip(spec: &Spec, root: &Path) -> Outcome {
    let mut candidates: Vec<PathBuf> = vec![root.join("scripts/.tools/7z/7z.exe")];
    if let Ok(program_files) = std::env::var("ProgramFiles") {
        candidates.push(Path::new(&program_files).join("7-Zip").join("7z.exe"));
    }
    if let Some(path) = which("7z") {
        candidates.push(path);
    }

    let mut broken = None;
    for candidate in candidates {
        if !candidate.is_file() {
            continue;
        }
        let Some(dir) = candidate.parent() else {
            continue;
        };
        let sfx = ["7z.sfx", "7zCon.sfx"]
            .iter()
            .map(|name| dir.join(name))
            .find(|path| path.is_file());
        if let Some(sfx) = sfx {
            let name = sfx
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| "sfx".to_string());
            return Outcome::ok(format!("{}（SFX：{name}）", candidate.display()));
        }
        broken = Some(candidate);
    }

    match broken {
        Some(candidate) => Outcome::warn(
            format!("{}｜缺 7z.sfx，便携包打不出来", candidate.display()),
            Some(spec.fix.to_string()),
        ),
        None => missing(spec, format!("未安装（{}）", spec.why)),
    }
}

#[cfg(not(windows))]
fn check_seven_zip(spec: &Spec, _root: &Path) -> Outcome {
    missing(spec, format!("仅 Windows 需要（{}）", spec.why))
}

#[cfg(windows)]
fn check_nsis(spec: &Spec) -> Outcome {
    let cached = std::env::var("LOCALAPPDATA").ok().map(|dir| {
        Path::new(&dir)
            .join("tauri")
            .join("NSIS")
            .join("makensis.exe")
    });

    match cached {
        Some(path) if path.is_file() => Outcome::ok(path.display().to_string()),
        _ => missing(spec, format!("未缓存（{}）", spec.why)),
    }
}

#[cfg(not(windows))]
fn check_nsis(spec: &Spec) -> Outcome {
    missing(spec, format!("仅 Windows 需要（{}）", spec.why))
}

fn check_dir(spec: &Spec, root: &Path, rel: &str) -> Outcome {
    if root.join(rel).exists() {
        Outcome::ok(format!("{rel} 可用"))
    } else {
        missing(spec, format!("{}（{}）", rel, spec.why))
    }
}

fn check_oras(spec: &Spec, root: &Path) -> Outcome {
    let mut candidates = vec![root.join("scripts/.tools/oras/oras.exe")];
    if let Some(path) = which("oras") {
        candidates.push(path);
    }

    let Some(bin) = candidates.into_iter().find(|path| path.is_file()) else {
        return missing(spec, format!("未安装（{}）", spec.why));
    };

    let version = capture(&bin, &["version"]).and_then(|line| first_version(&line));
    match version {
        Some(version) if version_at_least(&version, "1.0") => {
            Outcome::ok_version(Some(version), bin.display().to_string())
        }
        _ => Outcome::warn(
            format!("{}｜oras version 输出异常", bin.display()),
            Some(spec.fix.to_string()),
        ),
    }
}

/// PATH 查找：Windows 上补全 PATHEXT，避免把 `git` 这类无扩展名的 shim 漏掉。
fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let names = command_candidates(name);
    for dir in std::env::split_paths(&path) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        for candidate in &names {
            let full = dir.join(candidate);
            if full.is_file() {
                return Some(full);
            }
        }
    }
    None
}

fn command_candidates(name: &str) -> Vec<String> {
    let mut names = vec![name.to_string()];
    if cfg!(windows) && Path::new(name).extension().is_none() {
        for ext in [".exe", ".cmd", ".bat", ".com"] {
            names.push(format!("{name}{ext}"));
        }
    }
    names
}

fn capture(program: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).fcmd_output().ok()?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    if let Some(line) = first_line(&stdout) {
        return Some(line);
    }
    if !output.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        return first_line(&stderr);
    }
    None
}

fn first_line(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}

/// 从任意 `--version` 输出里取第一个版本号（数字与点，去掉尾部点）。
fn first_version(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if !bytes[index].is_ascii_digit() {
            index += 1;
            continue;
        }
        let start = index;
        let mut end = index;
        while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.') {
            end += 1;
        }
        let mut candidate = &text[start..end];
        while candidate.ends_with('.') {
            candidate = &candidate[..candidate.len() - 1];
        }
        if !candidate.is_empty() {
            return Some(candidate.to_string());
        }
        index = end;
    }
    None
}

fn version_at_least(current: &str, minimum: &str) -> bool {
    let current = version_parts(current);
    let minimum = version_parts(minimum);
    for index in 0..3 {
        let left = current.get(index).copied().unwrap_or(0);
        let right = minimum.get(index).copied().unwrap_or(0);
        if left > right {
            return true;
        }
        if left < right {
            return false;
        }
    }
    true
}

fn version_parts(version: &str) -> Vec<u64> {
    version
        .split('.')
        .filter_map(|part| part.parse::<u64>().ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("fcmd-toolchain-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("建临时目录");
        dir
    }

    #[test]
    fn extracts_version_from_noisy_lines() {
        assert_eq!(
            first_version("git version 2.53.0.windows.2").as_deref(),
            Some("2.53.0")
        );
        assert_eq!(first_version("GNU Make 3.81").as_deref(), Some("3.81"));
        assert_eq!(first_version("v25.2.1").as_deref(), Some("25.2.1"));
        assert_eq!(
            first_version("5.1.26100.10248").as_deref(),
            Some("5.1.26100.10248")
        );
        assert_eq!(
            first_version("bash version 5.2.37(1)-release").as_deref(),
            Some("5.2.37")
        );
        assert_eq!(first_version("no digits here"), None);
    }

    #[test]
    fn compares_versions_by_first_three_parts() {
        assert!(version_at_least("5.2.37", "4.0"));
        assert!(version_at_least("22.19.0", "22.19"));
        assert!(!version_at_least("3.80", "3.81"));
        assert!(version_at_least("3.81", "3.81"));
        assert!(!version_at_least("1.99", "1.100"));
        assert!(version_at_least("1.100.0", "1.90"));
    }

    #[test]
    fn scope_covers_narrower_stages() {
        assert!(Scope::All.covers(Scope::Release));
        assert!(Scope::Release.covers(Scope::Build));
        assert!(Scope::Build.covers(Scope::Core));
        assert!(!Scope::Core.covers(Scope::Build));
        assert!(!Scope::Build.covers(Scope::Release));
    }

    #[test]
    fn detects_speeda_before_fcmd() {
        let root = temp("detect-speeda");
        std::fs::create_dir_all(root.join("apps/desktop/src-tauri")).unwrap();
        std::fs::create_dir_all(root.join("crates/core")).unwrap();
        std::fs::write(root.join("apps/desktop/src-tauri/tauri.conf.json"), "{}").unwrap();
        std::fs::write(root.join("crates/core/Cargo.toml"), "[package]\n").unwrap();
        assert_eq!(detect(&root), Some(Profile::Speeda));
    }

    #[test]
    fn detects_fcmd_layout() {
        let root = temp("detect-fcmd");
        std::fs::create_dir_all(root.join("crates/fcmd-core")).unwrap();
        std::fs::write(root.join("crates/fcmd-core/Cargo.toml"), "[package]\n").unwrap();
        std::fs::write(root.join("pyproject.toml"), "[project]\n").unwrap();
        assert_eq!(detect(&root), Some(Profile::Fcmd));
    }

    #[test]
    fn unknown_layout_is_not_detected() {
        let root = temp("detect-unknown");
        assert_eq!(detect(&root), None);
    }

    #[test]
    fn spec_ids_are_unique_and_have_fixes() {
        for profile in [&FCMD_PROFILE, &SPEEDA_PROFILE] {
            let mut seen = std::collections::BTreeSet::new();
            for spec in profile.specs {
                assert!(!spec.id.is_empty());
                assert!(seen.insert(spec.id), "{} 里 {} 重复", profile.id, spec.id);
                assert!(!spec.fix.is_empty(), "{} 缺少装法", spec.id);
                assert!(!spec.why.is_empty(), "{} 缺少缺了会怎样的说明", spec.id);
            }
        }
    }

    #[test]
    fn windows_only_checks_are_marked_windows() {
        for spec in SPEEDA_SPECS {
            let windows_only = matches!(
                spec.check,
                Check::Msvc | Check::WebView2 | Check::SevenZip | Check::NsisCache
            );
            if windows_only {
                assert_eq!(
                    spec.os,
                    Some(Os::Windows),
                    "{} 必须只在 Windows 检查",
                    spec.id
                );
            }
        }
    }

    #[test]
    fn env_check_reports_presence_only() {
        // 复用一定存在的 PATH：只断言「不回显值」，不去改进程环境（H7 与 §5.2 的无人值守原则）。
        let value = std::env::var("PATH").expect("PATH 一定存在");
        let spec = Spec {
            id: "PATH".to_string(),
            scope: Scope::Core,
            optional: false,
            os: None,
            why: "测试".to_string(),
            check: CheckRt::Env,
            fix: "export PATH=…".to_string(),
        };
        let outcome = evaluate(&spec, Path::new("."));
        assert_eq!(outcome.status, Status::Ok);
        assert!(outcome.detail.starts_with("已设置"));
        assert!(!outcome.detail.contains(&value));
    }

    #[test]
    fn missing_optional_check_warns_instead_of_failing() {
        let spec = Spec {
            id: "definitely-not-a-real-command-fcmd".to_string(),
            scope: Scope::Core,
            optional: true,
            os: None,
            why: "测试".to_string(),
            check: CheckRt::Cmd {
                min: None,
                pin: None,
            },
            fix: "noop".to_string(),
        };
        let outcome = evaluate(&spec, Path::new("."));
        assert_eq!(outcome.status, Status::Warn);
    }

    #[test]
    fn dir_check_uses_project_root() {
        let root = temp("dir-check");
        std::fs::create_dir_all(root.join("apps/desktop/node_modules")).unwrap();
        let spec = Spec {
            id: "ui-deps".to_string(),
            scope: Scope::Build,
            optional: true,
            os: None,
            why: "测试".to_string(),
            check: CheckRt::Dir {
                rel: "apps/desktop/node_modules".to_string(),
            },
            fix: "noop".to_string(),
        };
        assert_eq!(evaluate(&spec, &root).status, Status::Ok);
    }

    #[test]
    fn manifest_builds_specs_from_toml() {
        let root = temp("manifest-ok");
        let path = root.join("toolchain.toml");
        std::fs::write(
            &path,
            "[[tool]]\nid = \"git\"\nmin = \"2.0\"\n\n[[tool]]\nid = \"SOME_ENV\"\nenv = true\noptional = true\n",
        )
        .unwrap();

        let specs = load_manifest(&path).expect("清单应能解析");
        assert_eq!(specs.len(), 2);
        assert_eq!(specs[0].id, "git");
        assert_eq!(specs[0].fix, "装好 git 后重试（按项目文档）");
        assert!(matches!(
            &specs[0].check,
            CheckRt::Cmd { min: Some(min), .. } if min == "2.0"
        ));
        assert!(matches!(&specs[1].check, CheckRt::Env));
        assert!(specs[1].optional);
    }

    #[test]
    fn manifest_rejects_bad_input() {
        let root = temp("manifest-bad");
        let path = root.join("toolchain.toml");

        for bad in [
            "[[tool]]\nid = \"x\"\nscope = \"weird\"\n",
            "[[tool]]\nid = \"x\"\nos = \"beos\"\n",
            "[[tool]]\nid = \"x\"\nenv = true\ndir = \"src\"\n",
            "[[tool]]\nid = \"x\"\nmin = \"1\"\nenv = true\n",
            "[[tool]]\nid = \"git\"\nbogus = 1\n",
            "[[tool]]\nid = \"\"\n",
            "",
        ] {
            std::fs::write(&path, bad).unwrap();
            assert_eq!(
                load_manifest(&path).unwrap_err().kind(),
                "data",
                "该清单应被拒绝：{bad}"
            );
        }

        std::fs::write(&path, "[[tool]]\nid = \"git\"\n[[tool]]\nid = \"git\"\n").unwrap();
        assert_eq!(load_manifest(&path).unwrap_err().kind(), "data");
    }
}
