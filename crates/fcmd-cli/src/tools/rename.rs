//! `fcmd rename`：批量重命名文件名主干，支持正则替换、插入与大小写转换。
//!
//! 只改主干，保留最后一个扩展名；默认执行，`--dry-run`（别名 `--preview`）只打印计划。
//! 目标已存在、不是普通文件、新名称为空或含路径分隔符时跳过，不会覆盖文件。
//! 实际执行采用两阶段改名：先把所有源文件移到临时名，再落到目标名，
//! 这样交换两个文件名时也不会互相踩踏；任一步失败会尽力回滚。

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand, ValueEnum};
use fcmd_core::paths::machine_path;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use regex_lite::Regex;
use serde_json::json;

pub const NAME: &str = "rename";

#[derive(Debug, Args)]
pub struct RenameArgs {
    #[command(subcommand)]
    pub command: RenameCommand,
}

#[derive(Debug, Subcommand)]
pub enum RenameCommand {
    /// 用正则替换文件名主干
    Replace {
        /// 正则表达式
        pattern: String,
        /// 替换字符串；`$1` / `$name` 引用捕获组
        replacement: String,
        /// 待重命名的文件
        #[arg(value_name = "FILE", num_args = 1..)]
        files: Vec<PathBuf>,
        #[command(flatten)]
        preview: PreviewArgs,
    },
    /// 在文件名主干指定位置插入文本
    Insert {
        /// 待插入文本
        text: String,
        /// 待重命名的文件
        #[arg(value_name = "FILE", num_args = 1..)]
        files: Vec<PathBuf>,
        /// 插入位置（0 开头；负数从末尾计算；超出范围自动截断）
        #[arg(long, default_value_t = 0)]
        position: i64,
        #[command(flatten)]
        preview: PreviewArgs,
    },
    /// 转换文件名主干大小写
    Case {
        /// 转换模式：lower / upper / title
        mode: CaseMode,
        /// 待重命名的文件
        #[arg(value_name = "FILE", num_args = 1..)]
        files: Vec<PathBuf>,
        #[command(flatten)]
        preview: PreviewArgs,
    },
}

/// 三个子命令共用的预览开关：主名 `--dry-run`，`--preview` 只作兼容别名
/// （[ADR 0019](../../../../docs/adr/0019-dry-run-apply-convention.md) D6）。
#[derive(Debug, Clone, Copy, Args)]
pub struct PreviewArgs {
    /// 只打印计划，不实际改名
    #[arg(long, visible_alias = "preview")]
    pub dry_run: bool,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum CaseMode {
    Lower,
    Upper,
    Title,
}

#[derive(Debug)]
struct Op {
    source: PathBuf,
    target: PathBuf,
    outcome: usize,
}

#[derive(Debug)]
struct Outcome {
    from: PathBuf,
    to: Option<PathBuf>,
    status: &'static str,
    detail: Option<String>,
}

type Compute<'a> = Box<dyn Fn(&Path) -> Result<String, FcmdError> + 'a>;

struct Job<'a> {
    action: &'a str,
    files: &'a [PathBuf],
    preview: bool,
    compute: Compute<'a>,
}

pub fn run(ctx: &Ctx, args: &RenameArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let job = match &args.command {
        RenameCommand::Replace {
            pattern,
            replacement,
            files,
            preview,
        } => {
            let regex = Regex::new(pattern)
                .map_err(|err| FcmdError::data(format!("无效的正则表达式 {pattern:?}: {err}")))?;
            let replacement = crate::tools::replacement::normalize(replacement);
            Job {
                action: "replace",
                files,
                preview: preview.dry_run,
                compute: Box::new(move |path| {
                    let stem = stem_of(path);
                    Ok(regex.replace_all(&stem, replacement.as_str()).to_string())
                }),
            }
        }
        RenameCommand::Insert {
            text,
            files,
            position,
            preview,
        } => {
            let text = text.clone();
            let position = *position;
            Job {
                action: "insert",
                files,
                preview: preview.dry_run,
                compute: Box::new(move |path| Ok(insert_text(&stem_of(path), &text, position))),
            }
        }
        RenameCommand::Case {
            mode,
            files,
            preview,
        } => {
            let mode = *mode;
            Job {
                action: "case",
                files,
                preview: preview.dry_run,
                compute: Box::new(move |path| Ok(change_case(&stem_of(path), mode))),
            }
        }
    };

    let (mut outcomes, ops) = build_outcomes(job.files, job.preview, job.compute.as_ref())?;
    if !job.preview && !ops.is_empty() {
        apply_ops(&ops, &mut outcomes);
    }

    emit(&printer, job.action, job.preview, &outcomes);
    Ok(())
}

fn stem_of(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn insert_text(stem: &str, text: &str, position: i64) -> String {
    let chars: Vec<char> = stem.chars().collect();
    let index = if position < 0 {
        let len = chars.len() as i64;
        len.saturating_add(position).max(0) as usize
    } else {
        position.min(chars.len() as i64) as usize
    };
    let mut result: String = chars[..index].iter().collect();
    result.push_str(text);
    result.extend(chars[index..].iter());
    result
}

fn change_case(stem: &str, mode: CaseMode) -> String {
    match mode {
        CaseMode::Lower => stem.to_lowercase(),
        CaseMode::Upper => stem.to_uppercase(),
        CaseMode::Title => {
            let mut result = String::new();
            let mut boundary = true;
            for ch in stem.chars() {
                if ch.is_alphabetic() {
                    if boundary {
                        result.extend(ch.to_uppercase());
                    } else {
                        result.extend(ch.to_lowercase());
                    }
                    boundary = false;
                } else {
                    result.push(ch);
                    boundary = true;
                }
            }
            result
        }
    }
}

fn build_outcomes(
    files: &[PathBuf],
    preview: bool,
    compute: &dyn Fn(&Path) -> Result<String, FcmdError>,
) -> Result<(Vec<Outcome>, Vec<Op>), FcmdError> {
    let mut outcomes = Vec::new();
    let mut ops = Vec::new();
    let mut seen_sources = HashSet::new();
    let mut seen_targets = HashSet::new();
    let sources: HashSet<PathBuf> = files.iter().map(|file| canonical_key(file)).collect();

    for file in files {
        let source_key = canonical_key(file);
        if !seen_sources.insert(source_key) {
            outcomes.push(Outcome {
                from: file.clone(),
                to: None,
                status: "skipped",
                detail: Some("重复文件".to_string()),
            });
            continue;
        }
        if !file.exists() {
            outcomes.push(Outcome {
                from: file.clone(),
                to: None,
                status: "missing",
                detail: None,
            });
            continue;
        }
        if !file.is_file() {
            outcomes.push(Outcome {
                from: file.clone(),
                to: None,
                status: "skipped",
                detail: Some("不是普通文件".to_string()),
            });
            continue;
        }

        let old_stem = stem_of(file);
        let new_stem = compute(file)?;
        if new_stem == old_stem {
            continue;
        }
        if new_stem.is_empty() {
            outcomes.push(Outcome {
                from: file.clone(),
                to: None,
                status: "skipped",
                detail: Some("新名称为空".to_string()),
            });
            continue;
        }
        if new_stem == "." || new_stem == ".." {
            outcomes.push(Outcome {
                from: file.clone(),
                to: None,
                status: "skipped",
                detail: Some("新名称无效".to_string()),
            });
            continue;
        }
        if new_stem.contains('/') || new_stem.contains('\\') {
            outcomes.push(Outcome {
                from: file.clone(),
                to: None,
                status: "skipped",
                detail: Some("新名称包含路径分隔符".to_string()),
            });
            continue;
        }

        let suffix = file
            .extension()
            .map(|value| value.to_string_lossy().into_owned());
        let target_name = match suffix {
            Some(suffix) => format!("{new_stem}.{suffix}"),
            None => new_stem,
        };
        let target = file.with_file_name(target_name);
        let target_key = canonical_key(&target);
        if target.exists() && !same_file(file, &target) && !sources.contains(&target_key) {
            outcomes.push(Outcome {
                from: file.clone(),
                to: Some(target),
                status: "skipped",
                detail: Some("目标已存在".to_string()),
            });
            continue;
        }
        if !seen_targets.insert(target_key) {
            outcomes.push(Outcome {
                from: file.clone(),
                to: Some(target),
                status: "skipped",
                detail: Some("目标名称重复".to_string()),
            });
            continue;
        }

        let outcome = outcomes.len();
        outcomes.push(Outcome {
            from: file.clone(),
            to: Some(target.clone()),
            status: if preview { "preview" } else { "pending" },
            detail: None,
        });
        if !preview {
            ops.push(Op {
                source: file.clone(),
                target,
                outcome,
            });
        }
    }

    Ok((outcomes, ops))
}

fn apply_ops(ops: &[Op], outcomes: &mut [Outcome]) {
    let mut temps = Vec::with_capacity(ops.len());
    for (index, op) in ops.iter().enumerate() {
        let Some(temp) = temporary_path(&op.source, index) else {
            outcomes[op.outcome].status = "failed";
            outcomes[op.outcome].detail = Some("无法生成临时文件名".to_string());
            rollback(ops, &temps, 0);
            finish_aborted(ops, outcomes);
            return;
        };
        if let Err(err) = fs::rename(&op.source, &temp) {
            outcomes[op.outcome].status = "failed";
            outcomes[op.outcome].detail = Some(format!("移动到临时名失败：{err}"));
            rollback(ops, &temps, 0);
            finish_aborted(ops, outcomes);
            return;
        }
        temps.push(temp);
    }

    for (index, op) in ops.iter().enumerate() {
        if let Err(err) = fs::rename(&temps[index], &op.target) {
            outcomes[op.outcome].status = "failed";
            outcomes[op.outcome].detail = Some(format!("落盘失败：{err}"));
            rollback(ops, &temps, index);
            finish_aborted(ops, outcomes);
            return;
        }
        outcomes[op.outcome].status = "renamed";
    }
}

fn rollback(ops: &[Op], temps: &[PathBuf], finalized: usize) {
    for index in (0..finalized).rev() {
        if temps[index].exists() {
            continue;
        }
        let _ = fs::rename(&ops[index].target, &temps[index]);
    }
    for (op, temp) in ops.iter().zip(temps).rev() {
        if temp.exists() {
            let _ = fs::rename(temp, &op.source);
        }
    }
}

fn finish_aborted(ops: &[Op], outcomes: &mut [Outcome]) {
    for op in ops {
        let outcome = &mut outcomes[op.outcome];
        if outcome.status == "pending" || outcome.status == "renamed" {
            outcome.status = "skipped";
            outcome.detail = Some("批次中止，已回滚".to_string());
        }
    }
}

fn temporary_path(source: &Path, index: usize) -> Option<PathBuf> {
    let parent = source.parent().unwrap_or_else(|| Path::new("."));
    for attempt in 0..1000 {
        let candidate = parent.join(format!(
            ".fcmd-rename-{}-{index}-{attempt}",
            std::process::id()
        ));
        if !candidate.exists() {
            return Some(candidate);
        }
    }
    None
}

fn same_file(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    match (fs::canonicalize(left), fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

fn canonical_key(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn emit(printer: &Printer, action: &str, preview: bool, outcomes: &[Outcome]) {
    let renamed = outcomes
        .iter()
        .filter(|item| item.status == "renamed")
        .count();
    let skipped = outcomes
        .iter()
        .filter(|item| item.status == "skipped")
        .count();
    let missing = outcomes
        .iter()
        .filter(|item| item.status == "missing")
        .count();
    let failed = outcomes
        .iter()
        .filter(|item| item.status == "failed")
        .count();

    if printer.is_json() {
        let changes: Vec<serde_json::Value> = outcomes
            .iter()
            .map(|item| {
                json!({
                    "from": machine_path(&item.from),
                    "to": item.to.as_ref().map(|path| machine_path(path)),
                    "status": item.status,
                    "detail": item.detail,
                })
            })
            .collect();
        printer.data(&json!({
            "action": action,
            "preview": preview,
            "changes": changes,
            "renamed": renamed,
            "skipped": skipped,
            "missing": missing,
            "failed": failed,
        }));
        return;
    }

    for item in outcomes {
        match item.status {
            "missing" => printer.line(format!("文件不存在: {}", item.from.display())),
            "skipped" => printer.line(format!(
                "跳过（{}）: {} -> {}",
                item.detail.as_deref().unwrap_or("未说明"),
                item.from.display(),
                item.to
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_else(|| "-".to_string())
            )),
            "preview" => printer.line(format!(
                "[预览] {} -> {}",
                item.from.display(),
                item.to
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_else(|| "-".to_string())
            )),
            "renamed" => printer.line(format!(
                "重命名: {} -> {}",
                item.from.display(),
                item.to
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_else(|| "-".to_string())
            )),
            "failed" => printer.line(format!(
                "重命名失败: {}（{}）",
                item.from.display(),
                item.detail.as_deref().unwrap_or("未说明")
            )),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_clamps_position() {
        assert_eq!(insert_text("abcd", "X", 0), "Xabcd");
        assert_eq!(insert_text("abcd", "X", 99), "abcdX");
        assert_eq!(insert_text("abcd", "X", -1), "abcXd");
        assert_eq!(insert_text("abcd", "X", -99), "Xabcd");
        assert_eq!(insert_text("abcd", "X", i64::MIN), "Xabcd");
        assert_eq!(insert_text("abcd", "X", i64::MAX), "abcdX");
    }

    #[test]
    fn case_modes_cover_lower_upper_title() {
        assert_eq!(change_case("Hello World", CaseMode::Lower), "hello world");
        assert_eq!(change_case("Hello World", CaseMode::Upper), "HELLO WORLD");
        assert_eq!(change_case("hello world", CaseMode::Title), "Hello World");
        assert_eq!(change_case("v1beta", CaseMode::Title), "V1Beta");
    }

    #[test]
    fn replace_preserves_last_extension() {
        let path = Path::new("a.tar.gz");
        assert_eq!(stem_of(path), "a.tar");
        assert_eq!(path.extension().unwrap(), "gz");
    }

    #[test]
    fn preview_plan_has_no_ops_and_keeps_files() {
        let dir = std::env::temp_dir().join(format!("fcmd-rename-plan-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("alpha.txt");
        fs::write(&file, "a").unwrap();

        // `--dry-run` 与 `--preview` 都只把 preview 传成 true，计划必须一致且不产生 op。
        let compute = |path: &Path| Ok(format!("{}-x", stem_of(path)));
        let (outcomes, ops) = build_outcomes(std::slice::from_ref(&file), true, &compute).unwrap();

        assert!(ops.is_empty(), "预览不应产生改名操作");
        assert_eq!(outcomes.len(), 1);
        assert_eq!(outcomes[0].status, "preview");
        assert_eq!(outcomes[0].to, Some(dir.join("alpha-x.txt")));
        assert!(file.exists(), "预览不得动文件");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn temporary_path_is_unique_and_hidden() {
        let source = std::env::temp_dir().join("fcmd-rename-test.txt");
        let path = temporary_path(&source, 0).unwrap();
        assert!(
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(".fcmd-rename-")
        );
        assert!(!path.exists());
    }

    #[test]
    fn apply_ops_handles_swap() {
        let dir = std::env::temp_dir().join(format!("fcmd-rename-swap-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let left = dir.join("left.txt");
        let right = dir.join("right.txt");
        fs::write(&left, "L").unwrap();
        fs::write(&right, "R").unwrap();

        let mut outcomes = vec![
            Outcome {
                from: left.clone(),
                to: Some(right.clone()),
                status: "pending",
                detail: None,
            },
            Outcome {
                from: right.clone(),
                to: Some(left.clone()),
                status: "pending",
                detail: None,
            },
        ];
        let ops = vec![
            Op {
                source: left.clone(),
                target: right.clone(),
                outcome: 0,
            },
            Op {
                source: right.clone(),
                target: left.clone(),
                outcome: 1,
            },
        ];
        apply_ops(&ops, &mut outcomes);
        assert_eq!(fs::read_to_string(&left).unwrap(), "R");
        assert_eq!(fs::read_to_string(&right).unwrap(), "L");
        assert_eq!(outcomes[0].status, "renamed");
        assert_eq!(outcomes[1].status, "renamed");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_ops_rolls_back_when_later_target_fails() {
        let dir = std::env::temp_dir().join(format!("fcmd-rename-fail-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let first = dir.join("first.txt");
        let second = dir.join("second.txt");
        fs::write(&first, "1").unwrap();
        fs::write(&second, "2").unwrap();
        let good_target = dir.join("good.txt");
        let bad_target = dir.join("missing-parent").join("bad.txt");

        let mut outcomes = vec![
            Outcome {
                from: first.clone(),
                to: Some(good_target.clone()),
                status: "pending",
                detail: None,
            },
            Outcome {
                from: second.clone(),
                to: Some(bad_target.clone()),
                status: "pending",
                detail: None,
            },
        ];
        let ops = vec![
            Op {
                source: first.clone(),
                target: good_target.clone(),
                outcome: 0,
            },
            Op {
                source: second.clone(),
                target: bad_target,
                outcome: 1,
            },
        ];
        apply_ops(&ops, &mut outcomes);
        assert_eq!(fs::read_to_string(&first).unwrap(), "1");
        assert_eq!(fs::read_to_string(&second).unwrap(), "2");
        assert!(!good_target.exists());
        assert_eq!(outcomes[0].status, "skipped");
        assert_eq!(outcomes[1].status, "failed");
        let _ = fs::remove_dir_all(&dir);
    }
}
