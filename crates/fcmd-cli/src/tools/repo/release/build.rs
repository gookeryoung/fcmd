//! 本地制品构建：wheel / sdist / 二进制、校验和与签名。

use super::*;

pub(super) fn build_wheel(
    root: &Path,
    expected: Option<&str>,
    compatibility: Option<&str>,
    target: Option<&str>,
) -> Result<PathBuf, FcmdError> {
    let dist = root.join("dist");
    fs::create_dir_all(&dist)
        .map_err(|err| FcmdError::failure(format!("创建 dist 失败：{err}")))?;
    remove_by_ext(&dist, "whl")?;

    let host = host_triple(root)?;
    let triple = resolve_target(&host, target);
    let cross = is_cross_compile(&host, &triple);

    let use_uv = command_available("uv");
    let python = if use_uv && !cross {
        Some(ensure_python_313(root)?)
    } else {
        None
    };
    let mut command = if use_uv {
        let mut command = Command::new("uvx");
        command.args([
            "--from",
            "maturin>=1.9,<2.0",
            "maturin",
            "build",
            "--release",
            "--features",
            "full",
            "--out",
            "dist",
        ]);
        command
    } else {
        let mut command = Command::new("maturin");
        command.args(["build", "--release", "--features", "full", "--out", "dist"]);
        command
    };
    if let Some(target) = target.filter(|value| !value.trim().is_empty()) {
        command.args(["--target", target]);
    }
    if let Some(compatibility) = compatibility {
        command.args(["--compatibility", compatibility]);
    }
    // 交叉编译到 Windows 时不注入宿主 PYO3_PYTHON：否则 pyo3-build-config 会把
    // Linux 解释器当成目标环境来查询。pyo3 0.30 在 Windows 用 raw-dylib 链接
    // python3.dll，不需要目标 Python 的导入库（ADR 0022）。
    if !cross && let Some(python) = python {
        command.env("PYO3_PYTHON", python);
    }
    run_checked_with_timeout(root, &mut command, "maturin build", BUILD_TIMEOUT)?;

    let wheels = files_with_ext(&dist, "whl")?;
    if wheels.len() != 1 {
        return Err(FcmdError::failure(format!(
            "dist 里应只有一个 wheel，实际 {} 个",
            wheels.len()
        )));
    }
    let wheel = wheels[0].clone();
    if let Some(expected) = expected {
        let name = file_label(&wheel);
        if !name.contains(expected) {
            return Err(FcmdError::failure(format!(
                "wheel 平台标签不符：期望含 {expected}，实际 {name}"
            )));
        }
    }
    Ok(wheel)
}

pub(super) fn build_sdist(root: &Path) -> Result<PathBuf, FcmdError> {
    let dist = root.join("dist");
    fs::create_dir_all(&dist)
        .map_err(|err| FcmdError::failure(format!("创建 dist 失败：{err}")))?;
    remove_by_ext(&dist, "tar.gz")?;

    let use_uv = command_available("uv");
    let mut command = if use_uv {
        let mut command = Command::new("uvx");
        command.args([
            "--from",
            "maturin>=1.9,<2.0",
            "maturin",
            "sdist",
            "--out",
            "dist",
        ]);
        command
    } else {
        let mut command = Command::new("maturin");
        command.args(["sdist", "--out", "dist"]);
        command
    };
    run_checked_with_timeout(root, &mut command, "maturin sdist", BUILD_TIMEOUT)?;

    let tarballs = files_with_ext(&dist, "tar.gz")?;
    if tarballs.len() != 1 {
        return Err(FcmdError::failure(format!(
            "dist 里应只有一个 sdist，实际 {} 个",
            tarballs.len()
        )));
    }
    let tarball = tarballs[0].clone();
    validate_sdist(root, &tarball)?;
    Ok(tarball)
}

pub(super) fn validate_sdist(root: &Path, tarball: &Path) -> Result<(), FcmdError> {
    let required = [
        "LICENSE",
        "README.md",
        "pyproject.toml",
        "Cargo.toml",
        "Cargo.lock",
        "python/fcmd/__init__.py",
        "python/fcmd/__main__.py",
        "crates/fcmd-py/src/lib.rs",
    ];
    let output = Command::new("tar")
        .arg("-tzf")
        .arg(tarball)
        .current_dir(root)
        .fcmd_output()
        .map_err(|err| FcmdError::precondition(format!("无法执行 tar：{err}")))?;
    if !output.success() {
        return Err(FcmdError::failure("sdist 不是可读的 tar.gz"));
    }
    let listing = decode_output(&output.stdout);
    for item in required {
        let suffix = format!("/{item}");
        if !listing.lines().any(|line| line.ends_with(&suffix)) {
            return Err(FcmdError::failure(format!(
                "sdist 缺少 {item}：{}",
                file_label(tarball)
            )));
        }
    }
    Ok(())
}

pub(super) fn build_binary(
    root: &Path,
    version: &Version,
    target: Option<&str>,
) -> Result<PathBuf, FcmdError> {
    let host = host_triple(root)?;
    let triple = resolve_target(&host, target);
    let cross = is_cross_compile(&host, &triple);
    let (exe_name, archive_ext) = archive_spec(&triple)?;
    if cross && triple != "x86_64-pc-windows-msvc" {
        return Err(FcmdError::precondition(format!(
            "只支持从 Linux 交叉编译 x86_64-pc-windows-msvc，不支持 {triple}"
        )));
    }

    let target_dir = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target"));
    let host_exe = target_dir.join("release").join(exe_name);
    // Windows 不能在进程运行期间覆盖自己的 exe。用 target 里的 fcmd 自举时必须换一个
    // target-dir，否则 cargo 会在链接后复制阶段报 os error 32。交叉编译的产物不在
    // host 的 release/ 下，不会和当前进程冲突。
    let current = std::env::current_exe()
        .ok()
        .and_then(|path| path.canonicalize().ok());
    let conflict = !cross && current.is_some() && current == host_exe.canonicalize().ok();
    let build_dir = if conflict {
        root.join("dist/.binary/target")
    } else {
        target_dir.clone()
    };

    if cross {
        // Windows MSVC 目标在 Linux 上由 cargo-xwin 提供 CRT / Windows SDK（ADR 0022）。
        let mut command = Command::new("cargo");
        command.args([
            "xwin",
            "build",
            "--release",
            "-p",
            "fcmd-cli",
            "--target",
            &triple,
        ]);
        if std::env::var_os("CARGO_TARGET_DIR").is_some() {
            command.arg("--target-dir").arg(&build_dir);
        }
        run_checked_with_timeout(root, &mut command, "cargo xwin build", BUILD_TIMEOUT)?;
    } else {
        let mut command = Command::new("cargo");
        command.args(["build", "--release", "-p", "fcmd-cli"]);
        if conflict {
            command.arg("--target-dir").arg(&build_dir);
        }
        run_checked_with_timeout(root, &mut command, "cargo build", BUILD_TIMEOUT)?;
    }

    let exe = if cross {
        build_dir.join(&triple).join("release").join(exe_name)
    } else {
        build_dir.join("release").join(exe_name)
    };
    if !exe.is_file() {
        return Err(FcmdError::failure(format!("找不到 {}", exe.display())));
    }

    let stage = root.join(format!("dist/.binary/fcmd-{version}-{triple}"));
    let _ = fs::remove_dir_all(&stage);
    fs::create_dir_all(&stage)
        .map_err(|err| FcmdError::failure(format!("创建归档目录失败：{err}")))?;
    copy_file(&exe, &stage.join(exe_name))?;
    copy_file(&root.join("README.md"), &stage.join("README.md"))?;
    copy_file(&root.join("LICENSE"), &stage.join("LICENSE"))?;

    let out = root.join(format!("dist/fcmd-{version}-{triple}.{archive_ext}"));
    // 先清掉同一目标三元组的旧归档：Release 的附件是 `./dist/*.zip` 这种通配，
    // 旧版本残留会被一并上传，校验和也会把它们算进去（v0.5.0 发版时踩到过）。
    remove_files_ending_with(&root.join("dist"), &format!("-{triple}.{archive_ext}"))?;
    let _ = fs::remove_file(&out);
    if archive_ext == "zip" {
        if cfg!(windows) {
            let script = format!(
                "Compress-Archive -Path '{}' -DestinationPath '{}' -Force",
                powershell_path(&stage.join("*")),
                powershell_path(&out)
            );
            let mut command = Command::new("powershell");
            command.args(["-NoProfile", "-Command", &script]);
            run_checked(root, &mut command, "Compress-Archive")?;
        } else {
            // Linux 交叉编译流水线没有 PowerShell：用 zip -j 把三个文件平铺在归档根，
            // 与 Windows 上 Compress-Archive 的布局一致（安装器按根目录找 fcmd.exe）。
            let mut command = Command::new("zip");
            command
                .arg("-q")
                .arg("-j")
                .arg(&out)
                .arg(stage.join(exe_name))
                .arg(stage.join("README.md"))
                .arg(stage.join("LICENSE"));
            run_checked(root, &mut command, "zip")?;
        }
    } else {
        let status = Command::new("tar")
            .arg("-czf")
            .arg(&out)
            .arg("-C")
            .arg(&stage)
            .arg(".")
            .current_dir(root)
            .status()
            .map_err(|err| FcmdError::precondition(format!("无法执行 tar：{err}")))?;
        if !status.success() {
            return Err(FcmdError::failure(format!("打包失败：{}", out.display())));
        }
    }
    let _ = fs::remove_dir_all(&stage);
    if !out.is_file() {
        return Err(FcmdError::failure(format!(
            "二进制归档没有生成：{}",
            out.display()
        )));
    }
    if conflict {
        let _ = fs::remove_dir_all(&build_dir);
    }
    Ok(out)
}

pub(super) fn resolve_target(host: &str, requested: Option<&str>) -> String {
    requested
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(host)
        .to_string()
}

pub(super) fn is_cross_compile(host: &str, target: &str) -> bool {
    host != target
}

pub(super) fn archive_spec(triple: &str) -> Result<(&'static str, &'static str), FcmdError> {
    match triple {
        "x86_64-pc-windows-msvc" => Ok(("fcmd.exe", "zip")),
        "x86_64-unknown-linux-gnu" => Ok(("fcmd", "tar.gz")),
        _ => Err(FcmdError::failure(format!(
            "二进制归档只支持 x86_64-pc-windows-msvc / x86_64-unknown-linux-gnu，当前 {triple}"
        ))),
    }
}

pub(super) fn host_triple(root: &Path) -> Result<String, FcmdError> {
    let output = Command::new("rustc")
        .arg("-vV")
        .current_dir(root)
        .fcmd_output()
        .map_err(|err| FcmdError::precondition(format!("无法执行 rustc：{err}")))?;
    if !output.success() {
        return Err(FcmdError::failure("rustc -vV 失败"));
    }
    decode_output(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("host: ").map(str::to_string))
        .ok_or_else(|| FcmdError::failure("rustc -vV 里没有 host"))
}

pub(super) fn ensure_python_313(root: &Path) -> Result<PathBuf, FcmdError> {
    if let Ok(output) = Command::new("uv")
        .args(["python", "find", "3.13"])
        .current_dir(root)
        .fcmd_output()
    {
        let path = decode_output(&output.stdout).trim().to_string();
        if output.success() && !path.is_empty() {
            return Ok(PathBuf::from(path));
        }
    }
    let mut command = Command::new("uv");
    command.args(["python", "install", "3.13"]);
    run_checked(root, &mut command, "uv python install 3.13")?;

    let output = Command::new("uv")
        .args(["python", "find", "3.13"])
        .current_dir(root)
        .fcmd_output()
        .map_err(|err| FcmdError::precondition(format!("无法执行 uv：{err}")))?;
    let path = decode_output(&output.stdout).trim().to_string();
    if output.success() && !path.is_empty() {
        Ok(PathBuf::from(path))
    } else {
        Err(FcmdError::failure("uv 找不到 Python 3.13"))
    }
}

pub(super) fn write_checksums(
    root: &Path,
    out_name: &str,
    files: &[PathBuf],
) -> Result<PathBuf, FcmdError> {
    if files.is_empty() {
        return Err(FcmdError::failure("没有可写入校验和的文件"));
    }
    let mut rows = Vec::new();
    for path in files {
        let name = file_label(path);
        let hash = sha256_file(path)?;
        rows.push((name, hash));
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    let text = rows
        .iter()
        .map(|(name, hash)| format!("{hash}  {name}"))
        .collect::<Vec<_>>()
        .join("\n");
    let out = root.join(out_name);
    fs::write(&out, format!("{text}\n"))
        .map_err(|err| FcmdError::failure(format!("写不了 {out_name}：{err}")))?;
    Ok(out)
}

pub(super) fn sha256_file(path: &Path) -> Result<String, FcmdError> {
    let mut file = fs::File::open(path)
        .map_err(|err| FcmdError::failure(format!("读不了 {}：{err}", path.display())))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = std::io::Read::read(&mut file, &mut buffer)
            .map_err(|err| FcmdError::failure(format!("读不了 {}：{err}", path.display())))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

pub(super) fn minisign_key() -> Result<PathBuf, FcmdError> {
    if let Ok(value) = std::env::var("MINISIGN_SECRET_KEY") {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            let path = PathBuf::from(trimmed);
            if path.is_file() {
                return Ok(path);
            }
            let dir = std::env::temp_dir().join(format!("fcmd-minisign-{}", std::process::id()));
            fs::create_dir_all(&dir)
                .map_err(|err| FcmdError::failure(format!("创建临时目录失败：{err}")))?;
            let key = dir.join("minisign.key");
            let normalized = trimmed.replace("\r\n", "\n");
            fs::write(&key, format!("{normalized}\n"))
                .map_err(|err| FcmdError::failure(format!("写临时私钥失败：{err}")))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&key, fs::Permissions::from_mode(0o600));
            }
            return Ok(key);
        }
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .ok_or_else(|| FcmdError::precondition("找不到用户目录，无法定位 minisign 私钥"))?;
    let key = home.join(".fcmd-release").join("minisign.key");
    if key.is_file() {
        Ok(key)
    } else {
        Err(FcmdError::precondition(format!(
            "找不到签名私钥 {}：设置 MINISIGN_SECRET_KEY 指向密钥文件",
            key.display()
        )))
    }
}

pub(super) fn sign_checksums(root: &Path, file: &Path, key: &Path) -> Result<PathBuf, FcmdError> {
    sign_file(root, file, key, &format!("fcmd release {}", file_label(file)))
}

/// 用 minisign 给任意发布文件生成 `<file>.minisig`；私钥来自环境变量临时文件时签完即删。
pub(super) fn sign_file(
    root: &Path,
    file: &Path,
    key: &Path,
    trusted_comment: &str,
) -> Result<PathBuf, FcmdError> {
    let sig = PathBuf::from(format!("{}.minisig", file.display()));
    let _ = fs::remove_file(&sig);
    let mut command = Command::new("minisign");
    command
        .arg("-S")
        .arg("-s")
        .arg(key)
        .arg("-m")
        .arg(file)
        .arg("-x")
        .arg(&sig)
        .arg("-t")
        .arg(trusted_comment);
    run_checked(root, &mut command, "minisign")?;
    if key.starts_with(std::env::temp_dir()) {
        let _ = fs::remove_file(key);
        if let Some(dir) = key.parent() {
            let _ = fs::remove_dir(dir);
        }
    }
    Ok(sig)
}

pub(super) fn dist_packages(root: &Path) -> Result<Vec<PathBuf>, FcmdError> {
    let dist = root.join("dist");
    if !dist.is_dir() {
        return Err(FcmdError::precondition("缺少 dist/"));
    }
    // 只算当前版本的产物：dist/ 是跨版本复用的目录，旧版本残留既不该进校验和，
    // 也不该跟着 Release 的 `dist/*.whl` 通配一起上传。
    let version = read_current_version(root)?;
    let dashed = format!("fcmd-{version}-");
    let dotted = format!("fcmd-{version}.");
    let mut files = Vec::new();
    for entry in
        fs::read_dir(&dist).map_err(|err| FcmdError::failure(format!("读不了 dist：{err}")))?
    {
        let entry = entry.map_err(|err| FcmdError::failure(format!("读不了 dist：{err}")))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = file_label(&path);
        if !name.starts_with(&dashed) && !name.starts_with(&dotted) {
            continue;
        }
        if name.ends_with(".whl") || name.ends_with(".tar.gz") || name.ends_with(".zip") {
            files.push(path);
        }
    }
    if files.is_empty() {
        return Err(FcmdError::precondition(format!(
            "dist/ 里没有 {version} 的产物：先跑 release --ci wheel / sdist / binary"
        )));
    }
    files.sort();
    Ok(files)
}
