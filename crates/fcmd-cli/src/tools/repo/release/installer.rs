//! 安装包类产物（NSIS setup / 便携 zip + SHA256SUMS.txt）的校验与上传判定。

use super::*;

/// 本机分发架构标签：与 wslman `scripts/package.ps1` 的 `Get-ArchLabel` 对齐。
pub(super) fn host_arch_label() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "x86" => "x86",
        other => other,
    }
}

/// 展开安装器产物名模板：`{version}` / `{arch}` / `{arch_suffix}`。
/// `{arch_suffix}` 在 x64 下为空，其余架构为 `-<arch>`（wslman arm64 用独立清单）。
pub(super) fn expand_installer_template(pattern: &str, version: &Version, arch: &str) -> String {
    let version = version.to_string();
    let arch_suffix = if arch == "x64" {
        String::new()
    } else {
        format!("-{arch}")
    };
    pattern
        .replace("{version}", &version)
        .replace("{arch_suffix}", &arch_suffix)
        .replace("{arch}", arch)
}

/// 展开安装器产物名模板（`{version}` / `{arch}` / `{arch_suffix}`）。
pub(super) fn expected_installer_files(version: &Version, installer: &InstallerDef) -> Vec<String> {
    let arch = host_arch_label();
    installer
        .files
        .iter()
        .map(|pattern| expand_installer_template(pattern, version, arch))
        .collect()
}

/// 当前架构下的校验清单文件名（支持 `{version}` / `{arch}` / `{arch_suffix}`）。
pub(super) fn installer_manifest_name(version: &Version, installer: &InstallerDef) -> String {
    expand_installer_template(&installer.manifest, version, host_arch_label())
}

/// Release 上应有的全部安装包附件：各安装器产物 + 清单文件。
pub(super) fn expected_installer_assets(
    version: &Version,
    installer: &InstallerDef,
) -> Vec<String> {
    let mut names = expected_installer_files(version, installer);
    let manifest = installer_manifest_name(version, installer);
    names.push(manifest.clone());
    if installer.sign_manifest {
        names.push(format!("{manifest}.minisig"));
    }
    names
}

/// 校验 `release/`：期望文件齐全、体积不超过上限、`SHA256SUMS.txt` 恰好覆盖期望文件
/// 且哈希与实际字节一致。返回 `(文件名, sha256)`，按安装器定义顺序排列。
pub(super) fn validate_installer_artifacts(
    root: &Path,
    version: &Version,
    installer: &InstallerDef,
) -> Result<Vec<(String, String)>, FcmdError> {
    let dir = root.join(&installer.dir);
    let expected = expected_installer_files(version, installer);
    for name in &expected {
        let path = dir.join(name);
        if !path.is_file() {
            return Err(FcmdError::precondition(format!(
                "缺少安装包产物：{}/{name}（先跑 {}）",
                installer.dir,
                installer.package.join(" ")
            ))
            .with_code("release.artifact-missing")
            .with_hint("在 Windows 上先执行 package 步骤（profile 的 package 钩子）后重试"));
        }
    }
    let manifest_name = installer_manifest_name(version, installer);
    let manifest_path = dir.join(&manifest_name);
    if !manifest_path.is_file() {
        return Err(FcmdError::precondition(format!(
            "缺少校验清单：{}/{manifest_name}(先跑 {})",
            installer.dir,
            installer.package.join(" ")
        ))
        .with_code("release.artifact-missing"));
    }
    let manifest_text = fs::read_to_string(&manifest_path)
        .map_err(|err| FcmdError::failure(format!("读不了 {}：{err}", manifest_path.display())))?;
    let declared = parse_checksums(&manifest_text);

    let declared_names: Vec<&str> = declared.iter().map(|(_, name)| name.as_str()).collect();
    let expected_names: Vec<&str> = expected.iter().map(String::as_str).collect();
    let mut missing = expected_names
        .iter()
        .filter(|name| !declared_names.contains(name))
        .collect::<Vec<_>>();
    let mut extra = declared_names
        .iter()
        .filter(|name| !expected_names.contains(name))
        .collect::<Vec<_>>();
    missing.sort();
    extra.sort();
    if !missing.is_empty() || !extra.is_empty() || declared.len() != expected.len() {
        let mut parts = Vec::new();
        if !missing.is_empty() {
            let missing_text = missing
                .iter()
                .map(|name| **name)
                .collect::<Vec<_>>()
                .join("、");
            parts.push(format!("清单缺少 {missing_text}"));
        }
        if !extra.is_empty() {
            let extra_text = extra
                .iter()
                .map(|name| **name)
                .collect::<Vec<_>>()
                .join("、");
            parts.push(format!("清单多出 {extra_text}"));
        }
        if declared.len() != expected.len() && parts.is_empty() {
            parts.push(format!(
                "清单有 {} 条记录、期望 {} 条（可能有重复行）",
                declared.len(),
                expected.len()
            ));
        }
        return Err(FcmdError::check_failed(format!(
            "{}/{manifest_name} 与本次产物不一致：{}",
            installer.dir,
            parts.join("；")
        ))
        .with_code("release.artifact-mismatch"));
    }

    let mut verified: Vec<(String, String)> = Vec::new();
    for name in &expected {
        let path = dir.join(name);
        let declared_hash = declared
            .iter()
            .find(|(_, item)| item == name)
            .map(|(hash, _)| hash.as_str())
            .unwrap_or_default();
        let actual = sha256_file(&path)?;
        if !actual.eq_ignore_ascii_case(declared_hash) {
            return Err(FcmdError::check_failed(format!(
                "{name} 校验和不符：{manifest_name} 记的是 {declared_hash}，实际 {actual}"
            ))
            .with_code("release.artifact-mismatch"));
        }
        if name.contains(&installer.max_size_contains) {
            let size = fs::metadata(&path)
                .map_err(|err| FcmdError::failure(format!("读不了 {}：{err}", path.display())))?
                .len();
            if size > installer.max_size {
                return Err(FcmdError::check_failed(format!(
                    "{name} 体积超限：{size} 字节 > {} 字节",
                    installer.max_size
                ))
                .with_code("release.artifact-mismatch"));
            }
        }
        verified.push((name.clone(), actual));
    }
    Ok(verified)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AssetAction {
    Upload,
    Skip,
    Conflict,
}

/// 幂等上传判定：缺失上传；同名同哈希跳过；同名异哈希默认冲突，显式 replace 才替换。
pub(super) fn decide_asset_action(
    local_hash: &str,
    remote_hash: Option<&str>,
    replace: bool,
) -> AssetAction {
    match remote_hash {
        None => AssetAction::Upload,
        Some(remote) if remote.eq_ignore_ascii_case(local_hash) => AssetAction::Skip,
        Some(_) if replace => AssetAction::Upload,
        Some(_) => AssetAction::Conflict,
    }
}

/// 从 CNB Release JSON 取 `name -> hash_value`；非 sha256 或没有哈希的附件按空串处理，
/// 这样不会被误判成「同哈希」而跳过，会进入冲突分支。
pub(super) fn release_asset_hashes(release: &serde_json::Value) -> HashMap<String, String> {
    let mut hashes = HashMap::new();
    let Some(items) = release["assets"].as_array() else {
        return hashes;
    };
    for item in items {
        let Some(name) = item["name"].as_str() else {
            continue;
        };
        let algo_ok = item["hash_algo"]
            .as_str()
            .map(|algo| algo.eq_ignore_ascii_case("sha256"))
            .unwrap_or(true);
        let hash = if algo_ok {
            item["hash_value"].as_str().unwrap_or("").to_string()
        } else {
            String::new()
        };
        hashes.insert(name.to_string(), hash);
    }
    hashes
}