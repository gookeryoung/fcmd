//! 发版后发布：等待产物齐全、收集校验并发布到 PyPI。

use super::*;

pub(super) fn publish_steps_planned() -> Vec<Step> {
    vec![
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
    tag: &str,
    version: &Version,
    remote: &str,
    args: &ReleaseArgs,
    report: &mut Report,
) -> ToolResult {
    if report.stage == Stage::Publish {
        report.steps = publish_steps_planned();
    } else {
        report.steps.extend(publish_steps_planned());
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
    let pypi_token = std::env::var("PYPI_TOKEN")
        .ok()
        .filter(|value| !value.trim().is_empty());
    let pypi_ready = pypi_token.is_some() || pypirc_exists();
    if !pypi_ready {
        printer.ok("未配置 PyPI 凭据，只核对 Release 附件，跳过取回与 PyPI 上传");
    }
    let cnb = cnb_context(root, remote)?;
    if cnb.token.is_none() {
        return Err(FcmdError::precondition(
            "缺少 CNB 令牌：设置 CNB_TOKEN（需要 repo-release:r），或先登录 git 凭据",
        )
        .with_code("release.token-missing")
        .with_hint("设置 CNB_TOKEN（需要 repo-release:r）后重试"));
    }

    printer.ok("发布预检通过");

    // PyPI 只在这里写一次：四条 tag 流水线只把产物挂到 Release，本机等它们齐了再
    // 一次性上传。任何一条流水线没跑完，PyPI 上就一个文件都不会有——不会留下
    // 「半个版本」（0.5.0 / 0.5.1 就是这么来的）。
    if !pypi_ready {
        // 没有凭据就只核对 Release 附件：不取回、不上传，也不去轮询一个注定不会出现的
        // PyPI 版本——否则命令会在末尾白等 15 分钟再报错，与「跳过」的承诺相反。
        let expected = expected_release_assets(version);
        wait_release_assets(root, &cnb, tag, &expected, 1800, printer)?;
        skip_pypi_steps(&mut report.steps);
        return Ok(());
    }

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

/// 没有 PyPI 凭据时的三步：取回、上传、PyPI 回查一起标 `Skipped`。
///
/// `verify` 不能漏：它标着 `Done` 就等于宣称「PyPI 5 个文件齐了」，而这条路根本没上传过
/// （ADR 0021「边界与例外」：只补 Release 附件，命令仍然成功）。
pub(super) fn skip_pypi_steps(steps: &mut [Step]) {
    for (id, detail) in [
        ("collect", "未配置 PyPI 凭据"),
        ("pypi", "未配置 PyPI 凭据"),
        (
            "verify",
            "Release 附件已核对；未配置 PyPI 凭据，跳过 PyPI 回查",
        ),
    ] {
        set_step(steps, id, StepStatus::Skipped, detail.to_string());
    }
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
