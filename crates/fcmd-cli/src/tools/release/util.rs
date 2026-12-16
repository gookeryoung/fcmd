//! 发版流程共用的小工具：命令探测 / 执行与文件收集。

use super::*;

pub(super) fn command_available(name: &str) -> bool {
    if common::find_command(name).is_none() {
        return false;
    }
    Command::new(name)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
        || Command::new(name)
            .arg("-v")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
}

pub(super) fn run_checked(
    root: &Path,
    command: &mut Command,
    label: &str,
) -> Result<ProcessOutput, FcmdError> {
    run_checked_with_timeout(root, command, label, DEFAULT_TIMEOUT)
}

pub(super) fn run_checked_with_timeout(
    root: &Path,
    command: &mut Command,
    label: &str,
    timeout: Duration,
) -> Result<ProcessOutput, FcmdError> {
    let output = output_with_timeout(command.current_dir(root), timeout)
        .map_err(|err| FcmdError::precondition(format!("无法执行 {label}：{err}")))?;
    if output.success() {
        return Ok(output);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let text = if stderr.trim().is_empty() {
        stdout.trim().to_string()
    } else {
        stderr.trim().to_string()
    };
    let tail = text
        .lines()
        .rev()
        .take(8)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join("\n");
    let reason = if output.timed_out {
        format!("{label} 超时（{}s）", timeout.as_secs())
    } else {
        format!("{label} 失败（退出码 {}）", output.code.unwrap_or(-1))
    };
    Err(FcmdError::failure(format!("{reason}\n{tail}")))
}

pub(super) fn files_with_ext(dir: &Path, ext: &str) -> Result<Vec<PathBuf>, FcmdError> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)
        .map_err(|err| FcmdError::failure(format!("读不了 {}：{err}", dir.display())))?
    {
        let entry = entry.map_err(|err| FcmdError::failure(format!("读不了目录：{err}")))?;
        let path = entry.path();
        if path.is_file() && file_label(&path).ends_with(&format!(".{ext}")) {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

pub(super) fn remove_by_ext(dir: &Path, ext: &str) -> Result<(), FcmdError> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)
        .map_err(|err| FcmdError::failure(format!("读不了 {}：{err}", dir.display())))?
    {
        let entry = entry.map_err(|err| FcmdError::failure(format!("读不了目录：{err}")))?;
        let path = entry.path();
        if path.is_file() && file_label(&path).ends_with(&format!(".{ext}")) {
            fs::remove_file(&path)
                .map_err(|err| FcmdError::failure(format!("删不掉 {}：{err}", path.display())))?;
        }
    }
    Ok(())
}

/// 按文件名尾部删文件：用于清掉同一目标三元组的旧版本归档，
/// 与压缩格式绑定的 `remove_by_ext` 互补（`.tar.gz` 同时是 sdist 的后缀）。
pub(super) fn remove_files_ending_with(dir: &Path, suffix: &str) -> Result<(), FcmdError> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)
        .map_err(|err| FcmdError::failure(format!("读不了 {}：{err}", dir.display())))?
    {
        let entry = entry.map_err(|err| FcmdError::failure(format!("读不了目录：{err}")))?;
        let path = entry.path();
        if path.is_file() && file_label(&path).ends_with(suffix) {
            fs::remove_file(&path)
                .map_err(|err| FcmdError::failure(format!("删不掉 {}：{err}", path.display())))?;
        }
    }
    Ok(())
}

pub(super) fn copy_file(from: &Path, to: &Path) -> Result<(), FcmdError> {
    fs::copy(from, to)
        .map(|_| ())
        .map_err(|err| FcmdError::failure(format!("复制 {} 失败：{err}", from.display())))
}

pub(super) fn file_label(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string())
}

pub(super) fn powershell_path(path: &Path) -> String {
    path.to_string_lossy().replace('\'', "''")
}
