//! 版本标记：`.git/fcmd-release` 的读写，让 `--apply` 重跑沿用同一版本。

use super::*;

pub(super) fn marker_path(root: &Path) -> Option<PathBuf> {
    let git = root.join(".git");
    if git.is_dir() {
        Some(git.join(MARKER))
    } else {
        None
    }
}

pub(super) fn read_marker(root: &Path) -> Option<Version> {
    let path = marker_path(root)?;
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| Version::parse(text.trim()))
}

pub(super) fn write_marker(root: &Path, version: &Version) -> Result<(), FcmdError> {
    let Some(path) = marker_path(root) else {
        return Ok(());
    };
    fcmd_core::fsutil::write_atomic(&path, format!("{version}\n").as_bytes()).map_err(|err| {
        let message = format!("写不了版本标记：{err}");
        if err.is_symlink_precondition() {
            FcmdError::precondition(message).with_hint("检查目标路径的符号链接后重试")
        } else {
            FcmdError::failure(message)
        }
    })
}

pub(super) fn clear_marker(root: &Path) {
    if let Some(path) = marker_path(root) {
        let _ = std::fs::remove_file(path);
    }
}
