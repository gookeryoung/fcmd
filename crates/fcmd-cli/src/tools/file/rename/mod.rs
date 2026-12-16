//! `fcmd rename`：批量重命名文件名主干，支持正则替换、捕获组重排、匹配搬移、
//! 插入、大小写转换、序号追加与 JSON 规则流水线。
//!
//! 默认只改最后一个扩展名之前的主干（`rules` 规则可用 `field=ext` 单独作用于扩展名），
//! 默认执行，`--dry-run`（别名 `--preview`）只打印计划。
//! 目标已存在、不是普通文件、新名称为空或含路径分隔符时跳过，不会覆盖文件；
//! 只有本批中确定会改名的源才允许被其他项作为目标复用，冲突按不动点逐级跳过。
//! 实际执行采用两阶段改名：先把所有源文件移到临时名，再落到目标名，
//! 这样交换两个文件名时也不会互相踩踏；任一步失败会尽力回滚。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand, ValueEnum};
use fcmd_core::paths::machine_path;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use regex_lite::{Captures, Regex, RegexBuilder};
use serde_json::{Value, json};
mod ops;
mod rules;

use ops::*;
use rules::*;

#[cfg(test)]
mod tests;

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
        /// 转换模式：keep / lower / upper / title / sentence
        mode: CaseMode,
        /// 待重命名的文件
        #[arg(value_name = "FILE", num_args = 1..)]
        files: Vec<PathBuf>,
        #[command(flatten)]
        preview: PreviewArgs,
    },
    /// 按捕获组重排匹配片段；模板用 `{0}` / `{1}` / `{name}`
    Reorder {
        /// 正则表达式
        pattern: String,
        /// 重排模板；`{{` / `}}` 输出字面括号
        template: String,
        /// 待重命名的文件
        #[arg(value_name = "FILE", num_args = 1..)]
        files: Vec<PathBuf>,
        /// 只处理第 N 个匹配（1 起；0 表示全部）
        #[arg(long, default_value_t = 0)]
        occurrence: usize,
        /// 正则忽略大小写（ASCII）
        #[arg(long)]
        ignore_case: bool,
        #[command(flatten)]
        preview: PreviewArgs,
    },
    /// 把正则匹配文本搬到指定锚点
    Move {
        /// 正则表达式
        pattern: String,
        /// 待重命名的文件
        #[arg(value_name = "FILE", num_args = 1..)]
        files: Vec<PathBuf>,
        /// 落点：start / end / before / after / index
        #[arg(long, value_enum, default_value_t = Anchor::Start)]
        anchor: Anchor,
        /// before / after 锚点使用的参照文本
        #[arg(long, default_value = "")]
        anchor_text: String,
        /// index 锚点的位置（0 开头；负数从末尾计算；超出范围自动截断）
        #[arg(long, default_value_t = 0)]
        position: i64,
        /// 只搬移第 N 个匹配（1 起；0 表示全部）
        #[arg(long, default_value_t = 0)]
        occurrence: usize,
        /// 正则忽略大小写（ASCII）
        #[arg(long)]
        ignore_case: bool,
        #[command(flatten)]
        preview: PreviewArgs,
    },
    /// 按文件名排序追加或前置补零计数器
    Sequence {
        /// 待重命名的文件
        #[arg(value_name = "FILE", num_args = 1..)]
        files: Vec<PathBuf>,
        /// 计数器落点：start 前置 / end 追加
        #[arg(long, value_enum, default_value_t = SequenceAnchor::Start)]
        anchor: SequenceAnchor,
        /// 计数器与原名之间的分隔文本
        #[arg(long, default_value = "")]
        text: String,
        /// 起始值
        #[arg(long, default_value_t = 1)]
        start: i64,
        /// 步长
        #[arg(long, default_value_t = 1)]
        step: i64,
        /// 补零位数（1..=32）
        #[arg(long, default_value_t = 3, value_parser = clap::value_parser!(u32).range(1..=32))]
        digits: u32,
        #[command(flatten)]
        preview: PreviewArgs,
    },
    /// 用 JSON 规则流水线批量重命名（规则可内联或写在 `@文件`）
    Rules {
        /// 待重命名的文件
        #[arg(value_name = "FILE", num_args = 1..)]
        files: Vec<PathBuf>,
        /// 规则 JSON，或 `@规则文件.json`
        #[arg(long)]
        rules: String,
        #[command(flatten)]
        preview: PreviewArgs,
    },
}

/// 各子命令共用的预览开关：主名 `--dry-run`，`--preview` 只作兼容别名
/// （[ADR 0019](../../../../docs/adr/0019-dry-run-apply-convention.md) D6）。
#[derive(Debug, Clone, Copy, Args)]
pub struct PreviewArgs {
    /// 只打印计划，不实际改名
    #[arg(long, visible_alias = "preview")]
    pub dry_run: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CaseMode {
    Keep,
    Lower,
    Upper,
    Title,
    Sentence,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Anchor {
    Start,
    End,
    Before,
    After,
    Index,
}

impl Anchor {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "start" => Some(Self::Start),
            "end" => Some(Self::End),
            "before" => Some(Self::Before),
            "after" => Some(Self::After),
            "index" => Some(Self::Index),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::End => "end",
            Self::Before => "before",
            Self::After => "after",
            Self::Index => "index",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SequenceAnchor {
    Start,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RuleKind {
    Replace,
    Reorder,
    Move,
    Insert,
    Case,
    Sequence,
}

impl RuleKind {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "replace" => Some(Self::Replace),
            "reorder" => Some(Self::Reorder),
            "move" => Some(Self::Move),
            "insert" => Some(Self::Insert),
            "case" => Some(Self::Case),
            "sequence" => Some(Self::Sequence),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Replace => "replace",
            Self::Reorder => "reorder",
            Self::Move => "move",
            Self::Insert => "insert",
            Self::Case => "case",
            Self::Sequence => "sequence",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Stem,
    Ext,
}

#[derive(Debug)]
struct Rule {
    kind: RuleKind,
    replacement: String,
    field: Field,
    occurrence: usize,
    anchor: Anchor,
    anchor_text: String,
    position: i64,
    mode: CaseMode,
    text: String,
    start: i64,
    step: i64,
    digits: u32,
    regex: Option<Regex>,
}

#[derive(Debug)]
enum ComputedName {
    /// 新文件名主干；扩展名沿用原文件。
    Stem(String),
    /// 完整新文件名（`rules` 流水线可改扩展名）。
    Full(String),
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

struct Candidate {
    file: PathBuf,
    target: PathBuf,
    outcome: usize,
}

type Compute<'a> = Box<dyn Fn(&Path) -> Result<ComputedName, FcmdError> + 'a>;

struct Job<'a> {
    action: &'a str,
    files: Vec<PathBuf>,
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
            let regex = compile_regex(pattern, false)?;
            let replacement = crate::tools::replacement::normalize(replacement);
            Job {
                action: "replace",
                files: files.clone(),
                preview: preview.dry_run,
                compute: Box::new(move |path| {
                    let stem = stem_of(path);
                    Ok(ComputedName::Stem(
                        regex.replace_all(&stem, replacement.as_str()).to_string(),
                    ))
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
                files: files.clone(),
                preview: preview.dry_run,
                compute: Box::new(move |path| {
                    Ok(ComputedName::Stem(insert_text(
                        &stem_of(path),
                        &text,
                        position,
                    )))
                }),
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
                files: files.clone(),
                preview: preview.dry_run,
                compute: Box::new(move |path| {
                    Ok(ComputedName::Stem(change_case(&stem_of(path), mode)))
                }),
            }
        }
        RenameCommand::Reorder {
            pattern,
            template,
            files,
            occurrence,
            ignore_case,
            preview,
        } => {
            let regex = compile_regex(pattern, *ignore_case)?;
            validate_reorder_template(&regex, template).map_err(|message| {
                FcmdError::data(message)
                    .with_code("rename.invalid-template")
                    .with_hint("模板占位符用 {0} / {1} / {name}，字面括号写成 {{ 与 }}")
            })?;
            let template = template.clone();
            let occurrence = *occurrence;
            Job {
                action: "reorder",
                files: files.clone(),
                preview: preview.dry_run,
                compute: Box::new(move |path| {
                    let stem = stem_of(path);
                    Ok(ComputedName::Stem(apply_reorder(
                        &regex, &stem, &template, occurrence,
                    )))
                }),
            }
        }
        RenameCommand::Move {
            pattern,
            files,
            anchor,
            anchor_text,
            position,
            occurrence,
            ignore_case,
            preview,
        } => {
            if matches!(anchor, Anchor::Before | Anchor::After) && anchor_text.is_empty() {
                return Err(FcmdError::data(format!(
                    "{} 锚点需要提供 --anchor-text",
                    anchor.name()
                ))
                .with_code("rename.invalid-anchor")
                .with_hint("补上 --anchor-text，或改用 --anchor start/end/index"));
            }
            let regex = compile_regex(pattern, *ignore_case)?;
            let anchor = *anchor;
            let anchor_text = anchor_text.clone();
            let position = *position;
            let occurrence = *occurrence;
            Job {
                action: "move",
                files: files.clone(),
                preview: preview.dry_run,
                compute: Box::new(move |path| {
                    let stem = stem_of(path);
                    let moved =
                        apply_move(&regex, &stem, anchor, &anchor_text, position, occurrence)?;
                    Ok(ComputedName::Stem(moved))
                }),
            }
        }
        RenameCommand::Sequence {
            files,
            anchor,
            text,
            start,
            step,
            digits,
            preview,
        } => {
            let sorted = sorted_files(files);
            let positions = sequence_positions(&sorted);
            let anchor = match anchor {
                SequenceAnchor::Start => Anchor::Start,
                SequenceAnchor::End => Anchor::End,
            };
            let text = text.clone();
            let start = *start;
            let step = *step;
            let digits = *digits;
            Job {
                action: "sequence",
                files: sorted,
                preview: preview.dry_run,
                compute: Box::new(move |path| {
                    let position = positions.get(&lookup_key(path)).copied().unwrap_or(1);
                    let stem = stem_of(path);
                    let name = sequence_name(&stem, anchor, &text, start, step, digits, position)?;
                    Ok(ComputedName::Stem(name))
                }),
            }
        }
        RenameCommand::Rules {
            files,
            rules,
            preview,
        } => {
            let rules = load_rules(rules)?;
            let sorted = sorted_files(files);
            let positions = sequence_positions(&sorted);
            Job {
                action: "rules",
                files: sorted,
                preview: preview.dry_run,
                compute: Box::new(move |path| {
                    let position = positions.get(&lookup_key(path)).copied().unwrap_or(1);
                    let name = apply_rules(path, &rules, position)?;
                    Ok(ComputedName::Full(name))
                }),
            }
        }
    };

    let (mut outcomes, ops) = build_outcomes(&job.files, job.preview, job.compute.as_ref());
    if !job.preview && !ops.is_empty() {
        apply_ops(&ops, &mut outcomes);
    }

    emit(&printer, job.action, job.preview, &outcomes);
    Ok(())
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
