//! 内置仓库画像识别：`fcmd`、`speeda` 与 `wslman` 的布局判定只维护这一份。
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

    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::Fcmd => "Cargo workspace + maturin wheel",
            Self::Speeda => "Tauri 桌面 + OCI Windows 制品",
            Self::Wslman => "Tauri 桌面 + Windows 安装包（NSIS / 便携 zip）",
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
        let dir = temp_repo("wslman");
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
    fn unknown_layout_returns_none() {
        let dir = temp_repo("unknown");
        assert_eq!(RepoProfile::detect(&dir), None);
        assert_eq!(RepoProfile::Fcmd.id(), "fcmd");
        assert_eq!(RepoProfile::Speeda.id(), "speeda");
        assert_eq!(RepoProfile::Wslman.id(), "wslman");
        assert_eq!(RepoProfile::Fcmd.title(), "Cargo workspace + maturin wheel");
        assert_eq!(
            package_name("[package]\nname = \"wslman-core\"\n"),
            Some("wslman-core".to_string())
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
