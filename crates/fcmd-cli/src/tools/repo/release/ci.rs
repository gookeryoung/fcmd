//! `release --ci`：流水线分阶段执行的入口。

use super::*;

pub(super) fn run_ci(ctx: &Ctx, args: &ReleaseArgs, stage: &str) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let root = args.root.as_path();
    match stage {
        "wheel" => {
            let wheel = build_wheel(
                root,
                args.expected.as_deref(),
                args.compatibility.as_deref(),
                args.target.as_deref(),
            )?;
            printer.ok(format!("wheel：{}", file_label(&wheel)));
        }
        "sdist" => {
            let tarball = build_sdist(root)?;
            printer.ok(format!("sdist：{}", file_label(&tarball)));
        }
        "binary" => {
            let version = read_current_version(root)?;
            let archive = build_binary(root, &version, args.target.as_deref())?;
            printer.ok(format!("binary：{}", file_label(&archive)));
        }
        "checksum" => {
            let out = args.sums.as_deref().unwrap_or("SHA256SUMS.txt");
            let files = dist_packages(root)?;
            write_checksums(root, out, &files)?;
            printer.ok(format!("校验和：{out}"));
        }
        "sign" => {
            let name = args.sums.as_deref().unwrap_or("SHA256SUMS.txt");
            let file = root.join(name);
            let key = minisign_key()?;
            let sig = sign_checksums(root, &file, &key)?;
            printer.ok(format!("签名：{}", file_label(&sig)));
        }
        "notes" => {
            let tag = cnb_tag()?;
            let notes = root.join(format!("docs/releases/{tag}.md"));
            if !notes.is_file() {
                return Err(FcmdError::precondition(format!(
                    "缺少发布说明 {}",
                    notes.display()
                )));
            }
            copy_file(&notes, &root.join("RELEASE_NOTES.md"))?;
            printer.ok(format!("发布说明：docs/releases/{tag}.md"));
        }
        "wait" => {
            let tag = cnb_tag()?;
            let remote = detect_remote(root).unwrap_or_else(|| "origin".to_string());
            let cnb = cnb_context(root, &remote)?;
            wait_release(root, &cnb, &tag, 1800, &printer)?;
            printer.ok(format!("Release {tag} 已就绪"));
        }
        "verify-release" => {
            let tag = cnb_tag()?;
            let remote = detect_remote(root).unwrap_or_else(|| "origin".to_string());
            let cnb = cnb_context(root, &remote)?;
            let token = cnb
                .token
                .as_deref()
                .ok_or_else(|| FcmdError::precondition("缺少 CNB 令牌"))?;
            let url = format!("{}/{}/-/releases/tags/{}", cnb.api, cnb.slug, tag);
            let (status, release) = http_json(root, "GET", &url, Some(token), None)?;
            if status != 200 {
                return Err(FcmdError::failure(format!(
                    "读 CNB Release 失败：HTTP {status}"
                )));
            }
            let mut expected = Vec::new();
            let names = release["assets"]
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item["name"].as_str())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            if args.expected.is_none() && args.sums.is_none() {
                // release-linux：Release 由这条流水线创建，要求 Linux 全套附件。
                expected.extend([
                    "SHA256SUMS.txt".to_string(),
                    "SHA256SUMS.txt.minisig".to_string(),
                    "RELEASE_NOTES.md".to_string(),
                ]);
                if !names.iter().any(|name| name.ends_with(".whl")) {
                    return Err(FcmdError::failure(format!("Release {tag} 缺 wheel")));
                }
                if !names
                    .iter()
                    .any(|name| name.contains("x86_64-unknown-linux-gnu.tar.gz"))
                {
                    return Err(FcmdError::failure(format!("Release {tag} 缺 Linux 二进制")));
                }
            }
            if let Some(sums) = args.sums.as_deref() {
                expected.push(sums.to_string());
            }
            if let Some(platform) = args.expected.as_deref()
                && !names.iter().any(|name| name.contains(platform))
            {
                return Err(FcmdError::failure(format!(
                    "Release {tag} 缺 *{platform}*.whl"
                )));
            }
            verify_release_assets(&release, &expected)?;
            printer.ok(format!("Release {tag} 附件核对通过"));
        }
        "verify-windows" => {
            let tag = cnb_tag()?;
            let version = read_current_version(root)?;
            let remote = detect_remote(root).unwrap_or_else(|| "origin".to_string());
            let cnb = cnb_context(root, &remote)?;
            let token = cnb
                .token
                .as_deref()
                .ok_or_else(|| FcmdError::precondition("缺少 CNB 令牌"))?;
            let url = format!("{}/{}/-/releases/tags/{}", cnb.api, cnb.slug, tag);
            let (status, release) = http_json(root, "GET", &url, Some(token), None)?;
            if status != 200 {
                return Err(FcmdError::failure(format!(
                    "读 CNB Release 失败：HTTP {status}"
                )));
            }
            verify_release_assets(&release, &expected_windows_assets(&version))?;
            printer.ok(format!("Release {tag} 的 Windows 附件核对通过"));
        }
        "collect" => {
            let tag = cnb_tag()?;
            let version = read_current_version(root)?;
            let remote = detect_remote(root).unwrap_or_else(|| "origin".to_string());
            let cnb = cnb_context(root, &remote)?;
            let files = collect_remote_artifacts(root, &cnb, &tag, &version, &printer)?;
            printer.ok(format!(
                "取回并校验 {} 个文件：{}",
                files.len(),
                files
                    .iter()
                    .map(|path| file_label(path))
                    .collect::<Vec<_>>()
                    .join("、")
            ));
        }
        "publish-pypi" => {
            let token = std::env::var("PYPI_TOKEN")
                .ok()
                .filter(|value| !value.trim().is_empty());
            let Some(token) = token else {
                printer.ok("未注入 PYPI_TOKEN，跳过 PyPI 发布");
                return Ok(());
            };
            let files: Vec<PathBuf> = dist_packages(root)?
                .into_iter()
                .filter(|path| {
                    let name = file_label(path);
                    name.ends_with(".whl") || name.ends_with(".tar.gz")
                })
                .collect();
            if files.is_empty() {
                return Err(FcmdError::precondition("dist 里没有可发布的文件"));
            }
            ensure_uv(root)?;
            let mut command = Command::new("uv");
            command
                .args(["publish", "--check-url", "https://pypi.org/simple/fcmd/"])
                .args(&files)
                .env("UV_PUBLISH_TOKEN", token);
            run_checked(root, &mut command, "uv publish")?;
            printer.ok("PyPI 发布完成");
        }
        "upload-assets" => {
            let tag = cnb_tag()?;
            let version = read_current_version(root)?;
            let remote = detect_remote(root).unwrap_or_else(|| "origin".to_string());
            let cnb = cnb_context(root, &remote)?;
            if cnb.token.is_none() {
                return Err(FcmdError::precondition(
                    "缺少 CNB 令牌：设置 CNB_TOKEN（需要 Release 写权限）",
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
            let outcome =
                upload_fcmd_assets(root, &cnb, &tag, &version, args.replace_assets, &printer)?;
            printer.ok(format!(
                "{} 个附件已核验（补传 {}，跳过 {}）",
                outcome.total,
                outcome.uploaded.len(),
                outcome.skipped
            ));
        }
        other => {
            return Err(FcmdError::data(format!(
                "未知的 CI 阶段：{other}（wheel/sdist/binary/checksum/sign/notes/wait/verify-release/verify-windows/collect/publish-pypi/upload-assets）"
            )));
        }
    }
    Ok(())
}
