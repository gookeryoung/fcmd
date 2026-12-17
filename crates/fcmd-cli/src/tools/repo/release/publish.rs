//! 发版后发布：等待产物齐全、收集校验并发布到 PyPI；
//! 安装包画像（wslman）则在等 tag 校验后幂等上传附件并回查。

use super::*;

/// 上传摘要：区分补传 / 替换 / 同哈希跳过，单件场景直接点名产物。
pub(super) fn format_asset_upload_detail(
    uploaded: &[String],
    replaced: &[String],
    skipped: &[String],
) -> String {
    if uploaded.is_empty() {
        return format!(
            "全部跳过：{} 个附件哈希一致（{}）",
            skipped.len(),
            skipped.join("、")
        );
    }
    let added = uploaded
        .iter()
        .filter(|name| !replaced.contains(name))
        .cloned()
        .collect::<Vec<_>>();
    let mut parts = Vec::new();
    if !added.is_empty() {
        parts.push(format!("补传 {} 个（{}）", added.len(), added.join("、")));
    }
    if !replaced.is_empty() {
        parts.push(format!(
            "替换 {} 个（{}）",
            replaced.len(),
            replaced.join("、")
        ));
    }
    if !skipped.is_empty() {
        parts.push(format!(
            "跳过 {} 个同哈希（{}）",
            skipped.len(),
            skipped.join("、")
        ));
    }
    parts.join("；")
}

pub(super) fn publish_steps_planned(
    profile: &ActiveProfile<'_>,
    version: &Version,
) -> Vec<Step> {
    if let Some(installer) = &profile.installer {
        let count = expected_installer_assets(version, installer).len();
        let manifest = installer_manifest_name(version, installer);
        let manifest_tail = if installer.sign_manifest {
            format!("{manifest} 与 {manifest}.minisig 最后上传")
        } else {
            format!("{manifest} 最后上传")
        };
        return vec![
            Step::planned(
                "release-ci",
                format!("等 CNB tag 校验全绿（{}）", profile.tag_gates.join(" / ")),
            ),
            Step::planned(
                "upload",
                format!(
                    "比对 Release 附件（{count} 个）：缺失上传 / 同哈希跳过 / 异哈希冲突；{manifest_tail}"
                ),
            ),
            Step::planned("verify-assets", "重列 Release 附件并下载回算 SHA256"),
        ];
    }
    vec![
        Step::planned(
            "release-ci",
            "等 CNB 4 条 tag 流水线全绿（release-linux / release-aarch64 / release-musllinux / release-windows）",
        ),
        Step::planned(
            "collect",
            "等 Release 15 个附件齐 → 取回 → 按四份 SHA256SUMS 自检",
        ),
        Step::planned("pypi", "5 个文件一次性上传 PyPI（--check-url 跳过已存在）"),
        Step::planned("verify", "回查 PyPI 5 个文件"),
    ]
}

#[allow(clippy::too_many_arguments)]
pub(super) fn publish(
    _ctx: &Ctx,
    printer: &Printer,
    root: &Path,
    profile: &ActiveProfile<'_>,
    tag: &str,
    version: &Version,
    remote: &str,
    args: &ReleaseArgs,
    report: &mut Report,
) -> ToolResult {
    let planned = publish_steps_planned(profile, version);
    if report.stage == Stage::Publish {
        report.steps = planned;
    } else {
        // `--apply` 的计划步骤里已经排好后续步骤，这里不重复追加。
        for step in planned {
            if !report.steps.iter().any(|existing| existing.id == step.id) {
                report.steps.push(step);
            }
        }
    }

    if args.dry_run {
        return Ok(());
    }

    if git_dirty(root)? != 0 {
        return Err(FcmdError::precondition(
            "工作区有未提交改动：发布必须从发版提交开始",
        ));
    }
    if !tag_points_head(root, tag)? {
        return Err(FcmdError::precondition(format!(
            "tag {tag} 不指向当前提交，先切回发版提交"
        )));
    }
    if read_current_version(root)? != *version {
        return Err(FcmdError::precondition(format!(
            "Cargo.toml 版本不是 {version}，先同步版本"
        )));
    }
    if let Some(installer) = &profile.installer {
        return publish_installer(printer, root, profile, installer, tag, version, remote, args, report);
    }
    let pypi_token = std::env::var("PYPI_TOKEN")
        .ok()
        .filter(|value| !value.trim().is_empty());
    if pypi_token.is_none() && !pypirc_exists() {
        return Err(FcmdError::precondition(
            "缺少 PyPI 凭据：设置 PYPI_TOKEN，或配置 ~/.pypirc",
        )
        .with_code("release.pypi-credentials-missing")
        .with_hint("配置 PyPI 凭据后重试；缺少凭据不再静默跳过发布"));
    }
    let cnb = cnb_context(root, remote)?;
    if cnb.token.is_none() {
        return Err(FcmdError::precondition(
            "缺少 CNB 令牌：设置 CNB_TOKEN（需要 Release 与提交状态只读权限），或先登录 git 凭据",
        )
        .with_code("release.token-missing")
        .with_hint("设置 CNB_TOKEN 后重试"));
    }

    printer.ok("发布预检通过");

    // 先看四条 tag 流水线的提交状态：任一失败立刻报错并给出日志链接，
    // 不再对着缺附件的 Release 盲等 30 分钟。
    let sha = git_head_sha(root)?;
    let tag_gates = profile.gate_names(PipelineKind::Tag);
    wait_pipeline_gate(root, &cnb, &sha, PipelineKind::Tag, &tag_gates, 1800, printer)?;
    set_step(
        &mut report.steps,
        "release-ci",
        StepStatus::Done,
        format!("{} 全绿", tag_gates.join(" / ")),
    );

    // PyPI 只在这里写一次：四条 tag 流水线只把产物挂到 Release，本机等它们齐了再
    // 一次性上传。任何一条流水线没跑完，PyPI 上就一个文件都不会有——不会留下
    // 「半个版本」（0.5.0 / 0.5.1 就是这么来的）。
    let files = collect_remote_artifacts(root, &cnb, tag, version, printer)?;
    set_step(
        &mut report.steps,
        "collect",
        StepStatus::Done,
        format!("{} 个文件已取回并校验", files.len()),
    );
    publish_files_to_pypi(root, &files, pypi_token.as_deref())?;
    set_step(
        &mut report.steps,
        "pypi",
        StepStatus::Done,
        format!("{} 个文件一次性上传", files.len()),
    );

    wait_pypi_complete(root, version, 900, printer)?;
    set_step(
        &mut report.steps,
        "verify",
        StepStatus::Done,
        "PyPI 5 个文件".to_string(),
    );
    Ok(())
}

/// 安装包画像的后半场：等 tag 校验 → 幂等上传 `release/` 附件 → 下载回算回查。
#[allow(clippy::too_many_arguments)]
fn publish_installer(
    printer: &Printer,
    root: &Path,
    profile: &ActiveProfile<'_>,
    installer: &InstallerDef,
    tag: &str,
    version: &Version,
    remote: &str,
    args: &ReleaseArgs,
    report: &mut Report,
) -> ToolResult {
    let cnb = cnb_context(root, remote)?;
    if cnb.token.is_none() {
        return Err(FcmdError::precondition(
            "缺少 CNB 令牌：设置 CNB_TOKEN（需要 Release 写权限），或先登录 git 凭据",
        )
        .with_code("release.token-missing")
        .with_hint("设置 CNB_TOKEN 后重试"));
    }
    if !curl_ready() {
        return Err(FcmdError::precondition(format!(
            "找不到 curl（{}）：上传 Release 附件需要它",
            curl_program()
        )));
    }

    let sha = git_head_sha(root)?;
    let tag_gates = profile.gate_names(PipelineKind::Tag);
    wait_pipeline_gate(root, &cnb, &sha, PipelineKind::Tag, &tag_gates, 1800, printer)?;
    set_step(
        &mut report.steps,
        "release-ci",
        StepStatus::Done,
        format!("{} 全绿", tag_gates.join(" / ")),
    );

    // 上传前先校验本地 release/：缺失 / 清单不符 / 超限都挡住，不上传未验证字节。
    let verified = validate_installer_artifacts(root, version, installer)?;
    let dir = root.join(&installer.dir);
    let manifest_name = installer_manifest_name(version, installer);
    let manifest_path = dir.join(&manifest_name);
    let manifest_hash = sha256_file(&manifest_path)?;
    let mut local_hashes: HashMap<String, String> = verified.iter().cloned().collect();
    local_hashes.insert(manifest_name.clone(), manifest_hash.clone());
    let mut ordered: Vec<String> = verified.iter().map(|(name, _)| name.clone()).collect();
    ordered.push(manifest_name.clone());

    let notes_path = root.join(format!("docs/releases/{tag}.md"));
    let notes = fs::read_to_string(&notes_path)
        .map(|text| text.trim().to_string())
        .unwrap_or_else(|_| tag.to_string());
    let app_name = ordered
        .first()
        .map(|name| name.split('_').next().unwrap_or_default())
        .filter(|name| !name.is_empty())
        .unwrap_or(profile.id);
    let release_name = format!("{app_name} {tag}");

    let existing = fetch_release(root, &cnb, tag)?;
    let existing_hashes = existing
        .as_ref()
        .map(release_asset_hashes)
        .unwrap_or_default();
    if installer.sign_manifest {
        let sig_name = format!("{manifest_name}.minisig");
        let remote_manifest = existing_hashes.get(&manifest_name).map(String::as_str);
        let remote_sig = existing_hashes
            .get(&sig_name)
            .map(String::as_str)
            .unwrap_or_default();
        let manifest_unchanged =
            remote_manifest.is_some_and(|hash| hash.eq_ignore_ascii_case(&manifest_hash));
        if manifest_unchanged && !remote_sig.is_empty() {
            // minisign 签名带时间戳，重签会产生新哈希；清单字节未变且远端已有签名时
            // 直接沿用远端签名（比对时按同哈希跳过，回查按远端快照核对）。
            local_hashes.insert(sig_name.clone(), remote_sig.to_string());
            ordered.push(sig_name);
        } else {
            let key = minisign_key()?;
            let comment = format!("{} release {}", profile.id, file_label(&manifest_path));
            let sig_path = sign_file(root, &manifest_path, &key, &comment)?;
            let expected_sig = manifest_path.with_file_name(&sig_name);
            if sig_path != expected_sig {
                return Err(FcmdError::failure(format!(
                    "签名文件路径不符：期望 {}，实际 {}",
                    expected_sig.display(),
                    sig_path.display()
                )));
            }
            local_hashes.insert(sig_name.clone(), sha256_file(&sig_path)?);
            ordered.push(sig_name);
        }
    }

    let (release, created) = match existing {
        Some(release) => (release, false),
        None => ensure_release(root, &cnb, tag, &release_name, &notes)?,
    };
    let remote_hashes = release_asset_hashes(&release);

    let mut upload_names: Vec<String> = Vec::new();
    let mut replaced: Vec<String> = Vec::new();
    let mut skipped_names: Vec<String> = Vec::new();
    let mut conflicts: Vec<String> = Vec::new();
    for name in &ordered {
        let local_hash = local_hashes.get(name).map(String::as_str).unwrap_or_default();
        let remote_hash = remote_hashes.get(name).map(String::as_str);
        match decide_asset_action(local_hash, remote_hash, args.replace_assets) {
            AssetAction::Upload => {
                if remote_hashes.contains_key(name) {
                    replaced.push(name.clone());
                }
                upload_names.push(name.clone());
            }
            AssetAction::Skip => skipped_names.push(name.clone()),
            AssetAction::Conflict => conflicts.push(name.clone()),
        }
    }
    if !conflicts.is_empty() {
        return Err(FcmdError::check_failed(format!(
            "Release {tag} 已有同名附件但哈希不同：{}；确认替换请加 --replace-assets",
            conflicts.join("、")
        ))
        .with_code("release.asset-conflict")
        .with_hint("默认不覆盖已发布字节；确需换包时显式传 --replace-assets，并确认清单同步更新"));
    }

    for name in &upload_names {
        upload_release_asset(root, &cnb, &release, &dir.join(name))?;
    }
    if created {
        publish_release(root, &cnb, &release, &release_name, &notes)?;
    }
    let upload_detail = format_asset_upload_detail(&upload_names, &replaced, &skipped_names);
    set_step(&mut report.steps, "upload", StepStatus::Done, upload_detail);

    // 上传后回查：重列附件 + 下载回算 SHA256。
    verify_remote_release_assets(root, &cnb, tag, &ordered, &local_hashes)?;
    set_step(
        &mut report.steps,
        "verify-assets",
        StepStatus::Done,
        format!("{} 个附件回查哈希一致", ordered.len()),
    );
    Ok(())
}

/// 重列 Release 附件并逐个下载回算 SHA256，与本地哈希逐项比对。
fn verify_remote_release_assets(
    root: &Path,
    cnb: &CnbContext,
    tag: &str,
    ordered: &[String],
    local_hashes: &HashMap<String, String>,
) -> Result<(), FcmdError> {
    let release_after = fetch_release(root, cnb, tag)?.ok_or_else(|| {
        FcmdError::failure(format!("回查失败：Release {tag} 不存在"))
            .with_code("release.upload-failed")
    })?;
    let remote_names = asset_names(&release_after);
    let missing = ordered
        .iter()
        .filter(|name| !remote_names.contains(name))
        .cloned()
        .collect::<Vec<_>>();
    if !missing.is_empty() {
        return Err(FcmdError::failure(format!(
            "上传后 Release {tag} 仍缺附件：{}",
            missing.join("、")
        ))
        .with_code("release.upload-failed"));
    }

    let sequence = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!(
        "fcmd-release-verify-{}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&tmp)
        .map_err(|err| FcmdError::failure(format!("创建回查临时目录失败：{err}")))?;
    let outcome = (|| -> Result<(), FcmdError> {
        for name in ordered {
            let dest = tmp.join(name);
            download_asset(root, cnb, tag, name, &dest)?;
            let actual = sha256_file(&dest)?;
            let expected = local_hashes.get(name).map(String::as_str).unwrap_or_default();
            if !actual.eq_ignore_ascii_case(expected) {
                return Err(FcmdError::failure(format!(
                    "回查失败：{name} 远端字节与本地不一致（远端 {actual}，本地 {expected}）"
                ))
                .with_code("release.upload-failed"));
            }
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&tmp);
    outcome
}

/// fcmd 显式补发的汇总：上传了哪些、总附件数与可读摘要。
pub(super) struct FcmdAssetSync {
    pub(super) uploaded: Vec<String>,
    pub(super) total: usize,
    pub(super) detail: String,
}

/// 校验并整理好的 fcmd 本地 Release 附件（15 项及其本地路径 / SHA256）。
pub(super) struct PreparedFcmdAssets {
    expected: Vec<String>,
    paths: HashMap<String, PathBuf>,
    hashes: HashMap<String, String>,
}

/// 先校验 `dist/` 四份 `SHA256SUMS*` 与产物哈希，再定位 15 个期望附件的本地文件。
pub(super) fn prepare_fcmd_assets(
    root: &Path,
    tag: &str,
    version: &Version,
) -> Result<PreparedFcmdAssets, FcmdError> {
    verify_checksums(root, version)?;
    let expected = expected_release_assets(version);
    let paths = fcmd_asset_paths(root, tag, &expected)?;
    let mut hashes: HashMap<String, String> = HashMap::new();
    for name in &expected {
        let path = paths
            .get(name)
            .ok_or_else(|| FcmdError::internal(format!("缺少本地附件路径：{name}")))?;
        hashes.insert(name.clone(), sha256_file(path)?);
    }
    Ok(PreparedFcmdAssets {
        expected,
        paths,
        hashes,
    })
}

/// 从已校验的 `dist/` 幂等补传 fcmd Release 缺失附件（ADR 0038 D8）。
///
/// 前置：`dist/` 四份 `SHA256SUMS*` 与产物逐条一致；Release 必须已由 tag 流水线创建。
/// 语义与安装包画像相同：缺失上传 / 同哈希跳过 / 异哈希冲突；上传后下载回算回查。
pub(super) fn upload_fcmd_assets(
    root: &Path,
    cnb: &CnbContext,
    tag: &str,
    version: &Version,
    replace_assets: bool,
    printer: &Printer,
) -> Result<FcmdAssetSync, FcmdError> {
    let prepared = prepare_fcmd_assets(root, tag, version)?;
    sync_fcmd_assets(root, cnb, tag, &prepared, replace_assets, printer)
}

/// 已校验附件的 Release 比对 / 补传 / 回查；`--republish-assets` 与 `--ci upload-assets` 共用。
pub(super) fn sync_fcmd_assets(
    root: &Path,
    cnb: &CnbContext,
    tag: &str,
    prepared: &PreparedFcmdAssets,
    replace_assets: bool,
    printer: &Printer,
) -> Result<FcmdAssetSync, FcmdError> {
    let expected = &prepared.expected;
    let local_hashes = &prepared.hashes;
    let release = fetch_release(root, cnb, tag)?.ok_or_else(|| {
        FcmdError::precondition(format!("Release {tag} 不存在，无法补发：先让 tag 流水线创建 Release"))
            .with_code("release.precondition-failed")
            .with_hint("确认 tag 已推送且 CNB Release 已创建后重试")
    })?;
    let remote_hashes = release_asset_hashes(&release);

    let mut upload_names: Vec<String> = Vec::new();
    let mut replaced: Vec<String> = Vec::new();
    let mut skipped_names: Vec<String> = Vec::new();
    let mut conflicts: Vec<String> = Vec::new();
    for name in expected {
        let local_hash = local_hashes.get(name).map(String::as_str).unwrap_or_default();
        let remote_hash = remote_hashes.get(name).map(String::as_str);
        match decide_asset_action(local_hash, remote_hash, replace_assets) {
            AssetAction::Upload => {
                if remote_hashes.contains_key(name) {
                    replaced.push(name.clone());
                }
                upload_names.push(name.clone());
            }
            AssetAction::Skip => skipped_names.push(name.clone()),
            AssetAction::Conflict => conflicts.push(name.clone()),
        }
    }
    if !conflicts.is_empty() {
        return Err(FcmdError::check_failed(format!(
            "Release {tag} 已有同名附件但哈希不同：{}；确认替换请加 --replace-assets",
            conflicts.join("、")
        ))
        .with_code("release.asset-conflict")
        .with_hint("默认不覆盖已发布字节；确需换包时显式传 --replace-assets"));
    }

    for name in &upload_names {
        let path = prepared
            .paths
            .get(name)
            .ok_or_else(|| FcmdError::internal(format!("缺少本地附件路径：{name}")))?;
        upload_release_asset(root, cnb, &release, path)?;
    }
    let detail = format_asset_upload_detail(&upload_names, &replaced, &skipped_names);
    printer.ok(format!("Release {tag}：{detail}"));
    verify_remote_release_assets(root, cnb, tag, expected, local_hashes)?;
    Ok(FcmdAssetSync {
        uploaded: upload_names,
        total: expected.len(),
        detail,
    })
}

/// 把 fcmd 15 个 Release 附件映射到本地文件：产物/校验和/签名优先 `dist/`，
/// 其次仓库根（`--ci sign` 把签名写在根）；`RELEASE_NOTES.md` 优先取发布说明源文件。
pub(super) fn fcmd_asset_paths(
    root: &Path,
    tag: &str,
    expected: &[String],
) -> Result<HashMap<String, PathBuf>, FcmdError> {
    let dist = root.join("dist");
    let mut paths = HashMap::new();
    let mut missing = Vec::new();
    for name in expected {
        let path = match name.as_str() {
            "README.md" => root.join("README.md"),
            "RELEASE_NOTES.md" => {
                let source = root.join(format!("docs/releases/{tag}.md"));
                if source.is_file() {
                    source
                } else {
                    root.join("RELEASE_NOTES.md")
                }
            }
            _ => {
                let in_dist = dist.join(name);
                if in_dist.is_file() {
                    in_dist
                } else {
                    root.join(name)
                }
            }
        };
        if path.is_file() {
            paths.insert(name.clone(), path);
        } else {
            missing.push(name.clone());
        }
    }
    if !missing.is_empty() {
        return Err(FcmdError::precondition(format!(
            "本地缺 Release 附件，无法补发：{}",
            missing.join("、")
        ))
        .with_code("release.artifact-missing")
        .with_hint("先让 dist/ 含已校验产物，并保留 README.md 与发布说明（RELEASE_NOTES.md 或 docs/releases/<tag>.md）"));
    }
    Ok(paths)
}

pub(super) fn expected_windows_assets(version: &Version) -> Vec<String> {
    vec![
        format!("fcmd-{version}-x86_64-pc-windows-msvc.zip"),
        format!("fcmd-{version}-cp310-abi3-win_amd64.whl"),
        "SHA256SUMS-windows.txt".to_string(),
        "SHA256SUMS-windows.txt.minisig".to_string(),
    ]
}

pub(super) fn expected_pypi_files(version: &Version) -> Vec<String> {
    vec![
        format!("fcmd-{version}-cp310-abi3-manylinux_2_34_x86_64.whl"),
        format!("fcmd-{version}-cp310-abi3-manylinux_2_34_aarch64.whl"),
        format!("fcmd-{version}-cp310-abi3-musllinux_1_2_x86_64.whl"),
        format!("fcmd-{version}-cp310-abi3-win_amd64.whl"),
        format!("fcmd-{version}.tar.gz"),
    ]
}

/// Release 上应该有的一整套：三平台 wheel + sdist + 两个二进制归档 + 四份校验和
/// （各带一份签名）+ 说明与 README。少任何一项都说明某条流水线没跑完。
pub(super) fn expected_release_assets(version: &Version) -> Vec<String> {
    vec![
        format!("fcmd-{version}-cp310-abi3-manylinux_2_34_x86_64.whl"),
        format!("fcmd-{version}-cp310-abi3-manylinux_2_34_aarch64.whl"),
        format!("fcmd-{version}-cp310-abi3-musllinux_1_2_x86_64.whl"),
        format!("fcmd-{version}-cp310-abi3-win_amd64.whl"),
        format!("fcmd-{version}.tar.gz"),
        format!("fcmd-{version}-x86_64-unknown-linux-gnu.tar.gz"),
        format!("fcmd-{version}-x86_64-pc-windows-msvc.zip"),
        "SHA256SUMS.txt".to_string(),
        "SHA256SUMS.txt.minisig".to_string(),
        "SHA256SUMS-aarch64.txt".to_string(),
        "SHA256SUMS-musllinux.txt".to_string(),
        "SHA256SUMS-windows.txt".to_string(),
        "SHA256SUMS-windows.txt.minisig".to_string(),
        "RELEASE_NOTES.md".to_string(),
        "README.md".to_string(),
    ]
}

pub(super) fn pypirc_exists() -> bool {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .map(|home| home.join(".pypirc").is_file())
        .unwrap_or(false)
}

/// 一次性把一批文件推上 PyPI。`--check-url` / `--skip-existing` 让重跑幂等：
/// 已经存在的文件跳过，缺的补上——半个版本重发时不会因为「文件已存在」整条失败。
pub(super) fn publish_files_to_pypi(
    root: &Path,
    files: &[PathBuf],
    token: Option<&str>,
) -> Result<(), FcmdError> {
    if files.is_empty() {
        return Err(FcmdError::precondition("没有可发布的文件"));
    }
    if let Some(token) = token {
        if command_available("uv") {
            let mut command = Command::new("uv");
            command
                .args(["publish", "--check-url", "https://pypi.org/simple/fcmd/"])
                .args(files)
                .env("UV_PUBLISH_TOKEN", token);
            run_checked(root, &mut command, "uv publish")?;
        } else {
            let mut command = Command::new("uvx");
            command
                .args(["twine", "upload", "--skip-existing"])
                .args(files)
                .env("TWINE_USERNAME", "__token__")
                .env("TWINE_PASSWORD", token);
            run_checked(root, &mut command, "twine upload")?;
        }
        return Ok(());
    }
    if !pypirc_exists() {
        return Err(FcmdError::precondition(
            "缺少 PyPI 凭据：设置 PYPI_TOKEN，或配置 ~/.pypirc",
        ));
    }
    let mut command = Command::new("uvx");
    command
        .args(["twine", "upload", "--skip-existing"])
        .args(files);
    run_checked(root, &mut command, "twine upload")?;
    Ok(())
}

pub(super) fn pypi_filenames(root: &Path, version: &Version) -> Result<Vec<String>, FcmdError> {
    Ok(pypi_names(root, version)?.unwrap_or_default())
}

pub(super) fn wait_pypi_complete(
    root: &Path,
    version: &Version,
    timeout_secs: u64,
    printer: &Printer,
) -> Result<(), FcmdError> {
    let expected = expected_pypi_files(version);
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    printer.ok("等待 PyPI 文件齐全");
    loop {
        let names = pypi_filenames(root, version)?;
        let missing = expected
            .iter()
            .filter(|item| !names.contains(item))
            .cloned()
            .collect::<Vec<_>>();
        if missing.is_empty() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(FcmdError::failure(format!(
                "PyPI 文件不齐，超时（{}s）：{}",
                timeout_secs,
                missing.join("、")
            )));
        }
        std::thread::sleep(Duration::from_secs(15));
    }
}

pub(super) fn ensure_uv(root: &Path) -> Result<(), FcmdError> {
    if command_available("uv") {
        return Ok(());
    }
    let mut command = Command::new("python");
    command.args(["-m", "pip", "install", "--quiet", "uv"]);
    run_checked(root, &mut command, "pip install uv")?;
    Ok(())
}
