//! `fcmd search`：按文件名或内容递归搜索目录。
//!
//! 文件名搜索使用 fnmatch 语法（`*` / `?` / `[abc]` / `[!abc]`），内容搜索使用
//! 正则。默认跳过 `.git`、`node_modules`、`dist` 等目录，以及 `*.egg-info`；
//! 不递归进入符号链接目录，避免环路。

use std::fs;
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use regex_lite::Regex;
use serde_json::json;

pub const NAME: &str = "search";

const MAX_LINES_PER_FILE: usize = 100_000;
const IGNORED_DIRS: &[&str] = &[
    ".git",
    "__pycache__",
    ".venv",
    ".idea",
    ".vscode",
    "node_modules",
    "dist",
    "build",
    ".pytest_cache",
    ".tox",
    ".mypy_cache",
    ".ruff_cache",
    ".pyrefly_cache",
];

#[derive(Debug, Args)]
pub struct SearchArgs {
    #[command(subcommand)]
    pub command: SearchCommand,
}

#[derive(Debug, Subcommand)]
pub enum SearchCommand {
    /// 按文件名 glob 搜索
    Name(NameArgs),
    /// 按内容正则搜索
    Content(ContentArgs),
}

#[derive(Debug, Args)]
pub struct NameArgs {
    /// 搜索根目录
    pub directory: PathBuf,
    /// 文件名 glob 模式（如 *.py）
    pub pattern: String,
    /// 同时返回匹配的目录
    #[arg(long)]
    pub include_dirs: bool,
    /// 最多返回多少条（0 表示不限）
    #[arg(long, default_value_t = 0)]
    pub limit: usize,
    /// 只输出匹配总数
    #[arg(long)]
    pub count: bool,
    /// 区分大小写（默认 Windows 不区分，其他平台区分）
    #[arg(long)]
    pub case_sensitive: bool,
}

#[derive(Debug, Args)]
pub struct ContentArgs {
    /// 搜索根目录
    pub directory: PathBuf,
    /// 内容正则
    pub pattern: String,
    /// 限定扩展名（如 .py；也接受 py）
    #[arg(long)]
    pub extension: Option<String>,
    /// 最多返回多少条（0 表示不限）
    #[arg(long, default_value_t = 0)]
    pub limit: usize,
    /// 只输出匹配总数
    #[arg(long)]
    pub count: bool,
}

#[derive(Debug)]
struct Hit {
    path: PathBuf,
    line: usize,
    text: String,
}

pub fn run(ctx: &Ctx, args: &SearchArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    match &args.command {
        SearchCommand::Name(args) => run_name(&printer, args),
        SearchCommand::Content(args) => run_content(&printer, args),
    }
}

fn run_name(printer: &Printer, args: &NameArgs) -> ToolResult {
    ensure_directory(&args.directory)?;
    let case_sensitive = args.case_sensitive || !cfg!(windows);
    let mut matches = Vec::new();
    walk(&args.directory, &mut |path, is_dir| {
        if is_dir && !args.include_dirs {
            return;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if glob_match(&args.pattern, &name, case_sensitive) {
            matches.push(path.to_path_buf());
        }
    });
    matches.sort_by_key(|path| path_key(path));

    let total = matches.len();
    let shown = take_limit(&matches, args.limit);
    if printer.is_json() {
        if args.count {
            printer.data(&json!({ "action": "name", "total": total }));
            return Ok(());
        }
        let paths: Vec<String> = shown.iter().map(|path| path_key(path)).collect();
        printer.data(&json!({
            "action": "name",
            "matches": paths,
            "total": total,
            "returned": shown.len(),
            "truncated": shown.len() < total,
        }));
        return Ok(());
    }

    if args.count {
        printer.line(total.to_string());
        return Ok(());
    }
    if matches.is_empty() {
        printer.line("（无匹配）");
        return Ok(());
    }
    for path in shown {
        printer.line(path_key(path));
    }
    if shown.len() < total {
        printer.line(format!("（共 {total} 条，已显示前 {} 条）", shown.len()));
    }
    Ok(())
}

fn run_content(printer: &Printer, args: &ContentArgs) -> ToolResult {
    ensure_directory(&args.directory)?;
    let regex = Regex::new(&args.pattern)
        .map_err(|err| FcmdError::data(format!("正则表达式错误: {err}")))?;
    let extension = args
        .extension
        .as_deref()
        .map(normalize_extension)
        .filter(|value| !value.is_empty());

    let mut hits = Vec::new();
    walk(&args.directory, &mut |path, is_dir| {
        if is_dir || !path.is_file() {
            return;
        }
        if let Some(extension) = &extension
            && path
                .extension()
                .map(|value| value.to_string_lossy())
                .as_deref()
                != Some(extension.as_str())
        {
            return;
        }
        let Some(lines) = read_text_lines(path) else {
            return;
        };
        for (index, line) in lines.iter().enumerate() {
            if regex.is_match(line) {
                hits.push(Hit {
                    path: path.to_path_buf(),
                    line: index + 1,
                    text: line.clone(),
                });
            }
        }
    });
    hits.sort_by_key(|hit| path_key(&hit.path));

    let total = hits.len();
    let shown = take_limit(&hits, args.limit);
    if printer.is_json() {
        if args.count {
            printer.data(&json!({ "action": "content", "total": total }));
            return Ok(());
        }
        let matches: Vec<serde_json::Value> = shown
            .iter()
            .map(|hit| {
                json!({
                    "path": path_key(&hit.path),
                    "line": hit.line,
                    "text": hit.text,
                })
            })
            .collect();
        printer.data(&json!({
            "action": "content",
            "matches": matches,
            "total": total,
            "returned": shown.len(),
            "truncated": shown.len() < total,
        }));
        return Ok(());
    }

    if args.count {
        printer.line(total.to_string());
        return Ok(());
    }
    if hits.is_empty() {
        printer.line("（无匹配）");
        return Ok(());
    }
    for hit in shown {
        printer.line(format!("{}:{}:{}", path_key(&hit.path), hit.line, hit.text));
    }
    if shown.len() < total {
        printer.line(format!("（共 {total} 条，已显示前 {} 条）", shown.len()));
    }
    Ok(())
}

fn ensure_directory(directory: &Path) -> Result<(), FcmdError> {
    match fs::metadata(directory) {
        Ok(metadata) if metadata.is_dir() => Ok(()),
        Ok(_) => Err(FcmdError::data(format!(
            "不是目录: {}",
            directory.display()
        ))),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Err(FcmdError::data(format!(
            "目录不存在: {}",
            directory.display()
        ))),
        Err(err) => Err(FcmdError::failure(format!(
            "无法访问 {}：{err}",
            directory.display()
        ))),
    }
}

/// 深度优先遍历；不进入符号链接目录，读取失败的子树直接跳过。
fn walk(root: &Path, visit: &mut impl FnMut(&Path, bool)) {
    if path_is_ignored(root) {
        return;
    }
    let mut stack = vec![root.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            let metadata = fs::metadata(&path).ok();
            let is_dir = metadata.as_ref().is_some_and(|value| value.is_dir());
            let is_file = metadata.as_ref().is_some_and(|value| value.is_file());
            let is_symlink = file_type.is_symlink();
            let name = entry.file_name();
            let name = name.to_string_lossy();

            if is_dir {
                if ignored_dir(&name) {
                    continue;
                }
                visit(&path, true);
                if !is_symlink {
                    stack.push(path);
                }
            } else if is_file {
                visit(&path, false);
            }
        }
    }
}

fn path_is_ignored(path: &Path) -> bool {
    path.components()
        .any(|component| component.as_os_str().to_str().is_some_and(ignored_dir))
}

fn ignored_dir(name: &str) -> bool {
    let name = name.trim_end_matches(['/', '\\']);
    IGNORED_DIRS.contains(&name) || name.ends_with(".egg-info")
}

fn read_text_lines(path: &Path) -> Option<Vec<String>> {
    let bytes = fs::read(path).ok()?;
    if bytes.iter().take(8192).any(|byte| *byte == 0) {
        return None;
    }
    let text = String::from_utf8_lossy(&bytes);
    Some(
        text.lines()
            .take(MAX_LINES_PER_FILE)
            .map(str::to_string)
            .collect(),
    )
}

fn normalize_extension(extension: &str) -> String {
    extension.trim().trim_start_matches('.').to_string()
}

fn take_limit<T>(items: &[T], limit: usize) -> &[T] {
    if limit == 0 {
        items
    } else {
        &items[..items.len().min(limit)]
    }
}

fn path_key(path: &Path) -> String {
    let text = path.display().to_string();
    text.strip_prefix("./")
        .or_else(|| text.strip_prefix(".\\"))
        .unwrap_or(&text)
        .to_string()
}

/// fnmatch 风格的文件名匹配：`*`、`?`、`[abc]`、`[!abc]`。
fn glob_match(pattern: &str, name: &str, case_sensitive: bool) -> bool {
    let pattern: Vec<char> = if case_sensitive {
        pattern.chars().collect()
    } else {
        pattern.to_lowercase().chars().collect()
    };
    let name: Vec<char> = if case_sensitive {
        name.chars().collect()
    } else {
        name.to_lowercase().chars().collect()
    };
    glob_from(&pattern, &name)
}

fn glob_from(pattern: &[char], name: &[char]) -> bool {
    if pattern.is_empty() {
        return name.is_empty();
    }
    match pattern[0] {
        '*' => {
            let mut rest = &pattern[1..];
            while rest.first() == Some(&'*') {
                rest = &rest[1..];
            }
            (0..=name.len()).any(|index| glob_from(rest, &name[index..]))
        }
        '?' => !name.is_empty() && glob_from(&pattern[1..], &name[1..]),
        '[' => match match_class(pattern, name.first().copied()) {
            Some((matched, consumed)) => {
                matched && !name.is_empty() && glob_from(&pattern[consumed..], &name[1..])
            }
            None => !name.is_empty() && name[0] == '[' && glob_from(&pattern[1..], &name[1..]),
        },
        literal => !name.is_empty() && name[0] == literal && glob_from(&pattern[1..], &name[1..]),
    }
}

fn match_class(pattern: &[char], target: Option<char>) -> Option<(bool, usize)> {
    let target = target?;
    let mut index = 1;
    let negate = matches!(pattern.get(index), Some('!') | Some('^'));
    if negate {
        index += 1;
    }
    let mut matched = false;
    let mut first = true;
    while index < pattern.len() {
        if pattern[index] == ']' && !first {
            return Some((matched != negate, index + 1));
        }
        first = false;
        if index + 2 < pattern.len() && pattern[index + 1] == '-' && pattern[index + 2] != ']' {
            let start = pattern[index];
            let end = pattern[index + 2];
            if start <= target && target <= end {
                matched = true;
            }
            index += 3;
        } else {
            if pattern[index] == target {
                matched = true;
            }
            index += 1;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob_handles_star_and_question() {
        assert!(glob_match("*.py", "a.py", true));
        assert!(!glob_match("*.py", "a.pyc", true));
        assert!(glob_match("a?c", "abc", true));
        assert!(glob_match("*.PY", "a.py", false));
    }

    #[test]
    fn glob_handles_character_classes() {
        assert!(glob_match("[ab].txt", "a.txt", true));
        assert!(!glob_match("[!ab].txt", "a.txt", true));
        assert!(glob_match("[a-c].txt", "b.txt", true));
    }

    #[test]
    fn extension_accepts_both_spellings() {
        assert_eq!(normalize_extension("py"), "py");
        assert_eq!(normalize_extension(".py"), "py");
        assert_eq!(normalize_extension(""), "");
    }

    #[test]
    fn ignored_dirs_cover_egg_info_and_common_caches() {
        assert!(ignored_dir(".git"));
        assert!(ignored_dir("fcmd.egg-info"));
        assert!(!ignored_dir("src"));
    }

    #[test]
    fn read_text_lines_skips_binary() {
        let dir = std::env::temp_dir().join(format!("fcmd-search-{}", std::process::id()));
        let file = dir.join("bin.dat");
        fs::create_dir_all(&dir).unwrap();
        fs::write(&file, b"a\0b").unwrap();
        assert!(read_text_lines(&file).is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn content_regex_matches_unicode_literal() {
        let regex = Regex::new("中文").unwrap();
        assert!(regex.is_match("这里中文"));
    }
}
