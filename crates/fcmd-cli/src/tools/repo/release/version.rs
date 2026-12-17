//! 仓库画像解析与版本落点同步（`release` / `bump` 共用）。

use std::ops::Deref;

use crate::tools::repo_profile::ProfileCatalog;
pub(super) use crate::tools::repo_profile::{InstallerDef, ReleaseProfile, TargetDef};

use super::*;

/// 一次 release / bump 实际使用的画像：id / title + 已校验的 `[release]` 段。
pub(super) struct ActiveProfile<'a> {
    pub(super) id: &'a str,
    pub(super) title: &'a str,
    pub(super) release: &'a ReleaseProfile,
}

impl Deref for ActiveProfile<'_> {
    type Target = ReleaseProfile;

    fn deref(&self) -> &ReleaseProfile {
        self.release
    }
}

pub(super) fn resolve_profile<'a>(
    catalog: &'a ProfileCatalog,
    root: &Path,
    explicit: Option<&str>,
) -> Result<ActiveProfile<'a>, FcmdError> {
    let profile = catalog.select(root, explicit)?;
    let release = profile.release()?;
    Ok(ActiveProfile {
        id: &profile.id,
        title: &profile.title,
        release,
    })
}

impl ReleaseProfile {
    pub(super) fn gate_names(&self, kind: PipelineKind) -> Vec<&str> {
        let gates = match kind {
            PipelineKind::Push => &self.push_gates,
            PipelineKind::Tag => &self.tag_gates,
        };
        gates.iter().map(String::as_str).collect()
    }
}
pub(super) fn read_current_version(root: &Path) -> Result<Version, FcmdError> {
    let text = std::fs::read_to_string(root.join("Cargo.toml"))
        .map_err(|err| FcmdError::precondition(format!("读不了 Cargo.toml：{err}")))?;
    let raw = find_section_version(&text, "[workspace.package]")
        .ok_or_else(|| FcmdError::precondition("Cargo.toml 缺少 [workspace.package] 的 version"))?;
    Version::parse(&raw).ok_or_else(|| FcmdError::data(format!("当前版本不是 x.y.z：{raw}")))
}

pub(super) fn check_versions(root: &Path, profile: &ReleaseProfile, expected: &Version) -> Vec<String> {
    let mut problems = Vec::new();
    for item in &profile.targets {
        match target_versions(root, item) {
            Ok(entries) => {
                for (label, raw) in entries {
                    match Version::parse(&raw) {
                        Some(version) if &version == expected => {}
                        Some(_) => problems.push(format!("{label} 是 {raw}")),
                        None => problems.push(format!("{label} 不是 x.y.z：{raw}")),
                    }
                }
            }
            Err(err) => problems.push(err.to_string()),
        }
    }
    problems
}

pub(super) fn target_versions(
    root: &Path,
    item: &TargetDef,
) -> Result<Vec<(String, String)>, FcmdError> {
    match item {
        TargetDef::WorkspaceVersion { path } => Ok(vec![(
            path.to_string(),
            section_version(root, path, "[workspace.package]")?,
        )]),
        TargetDef::PackageVersion { path } => Ok(vec![(
            path.to_string(),
            section_version(root, path, "[package]")?,
        )]),
        TargetDef::JsonVersion { path } => {
            let text = read_rel(root, path)?;
            let value: serde_json::Value = serde_json::from_str(&text)
                .map_err(|err| FcmdError::data(format!("{path} 不是合法 JSON：{err}")))?;
            let version = value
                .get("version")
                .and_then(|value| value.as_str())
                .ok_or_else(|| FcmdError::data(format!("{path} 缺少 version 字段")))?;
            Ok(vec![(path.to_string(), version.to_string())])
        }
        TargetDef::LockPackages {
            path,
            names,
            optional,
        } => {
            let full = root.join(path);
            if !full.exists() {
                return if *optional {
                    Ok(Vec::new())
                } else {
                    Err(FcmdError::precondition(format!("缺少 {path}")))
                };
            }
            let text = read_rel(root, path)?;
            let found = lock_packages(&text);
            Ok(names
                .iter()
                .filter_map(|name| {
                    found
                        .get(name)
                        .map(|version| (format!("{path} 的 {name}"), version.clone()))
                })
                .collect())
        }
        TargetDef::VersionTag { .. } => Ok(Vec::new()),
    }
}

pub(super) fn section_version(root: &Path, rel: &str, section: &str) -> Result<String, FcmdError> {
    let text = read_rel(root, rel)?;
    find_section_version(&text, section)
        .ok_or_else(|| FcmdError::data(format!("{rel} 的 {section} 缺少 version")))
}

pub(super) fn read_rel(root: &Path, rel: &str) -> Result<String, FcmdError> {
    std::fs::read_to_string(root.join(rel))
        .map_err(|err| FcmdError::precondition(format!("读不了 {rel}：{err}")))
}

pub(super) fn verify_versions(
    root: &Path,
    profile: &ReleaseProfile,
    expected: &Version,
) -> Result<(), FcmdError> {
    let problems = check_versions(root, profile, expected);
    if problems.is_empty() {
        Ok(())
    } else {
        Err(FcmdError::internal(format!(
            "版本同步后仍不一致：{}",
            problems.join("；")
        )))
    }
}

/// `fcmd bump` 的结果。`release --apply` 也用同一套落点逻辑，但额外负责
/// 说明、门禁、提交与 tag，所以这里单独暴露一个只改版本的入口。
#[derive(Debug, Clone, Serialize)]
pub(crate) struct BumpOutcome {
    pub(crate) project: String,
    pub(crate) root: String,
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) dry_run: bool,
    pub(crate) files: Vec<String>,
}

/// 只同步版本落点，不碰说明、门禁、提交与 tag。
///
/// 默认在当前 workspace 版本上 +1 patch；`--force` 允许同版本重写或降级。
/// 写入后按仓库画像复核所有落点，避免「改了一半」留下不一致状态。
pub(crate) fn bump(
    home: &Path,
    root: &Path,
    requested: Option<&str>,
    dry_run: bool,
    force: bool,
) -> Result<BumpOutcome, FcmdError> {
    if !root.is_dir() {
        return Err(FcmdError::precondition(format!(
            "目录不存在：{}",
            root.display()
        )));
    }

    let catalog = ProfileCatalog::load(home)?;
    let profile = resolve_profile(&catalog, root, None)?;
    let current = read_current_version(root)?;
    let target = match requested {
        Some(raw) => Version::parse(raw)
            .ok_or_else(|| FcmdError::data(format!("版本号不合法：{raw}（要 x.y.z）")))?,
        None => current.next_patch(),
    };

    if target == current && !force {
        return Err(FcmdError::data(format!(
            "版本已经是 {current}；确需重写加 --force"
        )));
    }
    if target < current && !force {
        return Err(FcmdError::data(format!(
            "禁止降级：{current} -> {target}（确需降级加 --force）"
        )));
    }

    let files = if dry_run {
        planned_version_changes(root, profile.release, &target)?
    } else {
        let mut changed = Vec::new();
        for item in &profile.targets {
            if sync_target(root, item, &current, &target)? {
                push_unique(&mut changed, item.path().to_string());
            }
        }
        verify_versions(root, profile.release, &target)?;
        changed
    };

    Ok(BumpOutcome {
        project: profile.id.to_string(),
        root: machine_path(root),
        from: current.to_string(),
        to: target.to_string(),
        dry_run,
        files,
    })
}

pub(super) fn planned_version_changes(
    root: &Path,
    profile: &ReleaseProfile,
    target: &Version,
) -> Result<Vec<String>, FcmdError> {
    let mut files = Vec::new();
    for item in &profile.targets {
        let entries = target_versions(root, item)?;
        if entries
            .iter()
            .any(|(_, raw)| Version::parse(raw) != Some(*target))
        {
            push_unique(&mut files, item.path().to_string());
        }
    }
    Ok(files)
}

pub(super) fn sync_target(
    root: &Path,
    item: &TargetDef,
    current: &Version,
    target: &Version,
) -> Result<bool, FcmdError> {
    let next = target.to_string();
    match item {
        TargetDef::WorkspaceVersion { path } => rewrite(root, path, |text| {
            Ok(Some(replace_section_version(
                text,
                "[workspace.package]",
                &next,
            )))
        }),
        TargetDef::PackageVersion { path } => rewrite(root, path, |text| {
            Ok(Some(replace_section_version(text, "[package]", &next)))
        }),
        TargetDef::JsonVersion { path } => rewrite(root, path, |text| {
            let Some(updated) = replace_json_version(text, &next) else {
                return Ok(None);
            };
            let parsed: serde_json::Value = serde_json::from_str(&updated)
                .map_err(|err| FcmdError::internal(format!("改写 {path} 后不是合法 JSON：{err}")))?;
            if parsed.get("version").and_then(|value| value.as_str()) != Some(next.as_str()) {
                return Err(FcmdError::internal(format!(
                    "改写 {path} 后 version 字段不是 {next}"
                )));
            }
            Ok(Some(updated))
        }),
        TargetDef::LockPackages { path, names, .. } => {
            let full = root.join(path);
            if !full.exists() {
                return Ok(false);
            }
            rewrite(root, path, |text| {
                let (updated, changed) = replace_lock_versions(text, names, &next);
                if changed.is_empty() {
                    Ok(None)
                } else {
                    Ok(Some(updated))
                }
            })
        }
        TargetDef::VersionTag { path } => {
            let from = format!("v{current}");
            let to = format!("v{target}");
            rewrite(root, path, |text| {
                if !text.contains(&from) {
                    return Ok(None);
                }
                Ok(Some(text.replace(&from, &to)))
            })
        }
    }
}

pub(super) fn rewrite<F>(root: &Path, rel: &str, edit: F) -> Result<bool, FcmdError>
where
    F: FnOnce(&str) -> Result<Option<String>, FcmdError>,
{
    let path = root.join(rel);
    let text = std::fs::read_to_string(&path)
        .map_err(|err| FcmdError::precondition(format!("读不了 {rel}：{err}")))?;
    let Some(updated) = edit(&text)? else {
        return Ok(false);
    };
    if updated == text {
        return Ok(false);
    }
    fcmd_core::fsutil::write_atomic(&path, updated.as_bytes()).map_err(|err| {
        let message = format!("写不了 {rel}：{err}");
        if err.is_symlink_precondition() {
            FcmdError::precondition(message).with_hint("检查目标路径的符号链接后重试")
        } else {
            FcmdError::failure(message)
        }
    })?;
    Ok(true)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Version {
    pub(super) major: u64,
    pub(super) minor: u64,
    pub(super) patch: u64,
}

impl Version {
    pub(super) fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.strip_prefix('v').unwrap_or(text);
        let mut parts = text.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
        })
    }

    pub(super) fn next_patch(self) -> Self {
        Self {
            patch: self.patch + 1,
            ..self
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// 读 `[section]` 里第一行 `version = "x"`；`version.workspace = true` 不算。
pub(super) fn find_section_version(text: &str, section: &str) -> Option<String> {
    let mut inside = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            inside = trimmed.trim_end() == section;
            continue;
        }
        if inside && let Some(version) = version_value(trimmed) {
            return Some(version);
        }
    }
    None
}

pub(super) fn version_value(line: &str) -> Option<String> {
    let rest = line.strip_prefix("version")?;
    let rest = rest.trim_start().strip_prefix('=')?;
    let rest = rest.trim_start().strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

pub(super) fn replace_section_version(text: &str, section: &str, next: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut inside = false;
    let mut replaced = false;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with('[') {
            inside = trimmed.trim_end() == section;
            out.push_str(line);
            continue;
        }
        if inside && !replaced && version_value(trimmed).is_some() {
            out.push_str(&replace_quoted(line, next));
            replaced = true;
            continue;
        }
        out.push_str(line);
    }
    out
}

pub(super) fn replace_json_version(text: &str, next: &str) -> Option<String> {
    let key = text.find("\"version\"")?;
    let after_key = &text[key + "\"version\"".len()..];
    let colon = after_key.find(':')?;
    let after_colon = &after_key[colon + 1..];
    let quote = after_colon.find('"')?;
    let start = key + "\"version\"".len() + colon + 1 + quote + 1;
    let end = start + text[start..].find('"')?;
    Some(format!("{}{}{}", &text[..start], next, &text[end..]))
}

pub(super) fn replace_quoted(line: &str, next: &str) -> String {
    let Some(start) = line.find('"') else {
        return line.to_string();
    };
    let Some(end_rel) = line[start + 1..].find('"') else {
        return line.to_string();
    };
    let end = start + 1 + end_rel;
    format!("{}{}{}", &line[..=start], next, &line[end..])
}

pub(super) fn lock_packages(text: &str) -> HashMap<String, String> {
    let mut found = HashMap::new();
    let mut in_package = false;
    let mut current: Option<String> = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_package = trimmed == "[[package]]";
            current = None;
            continue;
        }
        if !in_package {
            continue;
        }
        if let Some(name) = key_value(trimmed, "name") {
            current = Some(name);
        } else if let Some(version) = key_value(trimmed, "version")
            && let Some(name) = &current
        {
            found.insert(name.clone(), version);
        }
    }
    found
}

pub(super) fn replace_lock_versions<S: AsRef<str>>(
    text: &str,
    names: &[S],
    next: &str,
) -> (String, Vec<String>) {
    let mut out = String::with_capacity(text.len());
    let mut in_package = false;
    let mut current: Option<String> = None;
    let mut changed = Vec::new();
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_package = trimmed == "[[package]]";
            current = None;
            out.push_str(line);
            continue;
        }
        if in_package {
            if let Some(name) = key_value(trimmed, "name") {
                current = Some(name);
                out.push_str(line);
                continue;
            }
            if key_value(trimmed, "version").is_some()
                && let Some(name) = &current
                && names.iter().any(|item| item.as_ref() == name.as_str())
            {
                out.push_str(&replace_quoted(line, next));
                changed.push(name.clone());
                continue;
            }
        }
        out.push_str(line);
    }
    (out, changed)
}

pub(super) fn key_value(line: &str, key: &str) -> Option<String> {
    let rest = line.strip_prefix(key)?;
    let rest = rest.trim_start().strip_prefix('=')?;
    let rest = rest.trim_start().strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}
