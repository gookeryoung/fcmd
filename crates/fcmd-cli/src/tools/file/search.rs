//! `fcmd search`：按文件名或内容递归搜索目录。
//!
//! 文件名搜索使用 fnmatch 语法（`*` / `?` / `[abc]` / `[!abc]`），内容搜索使用
//! 正则。默认跳过 `.git`、`node_modules`、`dist` 等目录，以及 `*.egg-info`；
//! 不递归进入符号链接目录，避免环路。

use std::fs;
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use fcmd_core::paths::machine_path;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use regex_lite::RegexBuilder;
use serde_json::json;

use crate::tools::fnmatch::glob_match;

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
    /// 搜索根目录或单个文件
    pub directory: PathBuf,
    /// 内容正则
    pub pattern: String,
    /// 限定扩展名（如 .py；也接受 py）
    #[arg(long)]
    pub extension: Option<String>,
    /// 只搜索文件名（含路径时按相对路径）匹配该 glob 的文件
    #[arg(long, value_name = "GLOB")]
    pub glob: Option<String>,
    /// 排除文件名或任一路径分量匹配该 glob 的文件（可重复）
    #[arg(long, value_name = "GLOB")]
    pub exclude: Vec<String>,
    /// 正则与 glob 都忽略大小写
    #[arg(long)]
    pub ignore_case: bool,
    /// 只列出包含匹配的文件（每个文件一条）
    #[arg(long, conflicts_with = "context")]
    pub files_only: bool,
    /// 每处匹配带前后各 N 行上下文
    #[arg(
        short = 'C',
        long = "context",
        value_name = "N",
        default_value_t = 0,
        conflicts_with = "files_only"
    )]
    pub context: usize,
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
    before: Vec<String>,
    after: Vec<String>,
}

#[derive(Debug, Default)]
struct ContentStats {
    scanned: usize,
    skipped: usize,
}

pub fn run(ctx: &Ctx, args: &SearchArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    match &args.command {
        SearchCommand::Name(args) => run_name(&printer, args),
        SearchCommand::Content(args) => run_content(&printer, args),
    }
}

fn run_name(printer: &Printer, args: &NameArgs) -> ToolResult {
    let single_file = ensure_input(&args.directory)?;
    let case_sensitive = args.case_sensitive || !cfg!(windows);
    let mut matches = Vec::new();
    walk_target(&args.directory, single_file, &mut |path, is_dir| {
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
    let single_file = ensure_input(&args.directory)?;
    let mut builder = RegexBuilder::new(&args.pattern);
    builder.case_insensitive(args.ignore_case);
    let regex = builder.build().map_err(|err| {
        FcmdError::data(format!("正则表达式错误: {err}"))
            .with_code("search.invalid-regex")
            .with_hint("检查正则语法并转义元字符后重试")
    })?;
    let extension = args
        .extension
        .as_deref()
        .map(normalize_extension)
        .filter(|value| !value.is_empty());
    let case_sensitive = !args.ignore_case;

    let mut hits = Vec::new();
    let mut matched_files: Vec<PathBuf> = Vec::new();
    let mut stats = ContentStats::default();
    walk_target(&args.directory, single_file, &mut |path, is_dir| {
        if is_dir || !path.is_file() {
            return;
        }
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let relative = if single_file {
            name.clone()
        } else {
            relative_posix(&args.directory, path)
        };
        if let Some(extension) = &extension
            && path
                .extension()
                .map(|value| value.to_string_lossy())
                .as_deref()
                != Some(extension.as_str())
        {
            return;
        }
        if let Some(pattern) = &args.glob
            && !includes_glob(pattern, &name, &relative, case_sensitive)
        {
            return;
        }
        if args
            .exclude
            .iter()
            .any(|pattern| excludes_glob(pattern, &name, &relative, case_sensitive))
        {
            return;
        }
        let Some(lines) = read_text_lines(path) else {
            stats.skipped += 1;
            return;
        };
        stats.scanned += 1;
        for (index, line) in lines.iter().enumerate() {
            if regex.is_match(line) {
                if args.files_only {
                    matched_files.push(path.to_path_buf());
                    break;
                }
                let before_start = index.saturating_sub(args.context);
                let before = if args.context > 0 {
                    lines[before_start..index].to_vec()
                } else {
                    Vec::new()
                };
                let after_end = (index + 1 + args.context).min(lines.len());
                let after = if args.context > 0 {
                    lines[index + 1..after_end].to_vec()
                } else {
                    Vec::new()
                };
                hits.push(Hit {
                    path: path.to_path_buf(),
                    line: index + 1,
                    text: line.clone(),
                    before,
                    after,
                });
            }
        }
    });
    hits.sort_by_key(|hit| path_key(&hit.path));
    matched_files.sort_by_key(|path| path_key(path));

    if args.files_only {
        let total = matched_files.len();
        let shown = take_limit(&matched_files, args.limit);
        if printer.is_json() {
            if args.count {
                printer.data(&json!({
                    "action": "content",
                    "files_only": true,
                    "total": total,
                    "scanned": stats.scanned,
                    "skipped": stats.skipped,
                }));
                return Ok(());
            }
            let paths: Vec<String> = shown.iter().map(|path| path_key(path)).collect();
            printer.data(&json!({
                "action": "content",
                "files_only": true,
                "matches": paths,
                "total": total,
                "returned": shown.len(),
                "truncated": shown.len() < total,
                "scanned": stats.scanned,
                "skipped": stats.skipped,
            }));
            return Ok(());
        }
        if args.count {
            printer.line(total.to_string());
            return Ok(());
        }
        if shown.is_empty() {
            printer.line("（无匹配）");
            return Ok(());
        }
        for path in shown {
            printer.line(path_key(path));
        }
        if shown.len() < total {
            printer.line(format!(
                "（共 {total} 个文件，已显示前 {} 个）",
                shown.len()
            ));
        }
        return Ok(());
    }

    let total = hits.len();
    let shown = take_limit(&hits, args.limit);
    if printer.is_json() {
        if args.count {
            printer.data(&json!({
                "action": "content",
                "total": total,
                "scanned": stats.scanned,
                "skipped": stats.skipped,
            }));
            return Ok(());
        }
        let matches: Vec<serde_json::Value> = shown
            .iter()
            .map(|hit| {
                let mut value = json!({
                    "path": path_key(&hit.path),
                    "line": hit.line,
                    "text": hit.text,
                });
                if args.context > 0 {
                    value["before"] = json!(hit.before);
                    value["after"] = json!(hit.after);
                }
                value
            })
            .collect();
        printer.data(&json!({
            "action": "content",
            "matches": matches,
            "total": total,
            "returned": shown.len(),
            "truncated": shown.len() < total,
            "scanned": stats.scanned,
            "skipped": stats.skipped,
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
        let path = path_key(&hit.path);
        for (offset, text) in hit.before.iter().enumerate() {
            let line = hit.line - hit.before.len() + offset;
            printer.line(format!("{path}-{line}-{text}"));
        }
        printer.line(format!("{path}:{}:{}", hit.line, hit.text));
        for (offset, text) in hit.after.iter().enumerate() {
            printer.line(format!("{path}-{}-{text}", hit.line + 1 + offset));
        }
    }
    if shown.len() < total {
        printer.line(format!("（共 {total} 条，已显示前 {} 条）", shown.len()));
    }
    Ok(())
}

fn ensure_input(directory: &Path) -> Result<bool, FcmdError> {
    match fs::metadata(directory) {
        Ok(metadata) if metadata.is_dir() => Ok(false),
        Ok(metadata) if metadata.is_file() => Ok(true),
        Ok(_) => Err(
            FcmdError::data(format!("不是文件或目录: {}", directory.display()))
                .with_code("search.not-file-or-directory")
                .with_hint("把搜索目标改为普通文件或目录后重试"),
        ),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Err(FcmdError::data(format!(
            "路径不存在: {}",
            directory.display()
        ))
        .with_code("search.path-not-found")
        .with_hint("核对搜索路径是否存在后重试")),
        Err(err) => Err(FcmdError::failure(format!(
            "无法访问 {}：{err}",
            directory.display()
        ))),
    }
}

fn walk_target(root: &Path, single_file: bool, visit: &mut impl FnMut(&Path, bool)) {
    if single_file {
        visit(root, false);
    } else {
        walk(root, visit);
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
    let text = String::from_utf8(bytes).ok()?;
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

/// JSON 里的路径统一用正斜杠，Windows 与 POSIX 的消费方拿到同一种形状。
fn path_key(path: &Path) -> String {
    machine_path(path)
}

/// 相对搜索根的 POSIX 路径，供带 `/` 的 glob 与排除规则匹配。
fn relative_posix(root: &Path, path: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path);
    machine_path(rel)
}

fn includes_glob(pattern: &str, name: &str, relative: &str, case_sensitive: bool) -> bool {
    if pattern.contains(['/', '\\']) {
        let pattern = pattern.replace('\\', "/");
        glob_match(&pattern, relative, case_sensitive)
    } else {
        glob_match(pattern, name, case_sensitive)
    }
}

fn excludes_glob(pattern: &str, name: &str, relative: &str, case_sensitive: bool) -> bool {
    if pattern.contains(['/', '\\']) {
        let pattern = pattern.replace('\\', "/");
        glob_match(&pattern, relative, case_sensitive)
    } else {
        glob_match(pattern, name, case_sensitive)
            || relative
                .split('/')
                .any(|part| glob_match(pattern, part, case_sensitive))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn read_text_lines_skips_invalid_utf8() {
        let dir = std::env::temp_dir().join(format!("fcmd-search-utf8-{}", std::process::id()));
        let file = dir.join("gbk.txt");
        fs::create_dir_all(&dir).unwrap();
        fs::write(&file, b"ok\n\xFF\xFE\n").unwrap();
        assert!(read_text_lines(&file).is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn content_regex_matches_unicode_literal() {
        let regex = RegexBuilder::new("中文").build().unwrap();
        assert!(regex.is_match("这里中文"));
    }

    #[test]
    fn glob_filters_handle_names_paths_and_components() {
        assert!(includes_glob("*.rs", "main.rs", "src/main.rs", true));
        assert!(!includes_glob("*.rs", "main.py", "src/main.py", true));
        assert!(includes_glob("src/*.rs", "main.rs", "src/main.rs", true));
        assert!(!includes_glob("src/*.rs", "main.rs", "tests/main.rs", true));
        assert!(excludes_glob("vendor", "a.rs", "vendor/a.rs", true));
        assert!(excludes_glob(
            "*.min.js",
            "app.min.js",
            "web/app.min.js",
            true
        ));
        assert!(excludes_glob("web/*.js", "app.js", "web/app.js", true));
        assert!(!excludes_glob("*.min.js", "app.js", "web/app.js", true));
    }

    #[test]
    fn path_key_always_uses_forward_slashes() {
        let key = path_key(Path::new(r"src\lib\main.rs"));
        assert_eq!(key, "src/lib/main.rs");
    }

    #[test]
    fn read_text_lines_keeps_utf8_text() {
        let dir = std::env::temp_dir().join(format!("fcmd-search-text-{}", std::process::id()));
        let file = dir.join("a.txt");
        fs::create_dir_all(&dir).unwrap();
        fs::write(&file, "one\ntwo\n").unwrap();
        assert_eq!(read_text_lines(&file).unwrap(), vec!["one", "two"]);
        let _ = fs::remove_dir_all(&dir);
    }
}
