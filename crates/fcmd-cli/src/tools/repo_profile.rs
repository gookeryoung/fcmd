//! 仓库画像：内置布局识别 + `$FCMD_HOME/profiles/<id>.toml` 配置加载（ADR 0039）。
//!
//! `release` 与 `toolchain` 共用同一份画像来源：内置 fcmd / speeda / wslman 以 TOML
//! 资源内嵌，用户可在 `~/.fcmd/profiles/<id>.toml` 覆盖同名画像或新增自定义画像。

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use fcmd_core::FcmdError;
use serde::Deserialize;

/// 当前画像 schema 版本；旧文件缺 `schema_version` 按 1 处理。
const PROFILE_SCHEMA_VERSION: u32 = 2;

const BUILTIN_FCMD: &str = include_str!("repo/profiles/fcmd.toml");
const BUILTIN_SPEEDA: &str = include_str!("repo/profiles/speeda.toml");
const BUILTIN_WSLMAN: &str = include_str!("repo/profiles/wslman.toml");

/// 已知仓库布局；用于无 `--profile` 时的自动识别，画像是哪个配置由 id 映射。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RepoProfile {
    /// 本仓库：Cargo workspace + maturin wheel。
    Fcmd,
    /// Tauri 桌面 + OCI Windows 制品。
    Speeda,
    /// Tauri 桌面 + Windows 安装包（NSIS / 便携 zip）。
    Wslman,
}

impl RepoProfile {
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Fcmd => "fcmd",
            Self::Speeda => "speeda",
            Self::Wslman => "wslman",
        }
    }

    /// 按目录布局识别仓库画像；不认识的布局返回 `None`。
    ///
    /// speeda 与 wslman 都有 `apps/desktop/src-tauri/tauri.conf.json` 与
    /// `crates/core/Cargo.toml`，必须先靠 core 包名（`wslman-*` / `speeda-*`）
    /// 区分；包名读不出来时才退回目录特征（`crates/server` / `crates/cli`）。
    pub(crate) fn detect(root: &Path) -> Option<Self> {
        let tauri = root.join("apps/desktop/src-tauri/tauri.conf.json");
        let core = root.join("crates/core/Cargo.toml");
        if tauri.is_file() && core.is_file() {
            let package = std::fs::read_to_string(&core)
                .ok()
                .and_then(|text| package_name(&text));
            if package
                .as_deref()
                .is_some_and(|name| name.starts_with("wslman"))
            {
                return Some(Self::Wslman);
            }
            if package
                .as_deref()
                .is_some_and(|name| name.starts_with("speeda"))
            {
                return Some(Self::Speeda);
            }
            if !root.join("crates/server").exists() && root.join("crates/cli/Cargo.toml").is_file()
            {
                return Some(Self::Wslman);
            }
            return Some(Self::Speeda);
        }
        let is_fcmd = root.join("crates/fcmd-core/Cargo.toml").is_file()
            && root.join("pyproject.toml").is_file();
        is_fcmd.then_some(Self::Fcmd)
    }
}

/// 从 Cargo.toml 的 `[package]` 段读 `name = "..."`，不引入 TOML 解析依赖。
fn package_name(text: &str) -> Option<String> {
    let mut in_package = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
            continue;
        }
        if !in_package {
            continue;
        }
        if let Some(rest) = line.strip_prefix("name")
            && let Some((_, value)) = rest.split_once('=')
        {
            let name = value.trim().trim_matches('"').trim_matches('\'');
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }
    None
}

pub(crate) fn profiles_dir(home: &Path) -> PathBuf {
    home.join("profiles")
}

/// 内置画像的原始 TOML（`init` 导出与 `show` 回退用）。
pub(crate) fn builtin_profile_toml(id: &str) -> Option<&'static str> {
    match id {
        "fcmd" => Some(BUILTIN_FCMD),
        "speeda" => Some(BUILTIN_SPEEDA),
        "wslman" => Some(BUILTIN_WSLMAN),
        _ => None,
    }
}

/// 一份仓库画像：`[release]` 与 `[[tool]]` 至少有一段；消费方按需取用。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProfileDef {
    pub id: String,
    pub title: String,
    pub schema_version: u32,
    /// 按仓库绝对路径（或 `~/...`）映射到本画像；仅用户画像生效。
    pub repos: Vec<String>,
    pub detect: Option<DetectRules>,
    pub release: Option<ReleaseProfile>,
    pub tools: Option<Vec<ToolSpecDef>>,
}

/// 画像的声明式自动识别规则（ADR 0039 P1）：路径相对仓库根。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DetectRules {
    pub all: Vec<String>,
    pub any: Vec<String>,
    pub none: Vec<String>,
    pub package_prefix: Option<PackagePrefixRule>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PackagePrefixRule {
    pub path: String,
    pub value: String,
}

impl DetectRules {
    fn matches(&self, root: &Path) -> bool {
        self.all.iter().all(|path| root.join(path).exists())
            && (self.any.is_empty() || self.any.iter().any(|path| root.join(path).exists()))
            && self.none.iter().all(|path| !root.join(path).exists())
            && self.package_prefix.as_ref().is_none_or(|rule| {
                std::fs::read_to_string(root.join(&rule.path))
                    .ok()
                    .and_then(|text| package_name(&text))
                    .is_some_and(|name| name.starts_with(&rule.value))
            })
    }
}

impl ProfileDef {
    pub(crate) fn release(&self) -> Result<&ReleaseProfile, FcmdError> {
        self.release.as_ref().ok_or_else(|| {
            FcmdError::precondition(format!("画像 {} 没有 [release] 配置", self.id))
                .with_code("profile.unsupported")
                .with_hint(format!(
                    "在 $FCMD_HOME/profiles/{}.toml 增加 [release] 段，或用 --profile 换一个画像",
                    self.id
                ))
        })
    }

    pub(crate) fn tools(&self) -> Result<&[ToolSpecDef], FcmdError> {
        self.tools.as_deref().ok_or_else(|| {
            FcmdError::precondition(format!("画像 {} 没有 [[tool]] 配置", self.id))
                .with_code("profile.unsupported")
                .with_hint(format!(
                    "在 $FCMD_HOME/profiles/{}.toml 增加 [[tool]] 条目，或用 --manifest 指定清单",
                    self.id
                ))
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReleaseProfile {
    pub targets: Vec<TargetDef>,
    pub gates: Vec<Vec<String>>,
    pub readme: Option<String>,
    pub tag_supported: bool,
    /// 是否有 PyPI 分发阶段；wslman 只发 Release 附件。
    pub publishes_pypi: bool,
    /// 安装包类产物（`release/` 目录 + 清单 + 构建 / 自检钩子）；没有则为 `None`。
    pub installer: Option<InstallerDef>,
    /// CNB push 门禁的 context 括号名（按画像配置）。
    pub push_gates: Vec<String>,
    /// CNB tag 流水线的 context 括号名。
    pub tag_gates: Vec<String>,
    pub next_steps: NextSteps,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct NextSteps {
    pub plan: Option<Vec<String>>,
    pub publish: Option<Vec<String>>,
    pub apply: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InstallerDef {
    /// 本地产物目录（相对仓库根）。
    pub dir: String,
    /// 校验清单文件名（`<sha256>  <文件名>`）。
    pub manifest: String,
    /// 单个安装器产物的体积上限（只作用于文件名含 `max_size_contains` 的产物）。
    pub max_size: u64,
    pub max_size_contains: String,
    /// 期望的安装器产物名模板，支持 `{version}` 与 `{arch}` 占位。
    pub files: Vec<String>,
    /// 打包钩子命令（相对仓库根执行）。
    pub package: Vec<String>,
    /// 制品自检钩子命令（相对仓库根执行）；空数组表示不跑自检钩子。
    pub artifacts: Vec<String>,
    /// 上传前用 minisign 给校验清单生成 `<manifest>.minisig`（默认关闭）。
    pub sign_manifest: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TargetDef {
    WorkspaceVersion {
        path: String,
    },
    PackageVersion {
        path: String,
    },
    JsonVersion {
        path: String,
    },
    LockPackages {
        path: String,
        names: Vec<String>,
        optional: bool,
    },
    VersionTag {
        path: String,
    },
}

impl TargetDef {
    pub(crate) fn path(&self) -> &str {
        match self {
            Self::WorkspaceVersion { path }
            | Self::PackageVersion { path }
            | Self::JsonVersion { path }
            | Self::VersionTag { path }
            | Self::LockPackages { path, .. } => path,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ToolSpecDef {
    pub id: String,
    pub kind: ToolKind,
    pub min: Option<String>,
    pub pin: Option<String>,
    pub scope: ToolScope,
    pub optional: bool,
    pub why: String,
    pub fix: String,
    pub os: Option<ToolOs>,
    pub dir: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToolKind {
    Cmd,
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
    Dir,
    Oras,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToolScope {
    Core,
    Build,
    Release,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToolOs {
    Windows,
    Unix,
}

/// 运行期画像表：内置三份 + `$FCMD_HOME/profiles/*.toml` 覆盖 / 新增。
#[derive(Debug, Clone)]
pub(crate) struct ProfileCatalog {
    profiles: BTreeMap<String, ProfileDef>,
    user_ids: BTreeSet<String>,
    home: Option<PathBuf>,
}

/// `config profile list` 用的一条画像摘要。
#[derive(Debug, Clone)]
pub(crate) struct ProfileEntry {
    pub id: String,
    pub title: String,
    pub builtin: bool,
    pub user: bool,
    pub has_release: bool,
    pub has_tools: bool,
    pub has_detect: bool,
    pub schema_version: u32,
    pub repos: Vec<String>,
}

impl ProfileCatalog {
    /// 只加载内置画像（测试与内置快照用）。
    pub(crate) fn builtins() -> Result<Self, FcmdError> {
        let mut profiles = BTreeMap::new();
        for id in ["fcmd", "speeda", "wslman"] {
            let text = builtin_profile_toml(id).expect("内置画像名单与资源一致");
            profiles.insert(
                id.to_string(),
                parse_profile(id, text, &format!("内置画像 {id}"))?,
            );
        }
        Ok(Self {
            profiles,
            user_ids: BTreeSet::new(),
            home: None,
        })
    }

    /// 加载内置画像并用 `$FCMD_HOME/profiles/<id>.toml` 覆盖；目录不存在视为无覆盖。
    pub(crate) fn load(home: &Path) -> Result<Self, FcmdError> {
        let mut catalog = Self::builtins()?;
        // `repos` 里的 `~` 指用户目录（USERPROFILE / HOME），不是 FCMD_HOME。
        catalog.home = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from);
        let dir = profiles_dir(home);
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(catalog),
            Err(err) => {
                return Err(invalid_config(
                    &dir.display().to_string(),
                    format!("读不了目录：{err}"),
                ));
            }
        };
        let mut paths = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|err| {
                invalid_config(&dir.display().to_string(), format!("读不了目录项：{err}"))
            })?;
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("toml") || !path.is_file() {
                continue;
            }
            paths.push(path);
        }
        paths.sort();
        for path in paths {
            let Some(id) = path.file_stem().and_then(|stem| stem.to_str()) else {
                return Err(invalid_config(
                    &path.display().to_string(),
                    "文件名不是合法的画像 id",
                ));
            };
            validate_id(id, &path.display().to_string())?;
            let text = std::fs::read_to_string(&path).map_err(|err| {
                invalid_config(&path.display().to_string(), format!("读不了文件：{err}"))
            })?;
            let profile = parse_profile(id, &text, &path.display().to_string())?;
            catalog.profiles.insert(id.to_string(), profile);
            catalog.user_ids.insert(id.to_string());
        }
        Ok(catalog)
    }

    pub(crate) fn get(&self, id: &str) -> Result<&ProfileDef, FcmdError> {
        self.profiles.get(id).ok_or_else(|| {
            FcmdError::precondition(format!("未知仓库画像：{id}"))
                .with_code("profile.unknown")
                .with_hint(format!(
                    "可用画像：{}；自定义画像放到 $FCMD_HOME/profiles/<id>.toml",
                    self.profiles
                        .keys()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" / ")
                ))
        })
    }

    pub(crate) fn entries(&self) -> Vec<ProfileEntry> {
        self.profiles
            .values()
            .map(|profile| ProfileEntry {
                id: profile.id.clone(),
                title: profile.title.clone(),
                builtin: builtin_profile_toml(&profile.id).is_some(),
                user: self.user_ids.contains(&profile.id),
                has_release: profile.release.is_some(),
                has_tools: profile.tools.is_some(),
                has_detect: profile.detect.is_some(),
                schema_version: profile.schema_version,
                repos: profile.repos.clone(),
            })
            .collect()
    }

    pub(crate) fn user_count(&self) -> usize {
        self.user_ids.len()
    }

    pub(crate) fn is_user(&self, id: &str) -> bool {
        self.user_ids.contains(id)
    }

    /// 自动识别：先按用户画像 `repos` 路径映射（优先于规则），再匹配用户 `[detect]`，
    /// 再回退内置三仓库目录布局；都不匹配返回 `None`。
    pub(crate) fn detect_auto(&self, root: &Path) -> Result<Option<&ProfileDef>, FcmdError> {
        let mapped: Vec<&ProfileDef> = self
            .profiles
            .values()
            .filter(|profile| {
                self.user_ids.contains(&profile.id)
                    && profile
                        .repos
                        .iter()
                        .any(|entry| repo_path_matches(entry, self.home.as_deref(), root))
            })
            .collect();
        if mapped.len() > 1 {
            let ids = mapped
                .iter()
                .map(|profile| profile.id.as_str())
                .collect::<Vec<_>>()
                .join(" / ");
            return Err(FcmdError::precondition(format!(
                "多个用户画像的 repos 同时映射到仓库 {}：[{ids}]",
                root.display()
            ))
            .with_code("profile.ambiguous")
            .with_hint("用 --profile <id> 显式指定，或只在一个画像的 repos 中保留该路径"));
        }
        if let Some(profile) = mapped.first() {
            return Ok(Some(*profile));
        }
        let mut matched: Vec<&ProfileDef> = self
            .profiles
            .values()
            .filter(|profile| {
                self.user_ids.contains(&profile.id)
                    && profile
                        .detect
                        .as_ref()
                        .is_some_and(|rules| rules.matches(root))
            })
            .collect();
        if matched.len() > 1 {
            let ids = matched
                .iter()
                .map(|profile| profile.id.as_str())
                .collect::<Vec<_>>()
                .join(" / ");
            return Err(FcmdError::precondition(format!(
                "多个用户画像同时匹配 {}：[{ids}]",
                root.display()
            ))
            .with_code("profile.ambiguous")
            .with_hint("用 --profile <id> 显式指定，或收紧画像的 [detect] 规则"));
        }
        if let Some(profile) = matched.pop() {
            return Ok(Some(profile));
        }
        match RepoProfile::detect(root) {
            Some(detected) => Ok(Some(self.get(detected.id())?)),
            None => Ok(None),
        }
    }

    /// 按 `--profile` 或自动识别选画像；`auto` 等价于未指定。
    pub(crate) fn select<'a>(
        &'a self,
        root: &Path,
        explicit: Option<&str>,
    ) -> Result<&'a ProfileDef, FcmdError> {
        if let Some(id) = explicit.filter(|id| *id != "auto") {
            return self.get(id);
        }
        self.detect_auto(root)?.ok_or_else(|| {
            FcmdError::precondition(format!(
                "{} 既不是 fcmd、speeda 也不是 wslman 仓库：没有用户画像 [detect] 命中，也找不到 crates/fcmd-core 或 apps/desktop/src-tauri/tauri.conf.json",
                root.display()
            ))
            .with_hint("用 --profile <id> 指定画像，或在 $FCMD_HOME/profiles/<id>.toml 增加 [detect] / repos 规则")
        })
    }
}

fn expand_repo_entry(entry: &str, home: Option<&Path>) -> PathBuf {
    let trimmed = entry.trim();
    if trimmed == "~" {
        return home
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from(trimmed));
    }
    if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
    {
        return home
            .map(|home| home.join(rest))
            .unwrap_or_else(|| PathBuf::from(trimmed));
    }
    PathBuf::from(trimmed)
}

fn repo_path_matches(entry: &str, home: Option<&Path>, root: &Path) -> bool {
    let configured = expand_repo_entry(entry, home);
    let (Ok(configured), Ok(root)) = (
        std::fs::canonicalize(&configured),
        std::fs::canonicalize(root),
    ) else {
        return false;
    };
    same_repo_path(&configured, &root)
}

#[cfg(windows)]
fn same_repo_path(a: &Path, b: &Path) -> bool {
    a == b
        || a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
}

#[cfg(not(windows))]
fn same_repo_path(a: &Path, b: &Path) -> bool {
    a == b
}

fn validate_id(id: &str, source: &str) -> Result<(), FcmdError> {
    if id.trim().is_empty() || id == "auto" {
        return Err(invalid_config(
            source,
            "画像 id 不能为空，也不能使用保留值 auto",
        ));
    }
    Ok(())
}

fn invalid_config(source: &str, detail: impl std::fmt::Display) -> FcmdError {
    FcmdError::precondition(format!("画像配置无效（{source}）：{detail}"))
        .with_code("profile.invalid")
        .with_hint(
            "检查 $FCMD_HOME/profiles/<id>.toml 的字段名、类型与取值；可用 fcmd config profile show <id> 对照当前 schema，或在备份后用 fcmd config profile init <id> --force 重新导出",
        )
}

fn default_profile_schema_version() -> u32 {
    1
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawProfileDoc {
    title: String,
    #[serde(default = "default_profile_schema_version")]
    schema_version: u32,
    #[serde(default)]
    repos: Vec<String>,
    #[serde(default)]
    detect: Option<RawDetect>,
    #[serde(default)]
    release: Option<RawRelease>,
    #[serde(default, rename = "tool")]
    tools: Option<Vec<RawTool>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDetect {
    #[serde(default)]
    all: Vec<String>,
    #[serde(default)]
    any: Vec<String>,
    #[serde(default)]
    none: Vec<String>,
    #[serde(default)]
    package_prefix: Option<RawPackagePrefix>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPackagePrefix {
    path: String,
    value: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRelease {
    #[serde(default)]
    readme: Option<String>,
    #[serde(default)]
    tag_supported: Option<bool>,
    #[serde(default)]
    publishes_pypi: Option<bool>,
    #[serde(default, rename = "target")]
    targets: Vec<RawTarget>,
    #[serde(default)]
    gates: Vec<Vec<String>>,
    #[serde(default)]
    push_gates: Vec<String>,
    #[serde(default)]
    tag_gates: Vec<String>,
    #[serde(default)]
    installer: Option<RawInstaller>,
    #[serde(default)]
    next_steps: Option<RawNextSteps>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTarget {
    kind: String,
    path: String,
    #[serde(default)]
    names: Vec<String>,
    #[serde(default)]
    optional: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawInstaller {
    dir: String,
    manifest: String,
    max_size: u64,
    max_size_contains: String,
    files: Vec<String>,
    package: Vec<String>,
    #[serde(default)]
    artifacts: Vec<String>,
    #[serde(default)]
    sign_manifest: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawNextSteps {
    #[serde(default)]
    plan: Option<Vec<String>>,
    #[serde(default)]
    publish: Option<Vec<String>>,
    #[serde(default)]
    apply: Option<Vec<String>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawTool {
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) kind: Option<String>,
    #[serde(default)]
    pub(crate) min: Option<String>,
    #[serde(default)]
    pub(crate) pin: Option<String>,
    #[serde(default)]
    pub(crate) scope: Option<String>,
    #[serde(default)]
    pub(crate) optional: bool,
    #[serde(default)]
    pub(crate) why: Option<String>,
    #[serde(default)]
    pub(crate) fix: Option<String>,
    #[serde(default)]
    pub(crate) os: Option<String>,
    #[serde(default)]
    pub(crate) env: bool,
    #[serde(default)]
    pub(crate) dir: Option<String>,
}

fn parse_profile(id: &str, text: &str, source: &str) -> Result<ProfileDef, FcmdError> {
    validate_id(id, source)?;
    let doc: RawProfileDoc = toml::from_str(text).map_err(|err| invalid_config(source, err))?;
    let title = require_non_empty(source, "title", &doc.title)?;
    if doc.schema_version == 0 {
        return Err(invalid_config(source, "schema_version 必须大于 0"));
    }
    if doc.schema_version > PROFILE_SCHEMA_VERSION {
        return Err(FcmdError::precondition(format!(
            "画像配置无效（{source}）：schema_version = {} 高于当前支持的 {PROFILE_SCHEMA_VERSION}",
            doc.schema_version
        ))
        .with_code("profile.invalid")
        .with_hint("升级 fcmd 到支持该 schema 的版本；先备份画像，可用 fcmd config profile show <id> 查看当前版本示例"));
    }
    let repos = validate_repo_paths(doc.repos, source, doc.schema_version)?;
    let detect = match doc.detect {
        Some(raw) => Some(validate_detect(raw, source)?),
        None => None,
    };
    let release = match doc.release {
        Some(raw) => Some(validate_release(raw, source)?),
        None => None,
    };
    let tools = match doc.tools {
        Some(raw) => {
            if raw.is_empty() {
                return Err(invalid_config(source, "[[tool]] 不能为空"));
            }
            Some(validate_tools(raw).map_err(|err| invalid_config(source, err))?)
        }
        None => None,
    };
    if release.is_none() && tools.is_none() {
        return Err(invalid_config(
            source,
            "画像至少需要 [release] 或 [[tool]] 之一",
        ));
    }
    Ok(ProfileDef {
        id: id.to_string(),
        title,
        schema_version: doc.schema_version,
        repos,
        detect,
        release,
        tools,
    })
}

fn validate_repo_paths(
    repos: Vec<String>,
    source: &str,
    schema_version: u32,
) -> Result<Vec<String>, FcmdError> {
    if repos.is_empty() {
        return Ok(Vec::new());
    }
    if schema_version < 2 {
        return Err(FcmdError::precondition(format!(
            "画像配置无效（{source}）：repos 需要 schema_version = 2"
        ))
        .with_code("profile.invalid")
        .with_hint("在画像顶层加 schema_version = 2 后重试；可用 fcmd config profile init fcmd --force 对照当前示例"));
    }
    let mut out = Vec::with_capacity(repos.len());
    for entry in repos {
        let trimmed = entry.trim();
        if trimmed.is_empty() {
            return Err(invalid_config(source, "repos 含有空路径"));
        }
        if !is_repo_path_syntax(trimmed) {
            return Err(invalid_config(
                source,
                format!("repos 路径必须是绝对路径或 ~/ 开头：{trimmed}"),
            ));
        }
        out.push(trimmed.to_string());
    }
    Ok(out)
}

fn is_repo_path_syntax(value: &str) -> bool {
    if value == "~"
        || value.starts_with("~/")
        || value.starts_with("~\\")
        || value.starts_with('/')
        || Path::new(value).is_absolute()
    {
        return true;
    }
    // 允许 Windows 盘符绝对路径跨平台书写（如 F:/Dev/wslman）。
    let bytes = value.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\')
}

fn validate_detect(raw: RawDetect, source: &str) -> Result<DetectRules, FcmdError> {
    let validate_paths = |paths: Vec<String>, field: &str| -> Result<Vec<String>, FcmdError> {
        paths
            .into_iter()
            .map(|path| validate_detect_path(&path, &format!("[detect].{field}"), source))
            .collect()
    };
    let all = validate_paths(raw.all, "all")?;
    let any = validate_paths(raw.any, "any")?;
    let none = validate_paths(raw.none, "none")?;
    let package_prefix = match raw.package_prefix {
        Some(raw) => Some(PackagePrefixRule {
            path: validate_detect_path(&raw.path, "[detect].package_prefix.path", source)?,
            value: require_non_empty_field(source, "[detect].package_prefix.value", &raw.value)
                .map_err(|err| invalid_config(source, err))?,
        }),
        None => None,
    };
    if all.is_empty() && any.is_empty() && none.is_empty() && package_prefix.is_none() {
        return Err(invalid_config(
            source,
            "[detect] 至少需要一条规则：all / any / none / package_prefix",
        ));
    }
    Ok(DetectRules {
        all,
        any,
        none,
        package_prefix,
    })
}

fn validate_detect_path(value: &str, field: &str, source: &str) -> Result<String, FcmdError> {
    let path =
        require_non_empty_field(source, field, value).map_err(|err| invalid_config(source, err))?;
    let parsed = Path::new(&path);
    if parsed.is_absolute()
        || parsed.components().any(|part| {
            matches!(
                part,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(invalid_config(
            source,
            format!("{field} 必须是仓库内相对路径：{path}"),
        ));
    }
    Ok(path)
}

fn validate_release(raw: RawRelease, source: &str) -> Result<ReleaseProfile, FcmdError> {
    if raw.targets.is_empty() {
        return Err(invalid_config(
            source,
            "[release] 至少需要一个 [[release.target]]",
        ));
    }
    let targets = raw
        .targets
        .into_iter()
        .enumerate()
        .map(|(index, target)| validate_target(target, source, index))
        .collect::<Result<Vec<_>, _>>()?;

    let gates = raw
        .gates
        .into_iter()
        .enumerate()
        .map(|(index, command)| {
            validate_command(command, &format!("[release].gates[{index}]"))
                .map_err(|err| invalid_config(source, err))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let push_gates = validate_string_list(raw.push_gates, "push_gates")
        .map_err(|err| invalid_config(source, err))?;
    let tag_gates = validate_string_list(raw.tag_gates, "tag_gates")
        .map_err(|err| invalid_config(source, err))?;
    let readme = match raw.readme {
        Some(value) if value.trim().is_empty() => None,
        Some(value) => Some(value.trim().to_string()),
        None => None,
    };
    let installer = match raw.installer {
        Some(raw) => Some(validate_installer(raw, source)?),
        None => None,
    };
    let next_steps = match raw.next_steps {
        Some(raw) => NextSteps {
            plan: validate_optional_steps(raw.plan, "next_steps.plan", source)?,
            publish: validate_optional_steps(raw.publish, "next_steps.publish", source)?,
            apply: validate_optional_steps(raw.apply, "next_steps.apply", source)?,
        },
        None => NextSteps::default(),
    };

    Ok(ReleaseProfile {
        targets,
        gates,
        readme,
        tag_supported: raw.tag_supported.unwrap_or(true),
        publishes_pypi: raw.publishes_pypi.unwrap_or(false),
        installer,
        push_gates,
        tag_gates,
        next_steps,
    })
}

fn validate_target(raw: RawTarget, source: &str, index: usize) -> Result<TargetDef, FcmdError> {
    let field = format!("[[release.target]][{index}]");
    let path = require_non_empty_field(source, &format!("{field}.path"), &raw.path)
        .map_err(|err| invalid_config(source, err))?;
    let target = match raw.kind.as_str() {
        "workspace" => TargetDef::WorkspaceVersion { path },
        "package" => TargetDef::PackageVersion { path },
        "json" => TargetDef::JsonVersion { path },
        "version-tag" => TargetDef::VersionTag { path },
        "lock-packages" => {
            if raw.names.is_empty() {
                return Err(invalid_config(
                    source,
                    format!("{field}：lock-packages 需要非空的 names"),
                ));
            }
            let mut names = Vec::with_capacity(raw.names.len());
            for name in &raw.names {
                names.push(
                    require_non_empty_field(source, &format!("{field}.names"), name)
                        .map_err(|err| invalid_config(source, err))?,
                );
            }
            TargetDef::LockPackages {
                path,
                names,
                optional: raw.optional,
            }
        }
        other => {
            return Err(invalid_config(
                source,
                format!(
                    "{field}：kind 只能是 workspace / package / json / lock-packages / version-tag，收到 {other}"
                ),
            ));
        }
    };
    if !matches!(target, TargetDef::LockPackages { .. }) {
        if !raw.names.is_empty() {
            return Err(invalid_config(
                source,
                format!("{field}：names 只用于 lock-packages"),
            ));
        }
        if raw.optional {
            return Err(invalid_config(
                source,
                format!("{field}：optional 只用于 lock-packages"),
            ));
        }
    }
    Ok(target)
}

fn validate_installer(raw: RawInstaller, source: &str) -> Result<InstallerDef, FcmdError> {
    let dir = require_non_empty_field(source, "[release.installer].dir", &raw.dir)
        .map_err(|err| invalid_config(source, err))?;
    let manifest = require_non_empty_field(source, "[release.installer].manifest", &raw.manifest)
        .map_err(|err| invalid_config(source, err))?;
    let max_size_contains = require_non_empty_field(
        source,
        "[release.installer].max_size_contains",
        &raw.max_size_contains,
    )
    .map_err(|err| invalid_config(source, err))?;
    if raw.max_size == 0 {
        return Err(invalid_config(
            source,
            "[release.installer].max_size 必须大于 0",
        ));
    }
    if raw.files.is_empty() {
        return Err(invalid_config(source, "[release.installer].files 不能为空"));
    }
    let files = raw
        .files
        .iter()
        .map(|name| {
            require_non_empty_field(source, "[release.installer].files", name)
                .map_err(|err| invalid_config(source, err))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let package = validate_command(raw.package, "[release.installer].package")
        .map_err(|err| invalid_config(source, err))?;
    let artifacts = validate_command(raw.artifacts, "[release.installer].artifacts")
        .map_err(|err| invalid_config(source, err))?;
    Ok(InstallerDef {
        dir,
        manifest,
        max_size: raw.max_size,
        max_size_contains,
        files,
        package,
        artifacts,
        sign_manifest: raw.sign_manifest,
    })
}

fn validate_optional_steps(
    value: Option<Vec<String>>,
    field: &str,
    source: &str,
) -> Result<Option<Vec<String>>, FcmdError> {
    match value {
        Some(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(
                    require_non_empty_field(source, field, &item)
                        .map_err(|err| invalid_config(source, err))?,
                );
            }
            Ok(Some(out))
        }
        None => Ok(None),
    }
}

fn validate_command(command: Vec<String>, field: &str) -> Result<Vec<String>, String> {
    if command.is_empty() {
        return Err(format!("{field} 不能是空命令数组"));
    }
    let mut out = Vec::with_capacity(command.len());
    for token in command {
        if token.trim().is_empty() {
            return Err(format!("{field} 含有空字符串"));
        }
        out.push(token);
    }
    Ok(out)
}

fn validate_string_list(items: Vec<String>, field: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        if item.trim().is_empty() {
            return Err(format!("[release].{field} 含有空字符串"));
        }
        out.push(item);
    }
    Ok(out)
}

fn require_non_empty(source: &str, field: &str, value: &str) -> Result<String, FcmdError> {
    require_non_empty_field(source, field, value).map_err(|err| invalid_config(source, err))
}

fn require_non_empty_field(_source: &str, field: &str, value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(format!("{field} 不能为空"));
    }
    Ok(trimmed.to_string())
}

/// 校验 `[[tool]]` 条目；`toolchain.toml` 与画像文件共用同一套字段规则。
pub(crate) fn validate_tools(raw: Vec<RawTool>) -> Result<Vec<ToolSpecDef>, String> {
    let mut specs = Vec::with_capacity(raw.len());
    for (index, item) in raw.into_iter().enumerate() {
        let spec = validate_tool(item, index)?;
        if specs
            .iter()
            .any(|existing: &ToolSpecDef| existing.id == spec.id)
        {
            return Err(format!("[[tool]] 的 id 重复：{}", spec.id));
        }
        specs.push(spec);
    }
    Ok(specs)
}

fn validate_tool(item: RawTool, index: usize) -> Result<ToolSpecDef, String> {
    let id = item.id.trim().to_string();
    if id.is_empty() {
        return Err(format!("第 {} 个 [[tool]] 缺少 id", index + 1));
    }

    let explicit_kind = item
        .kind
        .as_deref()
        .map(str::trim)
        .filter(|kind| !kind.is_empty());
    let kind_text = match explicit_kind {
        Some(kind) => {
            if item.env && kind != "env" {
                return Err(format!("{id}：env 字段只用于 kind=env"));
            }
            if item.dir.is_some() && kind != "dir" {
                return Err(format!("{id}：dir 字段只用于 kind=dir"));
            }
            kind
        }
        None => {
            if item.env && item.dir.is_some() {
                return Err(format!("{id}：env 与 dir 不能同时设置"));
            }
            if item.env {
                "env"
            } else if item.dir.is_some() {
                "dir"
            } else {
                "cmd"
            }
        }
    };
    let kind = match kind_text {
        "cmd" => ToolKind::Cmd,
        "bash" => ToolKind::Bash,
        "cargo-clippy" => ToolKind::CargoClippy,
        "powershell" => ToolKind::PowerShell,
        "python" => ToolKind::Python,
        "env" => ToolKind::Env,
        "git-remote" => ToolKind::GitRemote,
        "msvc" => ToolKind::Msvc,
        "webview2" => ToolKind::WebView2,
        "sevenzip" => ToolKind::SevenZip,
        "nsis-cache" => ToolKind::NsisCache,
        "dir" => ToolKind::Dir,
        "oras" => ToolKind::Oras,
        other => {
            return Err(format!(
                "{id}：kind 只能是 cmd / bash / cargo-clippy / powershell / python / env / git-remote / msvc / webview2 / sevenzip / nsis-cache / dir / oras，收到 {other}"
            ));
        }
    };

    let dir = match item.dir {
        Some(dir) => Some(require_non_empty_field("", &format!("{id}.dir"), &dir)?),
        None => None,
    };
    if kind == ToolKind::Dir && dir.is_none() {
        return Err(format!("{id}：kind=dir 需要 dir 字段"));
    }
    if kind != ToolKind::Dir && dir.is_some() {
        return Err(format!("{id}：dir 字段只用于 kind=dir"));
    }
    if matches!(kind, ToolKind::Env | ToolKind::Dir) && (item.min.is_some() || item.pin.is_some()) {
        return Err(format!("{id}：min / pin 只用于命令检查"));
    }
    if !matches!(kind, ToolKind::Cmd) && (item.min.is_some() || item.pin.is_some()) {
        return Err(format!("{id}：min / pin 只用于 kind=cmd"));
    }
    let min = item
        .min
        .map(|value| require_non_empty_field("", &format!("{id}.min"), &value))
        .transpose()?;
    let pin = item
        .pin
        .map(|value| require_non_empty_field("", &format!("{id}.pin"), &value))
        .transpose()?;

    let scope = match item.scope.as_deref().unwrap_or("core") {
        "core" => ToolScope::Core,
        "build" => ToolScope::Build,
        "release" => ToolScope::Release,
        other => {
            return Err(format!(
                "{id}：scope 只能是 core / build / release，收到 {other}"
            ));
        }
    };
    let os = match item.os.as_deref().unwrap_or("any") {
        "any" => None,
        "windows" => Some(ToolOs::Windows),
        "unix" => Some(ToolOs::Unix),
        other => {
            return Err(format!(
                "{id}：os 只能是 any / windows / unix，收到 {other}"
            ));
        }
    };
    let why = match item.why {
        Some(value) => require_non_empty_field("", &format!("{id}.why"), &value)?,
        None => format!("{id} 是项目声明的外部依赖"),
    };
    let fix = match item.fix {
        Some(value) => require_non_empty_field("", &format!("{id}.fix"), &value)?,
        None => format!("装好 {id} 后重试（按项目文档）"),
    };

    Ok(ToolSpecDef {
        id,
        kind,
        min,
        pin,
        scope,
        optional: item.optional,
        why,
        fix,
        os,
        dir,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(root: &Path, rel: &str) {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("建父目录");
        }
        std::fs::write(path, "").expect("写占位文件");
    }

    fn temp_home(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("fcmd-repo-profile-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("建临时目录");
        dir
    }

    #[test]
    fn detects_fcmd_layout() {
        let dir = temp_home("fcmd");
        touch(&dir, "crates/fcmd-core/Cargo.toml");
        touch(&dir, "pyproject.toml");
        assert_eq!(RepoProfile::detect(&dir), Some(RepoProfile::Fcmd));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn detects_speeda_layout_and_prefers_it() {
        let dir = temp_home("speeda");
        touch(&dir, "apps/desktop/src-tauri/tauri.conf.json");
        touch(&dir, "crates/core/Cargo.toml");
        std::fs::write(
            dir.join("crates/core/Cargo.toml"),
            "[package]\nname = \"speeda-core\"\n",
        )
        .expect("写 core");
        touch(&dir, "crates/fcmd-core/Cargo.toml");
        touch(&dir, "pyproject.toml");
        assert_eq!(RepoProfile::detect(&dir), Some(RepoProfile::Speeda));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn detects_wslman_layout_without_misreading_it_as_speeda() {
        let dir = temp_home("wslman");
        touch(&dir, "apps/desktop/src-tauri/tauri.conf.json");
        touch(&dir, "crates/core/Cargo.toml");
        std::fs::write(
            dir.join("crates/core/Cargo.toml"),
            "[package]\nname = \"wslman-core\"\n",
        )
        .expect("写 core");
        touch(&dir, "crates/cli/Cargo.toml");
        assert_eq!(RepoProfile::detect(&dir), Some(RepoProfile::Wslman));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn builtins_expose_expected_release_and_tool_data() {
        let catalog = ProfileCatalog::builtins().expect("内置画像可解析");

        let fcmd = catalog.get("fcmd").expect("fcmd");
        assert_eq!(fcmd.title, "Cargo workspace + maturin wheel");
        let release = fcmd.release().expect("fcmd release");
        assert_eq!(release.targets.len(), 2);
        assert!(release.tag_supported);
        assert!(release.publishes_pypi);
        assert_eq!(release.push_gates.len(), 4);
        assert_eq!(release.tag_gates.len(), 4);
        assert!(release.installer.is_none());
        assert_eq!(fcmd.tools().expect("fcmd tools").len(), 11);

        let speeda = catalog.get("speeda").expect("speeda");
        let release = speeda.release().expect("speeda release");
        assert_eq!(release.targets.len(), 7);
        assert_eq!(release.readme.as_deref(), Some("README.md"));
        assert!(!release.tag_supported);
        assert!(!release.publishes_pypi);
        assert!(release.push_gates.is_empty());
        assert!(release.tag_gates.is_empty());
        assert_eq!(speeda.tools().expect("speeda tools").len(), 20);

        let wslman = catalog.get("wslman").expect("wslman");
        assert_eq!(
            wslman.title,
            "Tauri 桌面 + Windows 安装包（NSIS / 便携 zip）"
        );
        let release = wslman.release().expect("wslman release");
        assert_eq!(release.targets.len(), 6);
        assert!(release.tag_supported);
        assert!(!release.publishes_pypi);
        assert_eq!(release.push_gates.len(), 4);
        assert_eq!(release.tag_gates, vec!["release-check · 只读"]);
        let installer = release.installer.as_ref().expect("wslman installer");
        assert_eq!(installer.dir, "release");
        assert_eq!(installer.manifest, "SHA256SUMS{arch_suffix}.txt");
        assert_eq!(installer.max_size, 10 * 1024 * 1024);
        assert_eq!(installer.max_size_contains, "-setup");
        assert_eq!(
            installer.files,
            vec![
                "WSLMan_{version}_{arch}-setup.exe".to_string(),
                "WSLMan_{version}_{arch}-portable.zip".to_string()
            ]
        );
        assert_eq!(
            installer.package,
            vec!["pwsh", "-NoProfile", "-File", "scripts/package.ps1"]
        );
        assert_eq!(
            installer.artifacts,
            vec![
                "pwsh",
                "-NoProfile",
                "-File",
                "scripts/verify-artifacts.ps1"
            ]
        );
        assert!(!installer.sign_manifest);
        assert_eq!(wslman.tools().expect("wslman tools").len(), 14);
    }

    #[test]
    fn user_profile_replaces_builtin_wholesale() {
        let home = temp_home("override");
        std::fs::create_dir_all(home.join("profiles")).expect("建 profiles");
        std::fs::write(
            home.join("profiles/fcmd.toml"),
            r#"title = "自定义 fcmd"
[release]
readme = "README.md"
tag_supported = false
publishes_pypi = false
gates = [["git", "status"]]
push_gates = ["p1"]
tag_gates = ["t1"]
[[release.target]]
kind = "workspace"
path = "Cargo.toml"
[release.next_steps]
plan = ["看 {notes_rel}"]
"#,
        )
        .expect("写用户画像");

        let catalog = ProfileCatalog::load(&home).expect("加载画像");
        let fcmd = catalog.get("fcmd").expect("覆盖后的 fcmd");
        assert_eq!(fcmd.title, "自定义 fcmd");
        let release = fcmd.release().expect("release");
        assert_eq!(release.targets.len(), 1);
        assert_eq!(release.readme.as_deref(), Some("README.md"));
        assert_eq!(
            release.gates,
            vec![vec!["git".to_string(), "status".to_string()]]
        );
        assert_eq!(release.tag_gates, vec!["t1"]);
        assert!(release.next_steps.publish.is_none());
        // 同名文件整份替换，未写的 [[tool]] 不会从内置画像补回来。
        let err = fcmd.tools().expect_err("覆盖文件缺少 [[tool]]");
        assert_eq!(err.code(), Some("profile.unsupported"));
        assert_eq!(err.exit_code().as_i32(), 3);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn invalid_profiles_report_profile_invalid() {
        for (name, body) in [
            (
                "unknown-field",
                "title = \"x\"\nbogus = true\n[release]\n[[release.target]]\nkind = \"workspace\"\npath = \"Cargo.toml\"\n",
            ),
            (
                "bad-target-kind",
                "title = \"x\"\n[release]\n[[release.target]]\nkind = \"nope\"\npath = \"Cargo.toml\"\n",
            ),
            (
                "bad-tool-kind",
                "title = \"x\"\n[[tool]]\nid = \"git\"\nkind = \"nope\"\n",
            ),
        ] {
            let home = temp_home(name);
            std::fs::create_dir_all(home.join("profiles")).expect("建 profiles");
            std::fs::write(home.join("profiles/broken.toml"), body).expect("写坏画像");
            let err = ProfileCatalog::load(&home).expect_err("坏画像必须报错");
            assert_eq!(err.code(), Some("profile.invalid"), "{name}");
            assert_eq!(err.exit_code().as_i32(), 3, "{name}");
            assert!(
                err.to_string().contains("broken.toml"),
                "{name} 应带文件路径：{err}"
            );
            let _ = std::fs::remove_dir_all(&home);
        }
    }

    #[test]
    fn unknown_profile_and_unsupported_section_use_contract_codes() {
        let catalog = ProfileCatalog::builtins().expect("内置画像可解析");
        let err = catalog.get("no-such-profile").expect_err("未知画像");
        assert_eq!(err.code(), Some("profile.unknown"));
        assert_eq!(err.exit_code().as_i32(), 3);

        let home = temp_home("release-only");
        std::fs::create_dir_all(home.join("profiles")).expect("建 profiles");
        std::fs::write(
            home.join("profiles/custom.toml"),
            "title = \"只有 release\"\n[release]\n[[release.target]]\nkind = \"workspace\"\npath = \"Cargo.toml\"\n",
        )
        .expect("写画像");
        let catalog = ProfileCatalog::load(&home).expect("加载画像");
        let profile = catalog.get("custom").expect("custom");
        let err = profile.tools().expect_err("缺 [[tool]]");
        assert_eq!(err.code(), Some("profile.unsupported"));
        assert_eq!(err.exit_code().as_i32(), 3);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn unknown_layout_returns_none() {
        let dir = temp_home("unknown");
        assert_eq!(RepoProfile::detect(&dir), None);
        assert_eq!(RepoProfile::Fcmd.id(), "fcmd");
        assert_eq!(RepoProfile::Speeda.id(), "speeda");
        assert_eq!(RepoProfile::Wslman.id(), "wslman");
        assert_eq!(
            package_name("[package]\nname = \"wslman-core\"\n"),
            Some("wslman-core".to_string())
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn write_profile(home: &Path, id: &str, body: &str) {
        let dir = home.join("profiles");
        std::fs::create_dir_all(&dir).expect("建 profiles");
        std::fs::write(dir.join(format!("{id}.toml")), body).expect("写画像");
    }

    #[test]
    fn detect_rules_parse_and_select_custom_profile_before_builtin() {
        let home = temp_home("detect-custom");
        write_profile(
            &home,
            "acme",
            r#"title = "Acme 仓库"
[detect]
all = ["acme.flag"]
none = ["legacy.flag"]
[[tool]]
id = "git"
"#,
        );
        let root = temp_home("detect-root");
        touch(&root, "acme.flag");
        let catalog = ProfileCatalog::load(&home).expect("加载画像");
        let selected = catalog.select(&root, None).expect("用户 detect 命中");
        assert_eq!(selected.id, "acme");
        assert_eq!(
            catalog
                .detect_auto(&root)
                .expect("detect")
                .map(|p| p.id.as_str()),
            Some("acme")
        );
        // 用户画像优先于内置：即使根目录也像 fcmd，acme 先命中。
        touch(&root, "crates/fcmd-core/Cargo.toml");
        touch(&root, "pyproject.toml");
        assert_eq!(catalog.select(&root, None).expect("用户优先").id, "acme");
        // none 命中失败时回退内置。
        touch(&root, "legacy.flag");
        let selected = catalog.select(&root, None).expect("回退内置 fcmd");
        assert_eq!(selected.id, "fcmd");
        let _ = std::fs::remove_dir_all(&home);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn detect_package_prefix_and_conflict_reports_ambiguous() {
        let home = temp_home("detect-conflict");
        let body = r#"title = "Acme"
[detect]
package_prefix = { path = "crates/core/Cargo.toml", value = "acme-" }
[[tool]]
id = "git"
"#;
        write_profile(&home, "acme-a", body);
        write_profile(&home, "acme-b", body);
        let root = temp_home("detect-acme-root");
        touch(&root, "crates/core/Cargo.toml");
        std::fs::write(
            root.join("crates/core/Cargo.toml"),
            "[package]\nname = \"acme-core\"\n",
        )
        .expect("写 core");
        let catalog = ProfileCatalog::load(&home).expect("加载画像");
        let err = catalog.select(&root, None).expect_err("两个用户画像冲突");
        assert_eq!(err.code(), Some("profile.ambiguous"));
        assert_eq!(err.exit_code().as_i32(), 3);
        let text = err.to_string();
        assert!(text.contains("acme-a") && text.contains("acme-b"), "{text}");
        // 显式 --profile 不受冲突影响。
        assert_eq!(
            catalog.select(&root, Some("acme-b")).expect("显式选择").id,
            "acme-b"
        );
        let _ = std::fs::remove_dir_all(&home);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn invalid_detect_rules_report_profile_invalid() {
        for (name, detect) in [
            ("empty", "[detect]\n"),
            ("absolute", "[detect]\nall = [\"/tmp/x\"]\n"),
            ("parent", "[detect]\nnone = [\"../x\"]\n"),
            (
                "empty-prefix",
                "[detect]\npackage_prefix = { path = \"Cargo.toml\", value = \"\" }\n",
            ),
        ] {
            let home = temp_home(&format!("detect-bad-{name}"));
            write_profile(
                &home,
                "bad",
                &format!("title = \"坏 detect\"\n{detect}[[tool]]\nid = \"git\"\n"),
            );
            let err = ProfileCatalog::load(&home).expect_err("坏 detect 必须报错");
            assert_eq!(err.code(), Some("profile.invalid"), "{name}");
            assert_eq!(err.exit_code().as_i32(), 3, "{name}");
            let _ = std::fs::remove_dir_all(&home);
        }
    }

    #[test]
    fn installer_sign_manifest_is_opt_in() {
        let parsed = parse_profile(
            "wslman",
            r#"title = "签名安装包"
[release]
tag_supported = true
publishes_pypi = false
gates = []
[[release.target]]
kind = "workspace"
path = "Cargo.toml"
[release.installer]
dir = "release"
manifest = "SHA256SUMS.txt"
max_size = 10
max_size_contains = "-setup"
files = ["app-{version}-{arch}-setup.exe"]
package = ["echo", "build"]
artifacts = ["echo", "check"]
sign_manifest = true
"#,
            "test.toml",
        )
        .expect("解析画像");
        let installer = parsed
            .release
            .and_then(|release| release.installer)
            .expect("installer");
        assert!(installer.sign_manifest);
    }

    #[test]
    fn schema_version_and_repos_validate_with_migration_hints() {
        let legacy = parse_profile(
            "legacy",
            "title = \"旧画像\"\n[[tool]]\nid = \"git\"\n",
            "legacy.toml",
        )
        .expect("缺省 schema_version 按 1");
        assert_eq!(legacy.schema_version, 1);
        assert!(legacy.repos.is_empty());

        let current = parse_profile(
            "current",
            "schema_version = 2\ntitle = \"新画像\"\nrepos = [\"/abs/repo\", \"~/work/repo\"]\n[[tool]]\nid = \"git\"\n",
            "current.toml",
        )
        .expect("schema_version 2 + repos");
        assert_eq!(current.schema_version, 2);
        assert_eq!(current.repos, vec!["/abs/repo", "~/work/repo"]);

        let err = parse_profile(
            "old-repos",
            "title = \"旧 schema 用 repos\"\nrepos = [\"/abs/repo\"]\n[[tool]]\nid = \"git\"\n",
            "old.toml",
        )
        .expect_err("schema 1 不允许 repos");
        assert_eq!(err.code(), Some("profile.invalid"));
        assert!(err.to_string().contains("schema_version = 2"), "{err}");
        assert!(err.hint().unwrap_or("").contains("profile init"), "{err}");

        let err = parse_profile(
            "future",
            "schema_version = 99\ntitle = \"未来 schema\"\n[[tool]]\nid = \"git\"\n",
            "future.toml",
        )
        .expect_err("未来 schema 必须拒绝");
        assert_eq!(err.code(), Some("profile.invalid"));
        assert!(err.hint().unwrap_or("").contains("升级 fcmd"), "{err}");

        let err = parse_profile(
            "zero",
            "schema_version = 0\ntitle = \"零 schema\"\n[[tool]]\nid = \"git\"\n",
            "zero.toml",
        )
        .expect_err("schema 0 非法");
        assert_eq!(err.code(), Some("profile.invalid"));

        for bad in ["relative/path", "./repo"] {
            let err = parse_profile(
                "bad-repo",
                &format!(
                    "schema_version = 2\ntitle = \"坏路径\"\nrepos = [\"{bad}\"]\n[[tool]]\nid = \"git\"\n"
                ),
                "bad.toml",
            )
            .expect_err("相对路径必须拒绝");
            assert_eq!(err.code(), Some("profile.invalid"), "{bad}");
            assert!(err.to_string().contains(bad), "{err}");
        }
    }

    #[test]
    fn repos_mapping_wins_over_detect_and_conflicts_are_ambiguous() {
        let home = temp_home("repos-home");
        let root = home.join("work/acme");
        std::fs::create_dir_all(&root).expect("建仓库目录");
        touch(&root, "marker.flag");
        let root_slash = root.to_string_lossy().replace('\\', "/");
        write_profile(
            &home,
            "acme-path",
            &format!(
                "schema_version = 2\ntitle = \"Acme 路径映射\"\nrepos = [\"{root_slash}\"]\n[[tool]]\nid = \"git\"\n"
            ),
        );
        write_profile(
            &home,
            "acme-detect",
            "title = \"Acme 规则\"\n[detect]\nall = [\"marker.flag\"]\n[[tool]]\nid = \"git\"\n",
        );
        let catalog = ProfileCatalog::load(&home).expect("加载画像");
        let selected = catalog.select(&root, None).expect("路径映射命中");
        assert_eq!(selected.id, "acme-path", "repos 应优先于 [detect]");

        // 第二个画像声明同一路径 -> repos 冲突按 profile.ambiguous 处理。
        write_profile(
            &home,
            "acme-path-b",
            &format!(
                "schema_version = 2\ntitle = \"Acme 路径映射 B\"\nrepos = [\"{root_slash}\"]\n[[tool]]\nid = \"git\"\n"
            ),
        );
        let catalog = ProfileCatalog::load(&home).expect("加载画像");
        let err = catalog.select(&root, None).expect_err("repos 冲突");
        assert_eq!(err.code(), Some("profile.ambiguous"));
        let text = err.to_string();
        assert!(
            text.contains("acme-path") && text.contains("acme-path-b"),
            "{text}"
        );
        // 显式 --profile 不受冲突影响。
        assert_eq!(
            catalog
                .select(&root, Some("acme-detect"))
                .expect("显式选择")
                .id,
            "acme-detect"
        );

        // 不存在的路径不参与匹配，回退 [detect]。
        let other = temp_home("repos-other");
        touch(&other, "marker.flag");
        let _ = std::fs::remove_file(home.join("profiles/acme-path-b.toml"));
        let _ = std::fs::remove_file(home.join("profiles/acme-path.toml"));
        let catalog2 = ProfileCatalog::load(&home).expect("加载画像");
        assert_eq!(
            catalog2.select(&other, None).expect("detect 回退").id,
            "acme-detect"
        );
        let _ = std::fs::remove_dir_all(&home);
        let _ = std::fs::remove_dir_all(&other);
    }

    #[test]
    fn repo_path_expands_tilde_against_user_home() {
        let home = Path::new("/home/tester");
        assert_eq!(
            expand_repo_entry("~/Dev/wslman", Some(home)),
            PathBuf::from("/home/tester/Dev/wslman")
        );
        assert_eq!(
            expand_repo_entry("~/Dev/wslman", None),
            PathBuf::from("~/Dev/wslman")
        );
        assert_eq!(
            expand_repo_entry("/abs/repo", Some(home)),
            PathBuf::from("/abs/repo")
        );
    }
}
