//! `fcmd which`：跨平台查找可执行命令路径。
//!
//! 语义对齐 Python `shutil.which`：命令带路径分隔符时直接检查该路径，
//! 否则按 `PATH` 顺序查找；Windows 还会按 `PATHEXT` 尝试常见扩展名。
//! `missing` 只表示没找到，不改变退出码——一次查询多个命令时仍返回 0，
//! 脚本按 JSON 里的 `missing` 判断即可。

use std::path::Path;

use clap::Args;
use fcmd_core::paths::machine_path;
use fcmd_core::{Ctx, Printer, ToolResult};
use serde::Serialize;

use crate::tools::common::find_command;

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

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    use crate::tools::common;

    #[test]
    fn missing_command_returns_none() {
        assert!(find_command("fcmd-definitely-missing-command").is_none());
    }

    #[test]
    fn path_with_separator_is_checked_directly() {
        let candidate = std::env::current_exe().expect("当前测试可执行文件");
        assert!(find_command(&candidate.display().to_string()).is_some());
    }

    #[test]
    fn empty_name_is_not_found() {
        assert!(find_command("").is_none());
    }

    #[cfg(windows)]
    #[test]
    fn windows_candidates_include_pathext() {
        let names = common::candidate_names("fcmd-no-ext");
        assert!(
            names
                .iter()
                .any(|name| name.to_lowercase().ends_with(".exe"))
        );
    }
}
