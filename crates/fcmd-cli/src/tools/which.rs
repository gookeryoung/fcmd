//! `fcmd which`：跨平台查找可执行命令路径。
//!
//! 语义对齐 Python `shutil.which`：命令带路径分隔符时直接检查该路径，
//! 否则按 `PATH` 顺序查找；Windows 还会按 `PATHEXT` 尝试常见扩展名。
//! `missing` 只表示没找到，不改变退出码——一次查询多个命令时仍返回 0，
//! 脚本按 JSON 里的 `missing` 判断即可。

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use clap::Args;
use fcmd_core::paths::machine_path;
use fcmd_core::{Ctx, Printer, ToolResult};
use serde::Serialize;

pub const NAME: &str = "which";

#[derive(Debug, Args)]
pub struct WhichArgs {
    /// 要查找的命令名称；可以一次传多个
    #[arg(value_name = "COMMAND", num_args = 1..)]
    pub commands: Vec<String>,
}

#[derive(Debug, Serialize)]
struct Entry {
    name: String,
    path: Option<String>,
}

#[derive(Debug, Serialize)]
struct Report {
    commands: Vec<Entry>,
    missing: Vec<String>,
}

pub fn run(ctx: &Ctx, args: &WhichArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let mut entries = Vec::with_capacity(args.commands.len());
    let mut missing = Vec::new();

    for name in &args.commands {
        let found = find_command(name);
        if found.is_none() {
            missing.push(name.clone());
        }
        entries.push(Entry {
            name: name.clone(),
            path: found.map(|path| path.display().to_string()),
        });
    }

    if printer.is_json() {
        let commands = entries
            .iter()
            .map(|entry| Entry {
                name: entry.name.clone(),
                path: entry
                    .path
                    .as_deref()
                    .map(|path| machine_path(Path::new(path))),
            })
            .collect();
        printer.data(&Report { commands, missing });
        return Ok(());
    }

    for entry in entries {
        match entry.path {
            Some(path) => printer.line(format!("{} -> {path}", entry.name)),
            None => printer.line(format!("{} -> 未找到", entry.name)),
        }
    }
    Ok(())
}

fn find_command(name: &str) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }

    let names = candidate_names(name);
    let has_separator = name.chars().any(std::path::is_separator);

    if has_separator {
        for candidate in names {
            let path = PathBuf::from(candidate);
            if is_executable(&path) {
                return Some(path);
            }
        }
        return None;
    }

    let path = env::var_os("PATH")?;
    for dir in env::split_paths(&path) {
        for candidate in &names {
            let path = dir.join(candidate);
            if is_executable(&path) {
                return Some(path);
            }
        }
    }
    None
}

/// Windows 无扩展名时按 `PATHEXT` 依次尝试；其他平台只看原名。
fn candidate_names(name: &str) -> Vec<String> {
    // 只有 Windows 分支会追加候选名；非 Windows 下不持有可变的 `names`，
    // 否则 `-D unused-mut`（Linux CI）会报错。
    #[cfg(windows)]
    {
        if Path::new(name).extension().is_none() {
            let pathext = env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string());
            let mut names = vec![name.to_string()];
            for ext in pathext.split(';') {
                let ext = ext.trim();
                if !ext.is_empty() {
                    names.push(format!("{name}{ext}"));
                }
            }
            return names;
        }
    }

    vec![name.to_string()]
}

fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }

    #[cfg(not(unix))]
    {
        metadata.is_file()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_command_returns_none() {
        assert!(find_command("fcmd-definitely-missing-command").is_none());
    }

    #[test]
    fn path_with_separator_is_checked_directly() {
        let candidate = env::current_exe().expect("当前测试可执行文件");
        assert!(find_command(&candidate.display().to_string()).is_some());
    }

    #[test]
    fn empty_name_is_not_found() {
        assert!(find_command("").is_none());
    }

    #[cfg(windows)]
    #[test]
    fn windows_candidates_include_pathext() {
        let names = candidate_names("fcmd-no-ext");
        assert!(
            names
                .iter()
                .any(|name| name.to_lowercase().ends_with(".exe"))
        );
    }
}
