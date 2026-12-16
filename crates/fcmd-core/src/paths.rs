//! 机器可读输出里的路径文本（ADR 0027）。
//!
//! 只做展示层格式化：分隔符统一成 `/`，相对路径去掉前导 `./`；不改大小写，
//! 不做词法归一化，也不碰文件系统。文本模式仍由各工具按平台习惯显示。

use std::path::Path;

/// 把路径格式化为 `--json` 等机器输出使用的字符串。
///
/// - Windows 盘符保留为 `C:/...`，UNC 保留为 `//server/share/...`
/// - 相对路径去掉前导 `./`（`./` 单独出现时归一为 `.`）
/// - 不做大小写折叠与 `..` 折叠
pub fn machine_path(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    strip_leading_dot_slash(&text).to_string()
}

fn strip_leading_dot_slash(text: &str) -> &str {
    let mut current = text;
    while let Some(rest) = current.strip_prefix("./") {
        if rest.is_empty() {
            return ".";
        }
        current = rest;
    }
    current
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_drive_and_separators_become_forward_slash() {
        assert_eq!(
            machine_path(Path::new(r"C:\Dev\fcmd\docs\adr")),
            "C:/Dev/fcmd/docs/adr"
        );
    }

    #[test]
    fn unc_prefix_is_preserved() {
        assert_eq!(
            machine_path(Path::new(r"\\server\share\dir\file.txt")),
            "//server/share/dir/file.txt"
        );
    }

    #[test]
    fn relative_paths_drop_leading_dot_slash() {
        assert_eq!(machine_path(Path::new(r".\src\main.rs")), "src/main.rs");
        assert_eq!(machine_path(Path::new("./docs/adr")), "docs/adr");
        assert_eq!(machine_path(Path::new("././a/b")), "a/b");
        assert_eq!(machine_path(Path::new("./")), ".");
        assert_eq!(machine_path(Path::new(".")), ".");
    }

    #[test]
    fn posix_absolute_path_is_unchanged() {
        assert_eq!(machine_path(Path::new("/usr/local/bin")), "/usr/local/bin");
    }

    #[test]
    fn case_and_parent_segments_are_not_rewritten() {
        assert_eq!(
            machine_path(Path::new(r"C:\Users\Zhou\File.TXT")),
            "C:/Users/Zhou/File.TXT"
        );
        assert_eq!(machine_path(Path::new(r"C:\a\..\b")), "C:/a/../b");
        assert_eq!(machine_path(Path::new("a/../b")), "a/../b");
    }

    #[test]
    fn empty_and_stdin_markers_pass_through() {
        assert_eq!(machine_path(Path::new("")), "");
        assert_eq!(machine_path(Path::new("-")), "-");
    }

    #[test]
    fn machine_path_is_idempotent() {
        let samples = [
            r"C:\Dev\fcmd",
            r".\src\main.rs",
            "//server/share/x",
            "./a/b",
            "a/../b",
            ".",
        ];
        for sample in samples {
            let once = machine_path(Path::new(sample));
            assert_eq!(machine_path(Path::new(&once)), once, "样本：{sample}");
        }
    }
}
