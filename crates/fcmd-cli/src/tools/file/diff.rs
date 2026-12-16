//! `fcmd diff`：文本文件 unified diff 与目录差异比较。
//!
//! 文件比较使用 Myers 行差分，只把行尾统一成 `\n` 再比较；二进制文件（前 1024 字节
//! 含 NUL）拒绝比较。目录比较只列差异，不递归符号链接目录。

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::Serialize;

use crate::tools::fnmatch::glob_match;

pub const NAME: &str = "diff";

const BINARY_SNIFF: usize = 1024;

#[derive(Debug, Args)]
pub struct DiffArgs {
    #[command(subcommand)]
    pub command: DiffCommand,
}

#[derive(Debug, Subcommand)]
pub enum DiffCommand {
    /// 比较两个文本文件
    File(FileArgs),
    /// 比较两个目录
    Dir(DirArgs),
}

#[derive(Debug, Args)]
pub struct FileArgs {
    /// 待比较文件
    pub file1: PathBuf,
    /// 待比较文件
    pub file2: PathBuf,
    /// 上下文行数
    #[arg(long, default_value_t = 3)]
    pub context: usize,
}

#[derive(Debug, Args)]
pub struct DirArgs {
    /// 待比较目录
    pub dir1: PathBuf,
    /// 待比较目录
    pub dir2: PathBuf,
    /// 文件名 glob 模式
    #[arg(long, default_value = "*")]
    pub pattern: String,
    /// 不递归比较子目录
    #[arg(long = "no-recursive")]
    pub no_recursive: bool,
}

#[derive(Debug, Serialize)]
struct FileReport {
    equal: bool,
    diff: String,
    added: usize,
    removed: usize,
    hunks: usize,
}

#[derive(Debug, Serialize)]
struct DirReport {
    equal: bool,
    only_left: Vec<String>,
    only_right: Vec<String>,
    different: Vec<String>,
    errors: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Equal { old: usize, new: usize },
    Delete { old: usize },
    Insert { new: usize },
}

pub fn run(ctx: &Ctx, args: &DiffArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    match &args.command {
        DiffCommand::File(args) => run_file(&printer, args, ctx.color),
        DiffCommand::Dir(args) => run_dir(&printer, args),
    }
}

fn run_file(printer: &Printer, args: &FileArgs, color: bool) -> ToolResult {
    let old = read_text_file(&args.file1)?;
    let new = read_text_file(&args.file2)?;
    let ops = diff_ops(&old, &new);
    let diff = unified_diff(&args.file1, &args.file2, &old, &new, &ops, args.context);
    let added = ops
        .iter()
        .filter(|op| matches!(op, Op::Insert { .. }))
        .count();
    let removed = ops
        .iter()
        .filter(|op| matches!(op, Op::Delete { .. }))
        .count();
    let hunks = hunk_ranges(&ops, args.context).len();
    let report = FileReport {
        equal: diff.is_empty(),
        diff,
        added,
        removed,
        hunks,
    };

    if printer.is_json() {
        printer.data(&report);
        return Ok(());
    }
    if report.equal {
        printer.line("文件内容相同");
        return Ok(());
    }
    let rendered = if color {
        colorize_diff(&report.diff)
    } else {
        report.diff
    };
    printer.block(&rendered);
    Ok(())
}

fn run_dir(printer: &Printer, args: &DirArgs) -> ToolResult {
    if !args.dir1.is_dir() {
        return Err(FcmdError::data(format!(
            "目录不存在: {}",
            args.dir1.display()
        )));
    }
    if !args.dir2.is_dir() {
        return Err(FcmdError::data(format!(
            "目录不存在: {}",
            args.dir2.display()
        )));
    }

    let recursive = !args.no_recursive;
    let left = collect_files(&args.dir1, &args.pattern, recursive)?;
    let right = collect_files(&args.dir2, &args.pattern, recursive)?;
    let only_left: Vec<String> = left.difference(&right).cloned().collect();
    let only_right: Vec<String> = right.difference(&left).cloned().collect();
    let common: Vec<String> = left.intersection(&right).cloned().collect();

    let mut different = Vec::new();
    let mut errors = Vec::new();
    for rel in common {
        match compare_files(&args.dir1.join(&rel), &args.dir2.join(&rel)) {
            Ok(true) => {}
            Ok(false) => different.push(rel),
            Err(()) => errors.push(rel),
        }
    }

    let report = DirReport {
        equal: only_left.is_empty()
            && only_right.is_empty()
            && different.is_empty()
            && errors.is_empty(),
        only_left,
        only_right,
        different,
        errors,
    };
    if printer.is_json() {
        printer.data(&report);
        return Ok(());
    }
    printer.block(&format_directory(&report, &args.dir1, &args.dir2));
    Ok(())
}

fn read_text_file(path: &Path) -> Result<Vec<String>, FcmdError> {
    if !path.exists() {
        return Err(FcmdError::data(format!("文件不存在: {}", path.display())));
    }
    if !path.is_file() {
        return Err(FcmdError::data(format!("不是普通文件: {}", path.display())));
    }
    let bytes = fs::read(path)
        .map_err(|err| FcmdError::failure(format!("无法读取 {}：{err}", path.display())))?;
    if bytes.iter().take(BINARY_SNIFF).any(|byte| *byte == 0) {
        return Err(FcmdError::data(format!(
            "二进制文件不支持比较: {}",
            path.display()
        )));
    }
    let text = String::from_utf8_lossy(&bytes);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    Ok(split_lines(&normalize_newlines(text)))
}

fn normalize_newlines(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(ch);
        }
    }
    out
}

fn split_lines(text: &str) -> Vec<String> {
    text.split_inclusive('\n')
        .map(ToString::to_string)
        .collect()
}

fn diff_ops(old: &[String], new: &[String]) -> Vec<Op> {
    if old.is_empty() {
        return (0..new.len()).map(|new| Op::Insert { new }).collect();
    }
    if new.is_empty() {
        return (0..old.len()).map(|old| Op::Delete { old }).collect();
    }

    let n = old.len() as isize;
    let m = new.len() as isize;
    let max = (n + m) as usize;
    let offset = max as isize;
    let mut v = vec![0_isize; max * 2 + 1];
    let mut trace: Vec<Vec<isize>> = Vec::new();

    'search: for d in 0..=max {
        trace.push(v.clone());
        let d = d as isize;
        for k in (-d..=d).step_by(2) {
            let index = (k + offset) as usize;
            let mut x = if k == -d || (k != d && v[index - 1] < v[index + 1]) {
                v[index + 1]
            } else {
                v[index - 1] + 1
            };
            let mut y = x - k;
            while x < n && y < m && old[x as usize] == new[y as usize] {
                x += 1;
                y += 1;
            }
            v[index] = x;
            if x >= n && y >= m {
                break 'search;
            }
        }
    }

    let mut x = n;
    let mut y = m;
    let mut ops = Vec::new();
    for d in (0..trace.len()).rev() {
        let d = d as isize;
        let vd = &trace[d as usize];
        let k = x - y;
        let index = (k + offset) as usize;
        let prev_k = if k == -d || (k != d && vd[index - 1] < vd[index + 1]) {
            k + 1
        } else {
            k - 1
        };
        let prev_x = vd[(prev_k + offset) as usize];
        let prev_y = prev_x - prev_k;
        while x > prev_x && y > prev_y {
            x -= 1;
            y -= 1;
            ops.push(Op::Equal {
                old: x as usize,
                new: y as usize,
            });
        }
        if d > 0 {
            if x == prev_x {
                y -= 1;
                ops.push(Op::Insert { new: y as usize });
            } else {
                x -= 1;
                ops.push(Op::Delete { old: x as usize });
            }
        }
    }
    ops.reverse();
    normalize_ops(ops)
}

/// 一段连续的非相等操作按 unified diff 习惯排成「先删后增」。
fn normalize_ops(ops: Vec<Op>) -> Vec<Op> {
    let mut out = Vec::with_capacity(ops.len());
    let mut index = 0;
    while index < ops.len() {
        if matches!(ops[index], Op::Equal { .. }) {
            out.push(ops[index]);
            index += 1;
            continue;
        }
        let mut deletes = Vec::new();
        let mut inserts = Vec::new();
        while index < ops.len() && !matches!(ops[index], Op::Equal { .. }) {
            match ops[index] {
                Op::Delete { .. } => deletes.push(ops[index]),
                Op::Insert { .. } => inserts.push(ops[index]),
                Op::Equal { .. } => unreachable!(),
            }
            index += 1;
        }
        out.extend(deletes);
        out.extend(inserts);
    }
    out
}

fn hunk_ranges(ops: &[Op], context: usize) -> Vec<(usize, usize)> {
    let mut changes: Vec<(usize, usize)> = Vec::new();
    let mut index = 0;
    while index < ops.len() {
        if matches!(ops[index], Op::Equal { .. }) {
            index += 1;
            continue;
        }
        let start = index;
        while index < ops.len() && !matches!(ops[index], Op::Equal { .. }) {
            index += 1;
        }
        if let Some((_, last_end)) = changes.last_mut()
            && start <= last_end.saturating_add(context.saturating_mul(2))
        {
            *last_end = index;
            continue;
        }
        changes.push((start, index));
    }

    changes
        .into_iter()
        .map(|(start, end)| {
            (
                start.saturating_sub(context),
                end.saturating_add(context).min(ops.len()),
            )
        })
        .collect()
}

fn unified_diff(
    old_path: &Path,
    new_path: &Path,
    old: &[String],
    new: &[String],
    ops: &[Op],
    context: usize,
) -> String {
    if old == new {
        return String::new();
    }
    let hunks = hunk_ranges(ops, context);
    if hunks.is_empty() {
        return String::new();
    }

    let mut out = String::new();
    out.push_str(&format!(
        "--- {}\n+++ {}\n",
        old_path.display(),
        new_path.display()
    ));
    for (start, end) in hunks {
        let mut old_before = 0;
        let mut new_before = 0;
        for op in &ops[..start] {
            match *op {
                Op::Equal { .. } | Op::Delete { .. } => old_before += 1,
                Op::Insert { .. } => {}
            }
            match *op {
                Op::Equal { .. } | Op::Insert { .. } => new_before += 1,
                Op::Delete { .. } => {}
            }
        }
        let mut old_count = 0;
        let mut new_count = 0;
        for op in &ops[start..end] {
            match *op {
                Op::Equal { .. } => {
                    old_count += 1;
                    new_count += 1;
                }
                Op::Delete { .. } => old_count += 1,
                Op::Insert { .. } => new_count += 1,
            }
        }
        out.push_str(&format!(
            "@@ -{} +{} @@\n",
            range_text(old_before, old_count),
            range_text(new_before, new_count)
        ));
        for op in &ops[start..end] {
            match *op {
                Op::Equal { old: index, .. } => push_diff_line(&mut out, ' ', &old[index]),
                Op::Delete { old: index } => push_diff_line(&mut out, '-', &old[index]),
                Op::Insert { new: index } => push_diff_line(&mut out, '+', &new[index]),
            }
        }
    }
    out
}

fn range_text(before: usize, count: usize) -> String {
    match count {
        0 => format!("{before},0"),
        1 => format!("{}", before + 1),
        _ => format!("{},{}", before + 1, count),
    }
}

fn push_diff_line(out: &mut String, prefix: char, line: &str) {
    out.push(prefix);
    out.push_str(line);
    if !line.ends_with('\n') {
        out.push('\n');
        out.push_str("\\ No newline at end of file\n");
    }
}

fn colorize_diff(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 64);
    for line in text.split_inclusive('\n') {
        if line.starts_with("---") || line.starts_with("+++") {
            out.push_str(line);
        } else if line.starts_with("@@") {
            out.push_str("\x1b[36m");
            out.push_str(line);
            out.push_str("\x1b[0m");
        } else if line.starts_with('-') {
            out.push_str("\x1b[31m");
            out.push_str(line);
            out.push_str("\x1b[0m");
        } else if line.starts_with('+') {
            out.push_str("\x1b[32m");
            out.push_str(line);
            out.push_str("\x1b[0m");
        } else {
            out.push_str(line);
        }
    }
    out
}

fn collect_files(
    root: &Path,
    pattern: &str,
    recursive: bool,
) -> Result<BTreeSet<String>, FcmdError> {
    let mut files = BTreeSet::new();
    walk_dir(root, root, pattern, recursive, &mut files)?;
    Ok(files)
}

fn walk_dir(
    root: &Path,
    dir: &Path,
    pattern: &str,
    recursive: bool,
    files: &mut BTreeSet<String>,
) -> Result<(), FcmdError> {
    let entries = fs::read_dir(dir)
        .map_err(|err| FcmdError::failure(format!("无法读取目录 {}：{err}", dir.display())))?;
    for entry in entries {
        let entry = entry
            .map_err(|err| FcmdError::failure(format!("无法读取目录 {}：{err}", dir.display())))?;
        let path = entry.path();
        let file_type = entry.file_type().map_err(|err| {
            FcmdError::failure(format!("无法读取 {} 的类型：{err}", path.display()))
        })?;
        if file_type.is_dir() {
            if recursive {
                walk_dir(root, &path, pattern, recursive, files)?;
            }
        } else if file_type.is_file() {
            add_file(root, &path, pattern, files);
        } else if file_type.is_symlink()
            && let Ok(metadata) = fs::metadata(&path)
            && metadata.is_file()
        {
            // 只跟随文件符号链接；目录符号链接跳过，避免环路。
            add_file(root, &path, pattern, files);
        }
    }
    Ok(())
}

fn add_file(root: &Path, path: &Path, pattern: &str, files: &mut BTreeSet<String>) {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return;
    };
    if !glob_match(pattern, name, true) {
        return;
    }
    if let Ok(relative) = path.strip_prefix(root) {
        files.insert(relative.to_string_lossy().replace('\\', "/"));
    }
}

fn compare_files(left: &Path, right: &Path) -> Result<bool, ()> {
    let left_bytes = fs::read(left).map_err(|_| ())?;
    let right_bytes = fs::read(right).map_err(|_| ())?;
    Ok(left_bytes == right_bytes)
}

fn format_directory(result: &DirReport, dir1: &Path, dir2: &Path) -> String {
    let mut lines = Vec::new();
    if !result.only_left.is_empty() {
        lines.push(format!("仅在 {}:", dir1.display()));
        lines.extend(result.only_left.iter().map(|name| format!("  {name}")));
    }
    if !result.only_right.is_empty() {
        lines.push(format!("仅在 {}:", dir2.display()));
        lines.extend(result.only_right.iter().map(|name| format!("  {name}")));
    }
    if !result.different.is_empty() {
        lines.push("内容不同:".to_string());
        lines.extend(result.different.iter().map(|name| format!("  {name}")));
    }
    if !result.errors.is_empty() {
        lines.push("无法比较:".to_string());
        lines.extend(result.errors.iter().map(|name| format!("  {name}")));
    }
    if lines.is_empty() {
        "目录内容相同".to_string()
    } else {
        format!("{}\n", lines.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn lines(text: &str) -> Vec<String> {
        split_lines(&normalize_newlines(text))
    }

    fn temp_dir(name: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "fcmd-diff-{}-{name}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn identical_files_have_no_ops() {
        let old = lines("a\nb\n");
        let new = lines("a\nb\n");
        assert!(
            diff_ops(&old, &new)
                .iter()
                .all(|op| matches!(op, Op::Equal { .. }))
        );
        assert!(
            unified_diff(
                Path::new("a"),
                Path::new("b"),
                &old,
                &new,
                &diff_ops(&old, &new),
                3
            )
            .is_empty()
        );
    }

    #[test]
    fn replacement_is_delete_then_insert() {
        let old = lines("a\nb\nc\n");
        let new = lines("a\nx\nc\n");
        let ops = diff_ops(&old, &new);
        let kinds: Vec<&str> = ops
            .iter()
            .map(|op| match op {
                Op::Equal { .. } => "=",
                Op::Delete { .. } => "-",
                Op::Insert { .. } => "+",
            })
            .collect();
        assert_eq!(kinds, ["=", "-", "+", "="]);
        let diff = unified_diff(
            Path::new("old.txt"),
            Path::new("new.txt"),
            &old,
            &new,
            &ops,
            3,
        );
        assert!(diff.contains("--- old.txt"));
        assert!(diff.contains("-b"));
        assert!(diff.contains("+x"));
    }

    #[test]
    fn context_zero_uses_single_line_range() {
        let old = lines("1\n2\n3\n4\n5\n");
        let new = lines("1\n2\nX\n4\n5\n");
        let ops = diff_ops(&old, &new);
        let diff = unified_diff(Path::new("a"), Path::new("b"), &old, &new, &ops, 0);
        assert!(diff.contains("@@ -3 +3 @@"), "{diff}");
    }

    #[test]
    fn insertion_and_deletion_are_counted() {
        let old = lines("a\nb\n");
        let new = lines("a\nx\nb\ny\n");
        let ops = diff_ops(&old, &new);
        let added = ops
            .iter()
            .filter(|op| matches!(op, Op::Insert { .. }))
            .count();
        let removed = ops
            .iter()
            .filter(|op| matches!(op, Op::Delete { .. }))
            .count();
        assert_eq!((added, removed), (2, 0));
    }

    #[test]
    fn binary_file_is_rejected() {
        let dir = temp_dir("binary");
        let file = dir.join("a.dat");
        fs::write(&file, b"a\0b").unwrap();
        assert!(read_text_file(&file).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn directory_report_lists_differences() {
        let dir = temp_dir("dirs");
        let left = dir.join("left");
        let right = dir.join("right");
        fs::create_dir_all(&left).unwrap();
        fs::create_dir_all(&right).unwrap();
        fs::write(left.join("only.txt"), "x").unwrap();
        fs::write(left.join("same.txt"), "same").unwrap();
        fs::write(right.join("same.txt"), "same").unwrap();
        fs::write(left.join("diff.txt"), "old").unwrap();
        fs::write(right.join("diff.txt"), "new").unwrap();

        let left_files = collect_files(&left, "*", true).unwrap();
        let right_files = collect_files(&right, "*", true).unwrap();
        assert!(left_files.contains("only.txt"));
        assert!(!left_files.contains("missing"));
        assert!(right_files.contains("same.txt"));
        assert!(compare_files(&left.join("same.txt"), &right.join("same.txt")).unwrap());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pattern_filters_files() {
        let dir = temp_dir("pattern");
        fs::write(dir.join("a.py"), "x").unwrap();
        fs::write(dir.join("b.txt"), "x").unwrap();
        let files = collect_files(&dir, "*.py", false).unwrap();
        assert!(files.contains("a.py"));
        assert!(!files.contains("b.txt"));
        let _ = fs::remove_dir_all(&dir);
    }
}
