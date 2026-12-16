//! 内置仓库画像识别：`fcmd` 与 `speeda` 的布局判定只维护这一份。
//!
//! `release` 用它选版本落点与门禁，`toolchain` 用它选内置检查清单；
//! 两边只保留各自的配置内容，不再各写一份目录探测。

use std::path::Path;

/// 已知仓库布局；新增画像先在这里登记判定，再在消费方补各自的配置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RepoProfile {
    /// 本仓库：Cargo workspace + maturin wheel。
    Fcmd,
    /// Tauri 桌面 + OCI Windows 制品。
    Speeda,
}

impl RepoProfile {
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Fcmd => "fcmd",
            Self::Speeda => "speeda",
        }
    }

    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::Fcmd => "Cargo workspace + maturin wheel",
            Self::Speeda => "Tauri 桌面 + OCI Windows 制品",
        }
    }

    /// 按目录布局识别仓库画像；不认识的布局返回 `None`。
    pub(crate) fn detect(root: &Path) -> Option<Self> {
        let is_speeda = root
            .join("apps/desktop/src-tauri/tauri.conf.json")
            .is_file()
            && root.join("crates/core/Cargo.toml").is_file();
        if is_speeda {
            return Some(Self::Speeda);
        }
        let is_fcmd = root.join("crates/fcmd-core/Cargo.toml").is_file()
            && root.join("pyproject.toml").is_file();
        is_fcmd.then_some(Self::Fcmd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_repo(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("fcmd-repo-profile-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("建临时目录");
        dir
    }

    fn touch(root: &Path, rel: &str) {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("建父目录");
        }
        std::fs::write(path, "").expect("写占位文件");
    }

    #[test]
    fn detects_fcmd_layout() {
        let dir = temp_repo("fcmd");
        touch(&dir, "crates/fcmd-core/Cargo.toml");
        touch(&dir, "pyproject.toml");
        assert_eq!(RepoProfile::detect(&dir), Some(RepoProfile::Fcmd));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn detects_speeda_layout_and_prefers_it() {
        let dir = temp_repo("speeda");
        touch(&dir, "apps/desktop/src-tauri/tauri.conf.json");
        touch(&dir, "crates/core/Cargo.toml");
        touch(&dir, "crates/fcmd-core/Cargo.toml");
        touch(&dir, "pyproject.toml");
        assert_eq!(RepoProfile::detect(&dir), Some(RepoProfile::Speeda));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unknown_layout_returns_none() {
        let dir = temp_repo("unknown");
        assert_eq!(RepoProfile::detect(&dir), None);
        assert_eq!(RepoProfile::Fcmd.id(), "fcmd");
        assert_eq!(RepoProfile::Speeda.id(), "speeda");
        assert_eq!(RepoProfile::Fcmd.title(), "Cargo workspace + maturin wheel");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
