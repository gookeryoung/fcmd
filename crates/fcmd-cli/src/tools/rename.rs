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

fn compile_regex(pattern: &str, ignore_case: bool) -> Result<Regex, FcmdError> {
    let mut builder = RegexBuilder::new(pattern);
    builder.case_insensitive(ignore_case);
    builder.build().map_err(|err| {
        FcmdError::data(format!("无效的正则表达式 {pattern:?}: {err}"))
            .with_code("rename.invalid-regex")
            .with_hint("检查正则表达式语法后重试")
    })
}

fn stem_of(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn split_name(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(index) if index > 0 => (&name[..index], &name[index + 1..]),
        _ => (name, ""),
    }
}

fn insert_text(stem: &str, text: &str, position: i64) -> String {
    let chars: Vec<char> = stem.chars().collect();
    let index = char_index_to_byte(stem, clamp_position(&chars, position));
    let mut result = String::with_capacity(stem.len() + text.len());
    result.push_str(&stem[..index]);
    result.push_str(text);
    result.push_str(&stem[index..]);
    result
}

fn clamp_position(chars: &[char], position: i64) -> usize {
    if position < 0 {
        let len = chars.len() as i64;
        len.saturating_add(position).max(0) as usize
    } else {
        position.min(chars.len() as i64) as usize
    }
}

fn char_index_to_byte(text: &str, char_index: usize) -> usize {
    text.char_indices()
        .nth(char_index)
        .map(|(index, _)| index)
        .unwrap_or(text.len())
}

fn change_case(stem: &str, mode: CaseMode) -> String {
    match mode {
        CaseMode::Keep => stem.to_string(),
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
        CaseMode::Sentence => {
            let mut chars = stem.chars();
            let Some(first) = chars.next() else {
                return String::new();
            };
            let mut result: String = first.to_uppercase().collect();
            result.push_str(chars.as_str());
            result
        }
    }
}

fn parse_case_mode(value: &str) -> Option<CaseMode> {
    match value {
        "keep" => Some(CaseMode::Keep),
        "lower" => Some(CaseMode::Lower),
        "upper" => Some(CaseMode::Upper),
        "title" => Some(CaseMode::Title),
        "sentence" => Some(CaseMode::Sentence),
        _ => None,
    }
}

fn validate_reorder_template(regex: &Regex, template: &str) -> Result<(), String> {
    let chars: Vec<char> = template.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '{' && chars.get(index + 1) == Some(&'{') {
            index += 2;
            continue;
        }
        if chars[index] == '}' && chars.get(index + 1) == Some(&'}') {
            index += 2;
            continue;
        }
        if chars[index] == '}' {
            return Err(format!("重排模板位置 {} 出现多余的 }}", index + 1));
        }
        if chars[index] != '{' {
            index += 1;
            continue;
        }
        let Some(close_offset) = chars[index + 1..].iter().position(|ch| *ch == '}') else {
            return Err(format!("重排模板位置 {} 的 {{ 未闭合", index + 1));
        };
        let close = index + 1 + close_offset;
        let token: String = chars[index + 1..close].iter().collect();
        if token.is_empty() {
            return Err(format!("重排模板位置 {} 的占位符为空", index + 1));
        }
        if token.chars().all(|ch| ch.is_ascii_digit()) {
            match token.parse::<usize>() {
                Ok(group) if group < regex.captures_len() => {}
                _ => return Err(format!("重排模板引用了不存在的捕获组：{{{token}}}")),
            }
        } else {
            let known = regex.capture_names().flatten().any(|name| name == token);
            if !known {
                return Err(format!("重排模板引用了不存在的命名捕获组：{{{token}}}"));
            }
        }
        index = close + 1;
    }
    Ok(())
}

fn expand_reorder(caps: &Captures<'_>, template: &str) -> String {
    let chars: Vec<char> = template.chars().collect();
    let mut output = String::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '{' && chars.get(index + 1) == Some(&'{') {
            output.push('{');
            index += 2;
            continue;
        }
        if chars[index] == '}' && chars.get(index + 1) == Some(&'}') {
            output.push('}');
            index += 2;
            continue;
        }
        if chars[index] != '{' {
            output.push(chars[index]);
            index += 1;
            continue;
        }
        let Some(close_offset) = chars[index + 1..].iter().position(|ch| *ch == '}') else {
            break;
        };
        let close = index + 1 + close_offset;
        let token: String = chars[index + 1..close].iter().collect();
        if token.chars().all(|ch| ch.is_ascii_digit()) {
            if let Ok(group) = token.parse::<usize>()
                && let Some(found) = caps.get(group)
            {
                output.push_str(found.as_str());
            }
        } else if let Some(found) = caps.name(&token) {
            output.push_str(found.as_str());
        }
        index = close + 1;
    }
    output
}

fn apply_reorder(regex: &Regex, text: &str, template: &str, occurrence: usize) -> String {
    let mut output = String::new();
    let mut last = 0;
    let mut count = 0;
    for caps in regex.captures_iter(text) {
        let Some(whole) = caps.get(0) else {
            continue;
        };
        count += 1;
        if occurrence == 0 || count == occurrence {
            output.push_str(&text[last..whole.start()]);
            output.push_str(&expand_reorder(&caps, template));
            last = whole.end();
        }
    }
    output.push_str(&text[last..]);
    output
}

fn anchor_index(
    text: &str,
    anchor: Anchor,
    anchor_text: &str,
    position: i64,
) -> Result<usize, FcmdError> {
    match anchor {
        Anchor::Start => Ok(0),
        Anchor::End => Ok(text.len()),
        Anchor::Before | Anchor::After => {
            if anchor_text.is_empty() {
                return Err(FcmdError::data(format!(
                    "{} 锚点需要提供 anchor_text",
                    anchor.name()
                )));
            }
            let found = text
                .find(anchor_text)
                .ok_or_else(|| FcmdError::data(format!("未找到锚点文本：{anchor_text}")))?;
            if anchor == Anchor::Before {
                Ok(found)
            } else {
                Ok(found + anchor_text.len())
            }
        }
        Anchor::Index => {
            let chars: Vec<char> = text.chars().collect();
            let target = clamp_position(&chars, position);
            Ok(char_index_to_byte(text, target))
        }
    }
}

fn apply_move(
    regex: &Regex,
    text: &str,
    anchor: Anchor,
    anchor_text: &str,
    position: i64,
    occurrence: usize,
) -> Result<String, FcmdError> {
    let mut moved = String::new();
    let mut rest = String::new();
    let mut last = 0;
    let mut count = 0;
    let mut selected = false;
    for found in regex.find_iter(text) {
        count += 1;
        if occurrence == 0 || count == occurrence {
            rest.push_str(&text[last..found.start()]);
            moved.push_str(found.as_str());
            last = found.end();
            selected = true;
        }
    }
    if !selected || moved.is_empty() {
        return Ok(text.to_string());
    }
    rest.push_str(&text[last..]);
    let index = anchor_index(&rest, anchor, anchor_text, position)?;
    let mut output = String::with_capacity(rest.len() + moved.len());
    output.push_str(&rest[..index]);
    output.push_str(&moved);
    output.push_str(&rest[index..]);
    Ok(output)
}

fn apply_insert(text: &str, rule: &Rule) -> Result<String, FcmdError> {
    if rule.text.is_empty() {
        return Err(FcmdError::data("insert 规则需要提供 text"));
    }
    let index = anchor_index(text, rule.anchor, &rule.anchor_text, rule.position)?;
    let mut output = String::with_capacity(text.len() + rule.text.len());
    output.push_str(&text[..index]);
    output.push_str(&rule.text);
    output.push_str(&text[index..]);
    Ok(output)
}

fn apply_replace(text: &str, rule: &Rule) -> String {
    let regex = rule.regex.as_ref();
    let Some(regex) = regex else {
        return text.to_string();
    };
    if rule.occurrence == 0 {
        return regex
            .replace_all(text, rule.replacement.as_str())
            .into_owned();
    }
    let mut output = String::new();
    let mut last = 0;
    let mut count = 0;
    for caps in regex.captures_iter(text) {
        let Some(whole) = caps.get(0) else {
            continue;
        };
        count += 1;
        if count == rule.occurrence {
            output.push_str(&text[last..whole.start()]);
            caps.expand(&rule.replacement, &mut output);
            last = whole.end();
        }
    }
    output.push_str(&text[last..]);
    output
}

fn format_counter(value: i128, digits: u32) -> String {
    format!("{:0width$}", value, width = digits as usize)
}

fn sequence_name(
    stem: &str,
    anchor: Anchor,
    separator: &str,
    start: i64,
    step: i64,
    digits: u32,
    position: usize,
) -> Result<String, FcmdError> {
    let index = position.max(1) as i128;
    let counter = (index - 1)
        .checked_mul(step as i128)
        .and_then(|delta| (start as i128).checked_add(delta))
        .ok_or_else(|| FcmdError::data("计数器超出范围"))?;
    let token = format_counter(counter, digits);
    match anchor {
        Anchor::Start => Ok(format!("{token}{separator}{stem}")),
        Anchor::End => Ok(format!("{stem}{separator}{token}")),
        other => Err(FcmdError::data(format!(
            "sequence 锚点只能是 start 或 end，收到 {}",
            other.name()
        ))),
    }
}

fn apply_sequence(text: &str, rule: &Rule, position: usize) -> Result<String, FcmdError> {
    sequence_name(
        text,
        rule.anchor,
        &rule.text,
        rule.start,
        rule.step,
        rule.digits,
        position,
    )
}

fn apply_rule(text: &str, rule: &Rule, position: usize) -> Result<String, FcmdError> {
    match rule.kind {
        RuleKind::Replace => Ok(apply_replace(text, rule)),
        RuleKind::Reorder => {
            let regex = rule
                .regex
                .as_ref()
                .ok_or_else(|| FcmdError::data("reorder 规则缺少正则"))?;
            Ok(apply_reorder(
                regex,
                text,
                &rule.replacement,
                rule.occurrence,
            ))
        }
        RuleKind::Move => {
            let regex = rule
                .regex
                .as_ref()
                .ok_or_else(|| FcmdError::data("move 规则缺少正则"))?;
            apply_move(
                regex,
                text,
                rule.anchor,
                &rule.anchor_text,
                rule.position,
                rule.occurrence,
            )
        }
        RuleKind::Insert => apply_insert(text, rule),
        RuleKind::Case => Ok(change_case(text, rule.mode)),
        RuleKind::Sequence => apply_sequence(text, rule, position),
    }
}

fn validate_final_name(name: &str) -> Result<String, FcmdError> {
    let cleaned = name.trim();
    if cleaned.is_empty() {
        return Err(FcmdError::data("名称不能为空"));
    }
    if cleaned == "." || cleaned == ".." {
        return Err(FcmdError::data("名称不能是 . 或 .."));
    }
    if cleaned.contains('/') || cleaned.contains('\\') {
        return Err(FcmdError::data("名称不能包含路径分隔符"));
    }
    if cleaned
        .chars()
        .any(|ch| matches!(ch, '<' | '>' | ':' | '"' | '|' | '?' | '*') || ch.is_control())
    {
        return Err(FcmdError::data(
            "名称不能包含 < > : \" | ? * 等非法字符或控制字符",
        ));
    }
    let length = cleaned.chars().count();
    if length > 255 {
        return Err(FcmdError::data(format!("名称过长（{length} > 255 字符）")));
    }
    Ok(cleaned.to_string())
}

fn apply_rules(path: &Path, rules: &[Rule], position: usize) -> Result<String, FcmdError> {
    let name = name_of(path);
    let (stem_part, ext_part) = split_name(&name);
    let mut stem = stem_part.to_string();
    let mut ext = ext_part.to_string();
    for rule in rules {
        match rule.field {
            Field::Stem => stem = apply_rule(&stem, rule, position)?,
            Field::Ext => ext = apply_rule(&ext, rule, position)?,
        }
    }
    let joined = if ext.is_empty() {
        stem
    } else {
        format!("{stem}.{ext}")
    };
    validate_final_name(&joined)
}

fn rule_error(message: impl Into<String>) -> FcmdError {
    FcmdError::data(message)
        .with_code("rename.invalid-rules")
        .with_hint("用 --rules 传入 JSON 数组或 @规则文件.json")
}

fn get_string(
    map: &serde_json::Map<String, Value>,
    key: &str,
    index: usize,
) -> Result<Option<String>, FcmdError> {
    match map.get(key) {
        None => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(rule_error(format!(
            "第 {index} 条规则的 {key} 必须是字符串"
        ))),
    }
}

fn get_bool(
    map: &serde_json::Map<String, Value>,
    key: &str,
    index: usize,
) -> Result<Option<bool>, FcmdError> {
    match map.get(key) {
        None => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(rule_error(format!(
            "第 {index} 条规则的 {key} 必须是布尔值"
        ))),
    }
}

fn get_int(
    map: &serde_json::Map<String, Value>,
    key: &str,
    index: usize,
) -> Result<Option<i64>, FcmdError> {
    match map.get(key) {
        None => Ok(None),
        Some(Value::Number(number)) => match number.as_i64() {
            Some(value) => Ok(Some(value)),
            None => Err(rule_error(format!("第 {index} 条规则的 {key} 必须是整数"))),
        },
        Some(_) => Err(rule_error(format!("第 {index} 条规则的 {key} 必须是整数"))),
    }
}

fn parse_rules_json(source: &str) -> Result<Vec<Rule>, FcmdError> {
    let root: Value = serde_json::from_str(source)
        .map_err(|err| rule_error(format!("规则 JSON 解析失败：{err}")))?;
    let entries = match root {
        Value::Array(items) => items,
        Value::Object(mut map) => match map.remove("rules") {
            Some(Value::Array(items)) => items,
            Some(_) => return Err(rule_error("rules 必须是 JSON 数组")),
            None => Vec::new(),
        },
        _ => return Err(rule_error("规则必须是 JSON 数组")),
    };

    let mut rules = Vec::with_capacity(entries.len());
    for (offset, entry) in entries.into_iter().enumerate() {
        let index = offset + 1;
        let Value::Object(map) = entry else {
            return Err(rule_error(format!("第 {index} 条规则必须是 JSON 对象")));
        };
        let mut unknown: Vec<&str> = map
            .keys()
            .map(String::as_str)
            .filter(|key| !RULE_FIELDS.contains(key))
            .collect();
        unknown.sort_unstable();
        if !unknown.is_empty() {
            return Err(rule_error(format!(
                "第 {index} 条规则包含未知字段：{}",
                unknown.join(", ")
            )));
        }

        let kind_text = get_string(&map, "kind", index)?.unwrap_or_else(|| "replace".to_string());
        let Some(kind) = RuleKind::parse(&kind_text) else {
            return Err(rule_error(format!(
                "第 {index} 条规则：未知的规则类型 {kind_text:?}"
            )));
        };

        let field_text = get_string(&map, "field", index)?.unwrap_or_else(|| "stem".to_string());
        let field = match field_text.as_str() {
            "stem" => Field::Stem,
            "ext" => Field::Ext,
            _ => {
                return Err(rule_error(format!(
                    "第 {index} 条规则：未知的作用域 {field_text:?}"
                )));
            }
        };

        let occurrence_raw = get_int(&map, "occurrence", index)?.unwrap_or(0);
        if occurrence_raw < 0 {
            return Err(rule_error(format!(
                "第 {index} 条规则：occurrence 不能为负数"
            )));
        }
        let ignore_case = get_bool(&map, "ignore_case", index)?.unwrap_or(false);
        let pattern = get_string(&map, "pattern", index)?.unwrap_or_default();
        let replacement_raw = get_string(&map, "replacement", index)?.unwrap_or_default();
        let anchor_text = get_string(&map, "anchor_text", index)?.unwrap_or_default();
        let position = get_int(&map, "position", index)?.unwrap_or(0);
        let text = get_string(&map, "text", index)?.unwrap_or_default();
        let start = get_int(&map, "start", index)?.unwrap_or(1);
        let step = get_int(&map, "step", index)?.unwrap_or(1);
        let digits_raw = get_int(&map, "digits", index)?.unwrap_or(3);

        let regex = if matches!(kind, RuleKind::Replace | RuleKind::Reorder | RuleKind::Move) {
            if pattern.is_empty() {
                return Err(rule_error(format!(
                    "第 {index} 条规则：{} 规则需要正则表达式 pattern",
                    kind.name()
                )));
            }
            Some(
                compile_regex(&pattern, ignore_case)
                    .map_err(|err| rule_error(format!("第 {index} 条规则：{err}")))?,
            )
        } else {
            None
        };

        let mut anchor = Anchor::Start;
        if matches!(kind, RuleKind::Move | RuleKind::Insert | RuleKind::Sequence) {
            let anchor_raw =
                get_string(&map, "anchor", index)?.unwrap_or_else(|| "start".to_string());
            let Some(parsed) = Anchor::parse(&anchor_raw) else {
                return Err(rule_error(format!(
                    "第 {index} 条规则：未知的锚点 {anchor_raw:?}"
                )));
            };
            anchor = parsed;
        }
        if kind == RuleKind::Sequence && !matches!(anchor, Anchor::Start | Anchor::End) {
            return Err(rule_error(format!(
                "第 {index} 条规则：计数器锚点只能是 start 或 end"
            )));
        }
        if matches!(kind, RuleKind::Move | RuleKind::Insert)
            && matches!(anchor, Anchor::Before | Anchor::After)
            && anchor_text.is_empty()
        {
            return Err(rule_error(format!(
                "第 {index} 条规则：{} 锚点需要 anchor_text",
                anchor.name()
            )));
        }

        let mode = if kind == RuleKind::Case {
            let mode_text = get_string(&map, "mode", index)?.unwrap_or_else(|| "lower".to_string());
            let Some(mode) = parse_case_mode(&mode_text) else {
                return Err(rule_error(format!(
                    "第 {index} 条规则：未知的大小写模式 {mode_text:?}"
                )));
            };
            mode
        } else {
            CaseMode::Keep
        };

        if kind == RuleKind::Insert && text.is_empty() {
            return Err(rule_error(format!(
                "第 {index} 条规则：insert 规则需要插入文本 text"
            )));
        }

        let digits = if kind == RuleKind::Sequence {
            if !(1..=32).contains(&digits_raw) {
                return Err(rule_error(format!(
                    "第 {index} 条规则：计数器位数必须在 1..32 之间"
                )));
            }
            digits_raw as u32
        } else {
            3
        };

        let replacement = if kind == RuleKind::Replace {
            crate::tools::replacement::normalize(&replacement_raw)
        } else {
            replacement_raw
        };

        if kind == RuleKind::Reorder {
            let regex_ref = regex.as_ref();
            let Some(regex_ref) = regex_ref else {
                return Err(rule_error(format!(
                    "第 {index} 条规则：reorder 规则缺少正则"
                )));
            };
            validate_reorder_template(regex_ref, &replacement)
                .map_err(|message| rule_error(format!("第 {index} 条规则：{message}")))?;
        }

        rules.push(Rule {
            kind,
            replacement,
            field,
            occurrence: occurrence_raw as usize,
            anchor,
            anchor_text,
            position,
            mode,
            text,
            start,
            step,
            digits,
            regex,
        });
    }
    Ok(rules)
}

const RULE_FIELDS: &[&str] = &[
    "kind",
    "pattern",
    "replacement",
    "field",
    "ignore_case",
    "occurrence",
    "anchor",
    "anchor_text",
    "position",
    "mode",
    "text",
    "start",
    "step",
    "digits",
];

fn load_rules(text: &str) -> Result<Vec<Rule>, FcmdError> {
    if text.trim().is_empty() {
        return Err(rule_error(
            "未提供规则：请用 --rules 传入 JSON 或 @文件路径",
        ));
    }
    let source = if let Some(path_text) = text.strip_prefix('@') {
        fs::read_to_string(path_text)
            .map_err(|err| rule_error(format!("读取规则文件失败：{path_text}：{err}")))?
    } else {
        text.to_string()
    };
    parse_rules_json(&source)
}

fn sorted_files(files: &[PathBuf]) -> Vec<PathBuf> {
    let mut sorted = files.to_vec();
    sorted.sort_by_key(|path| {
        path.file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    });
    sorted
}

fn sequence_positions(files: &[PathBuf]) -> HashMap<PathBuf, usize> {
    let mut positions = HashMap::new();
    let mut next = 0usize;
    for file in files {
        if !file.is_file() {
            continue;
        }
        let key = lookup_key(file);
        positions.entry(key).or_insert_with(|| {
            next += 1;
            next
        });
    }
    positions
}

fn build_outcomes(
    files: &[PathBuf],
    preview: bool,
    compute: &dyn Fn(&Path) -> Result<ComputedName, FcmdError>,
) -> (Vec<Outcome>, Vec<Op>) {
    let mut outcomes = Vec::new();
    let mut candidates = Vec::new();
    let mut seen_sources = HashSet::new();
    let mut seen_targets = HashSet::new();

    for file in files {
        let source_key = lookup_key(file);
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

        let computed = match compute(file) {
            Ok(value) => value,
            Err(err) => {
                outcomes.push(Outcome {
                    from: file.clone(),
                    to: None,
                    status: "skipped",
                    detail: Some(err.to_string()),
                });
                continue;
            }
        };

        let target_name = match computed {
            ComputedName::Stem(new_stem) => {
                let old_stem = stem_of(file);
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
                match file
                    .extension()
                    .map(|value| value.to_string_lossy().into_owned())
                {
                    Some(suffix) => format!("{new_stem}.{suffix}"),
                    None => new_stem,
                }
            }
            ComputedName::Full(new_name) => {
                if new_name == name_of(file) {
                    continue;
                }
                if new_name.is_empty() {
                    outcomes.push(Outcome {
                        from: file.clone(),
                        to: None,
                        status: "skipped",
                        detail: Some("新名称为空".to_string()),
                    });
                    continue;
                }
                if new_name == "." || new_name == ".." {
                    outcomes.push(Outcome {
                        from: file.clone(),
                        to: None,
                        status: "skipped",
                        detail: Some("新名称无效".to_string()),
                    });
                    continue;
                }
                if new_name.contains('/') || new_name.contains('\\') {
                    outcomes.push(Outcome {
                        from: file.clone(),
                        to: None,
                        status: "skipped",
                        detail: Some("新名称包含路径分隔符".to_string()),
                    });
                    continue;
                }
                new_name
            }
        };

        let target = file.with_file_name(target_name);
        let target_key = lookup_key(&target);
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
        candidates.push(Candidate {
            file: file.clone(),
            target,
            outcome,
        });
    }

    // 冲突检测按不动点迭代：只有本批中仍处于可执行状态的源文件，才能被其他项作为目标复用。
    // 若目标被未改名 / 已跳过的源占用，占用方先跳过，依赖它的项下一轮也会跳过。
    let mut active = vec![true; candidates.len()];
    loop {
        let active_sources: HashSet<PathBuf> = candidates
            .iter()
            .enumerate()
            .filter(|(index, _)| active[*index])
            .map(|(_, candidate)| lookup_key(&candidate.file))
            .collect();
        let mut changed = false;
        for (index, candidate) in candidates.iter().enumerate() {
            if !active[index] {
                continue;
            }
            if same_file(&candidate.file, &candidate.target) {
                continue;
            }
            if fs::symlink_metadata(&candidate.target).is_ok()
                && !active_sources.contains(&lookup_key(&candidate.target))
            {
                active[index] = false;
                changed = true;
                let outcome = &mut outcomes[candidate.outcome];
                outcome.status = "skipped";
                outcome.detail = Some("目标已存在".to_string());
            }
        }
        if !changed {
            break;
        }
    }

    let mut ops = Vec::new();
    if !preview {
        for (index, candidate) in candidates.iter().enumerate() {
            if active[index] {
                ops.push(Op {
                    source: candidate.file.clone(),
                    target: candidate.target.clone(),
                    outcome: candidate.outcome,
                });
            }
        }
    }

    (outcomes, ops)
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

fn case_insensitive_platform() -> bool {
    cfg!(any(windows, target_os = "macos"))
}

fn normalize_component(name: &str) -> String {
    if case_insensitive_platform() {
        name.to_lowercase()
    } else {
        name.to_string()
    }
}

fn lookup_key(path: &Path) -> PathBuf {
    if let Ok(canonical) = fs::canonicalize(path) {
        let text = canonical.to_string_lossy();
        return PathBuf::from(normalize_component(&text));
    }
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => {
            fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf())
        }
        _ => fs::canonicalize(".").unwrap_or_default(),
    };
    let name = path
        .file_name()
        .map(|name| normalize_component(&name.to_string_lossy()))
        .unwrap_or_default();
    parent.join(name)
}

fn same_file(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    if left.exists() && right.exists() {
        return lookup_key(left) == lookup_key(right);
    }
    false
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
    fn case_modes_cover_all_modes() {
        assert_eq!(change_case("Hello World", CaseMode::Keep), "Hello World");
        assert_eq!(change_case("Hello World", CaseMode::Lower), "hello world");
        assert_eq!(change_case("Hello World", CaseMode::Upper), "HELLO WORLD");
        assert_eq!(change_case("hello world", CaseMode::Title), "Hello World");
        assert_eq!(change_case("v1beta", CaseMode::Title), "V1Beta");
        assert_eq!(change_case("helloWorld", CaseMode::Sentence), "HelloWorld");
        assert_eq!(change_case("", CaseMode::Sentence), "");
    }

    #[test]
    fn replace_preserves_last_extension() {
        let path = Path::new("a.tar.gz");
        assert_eq!(stem_of(path), "a.tar");
        assert_eq!(path.extension().unwrap(), "gz");
    }

    #[test]
    fn split_name_matches_legacy_rules() {
        assert_eq!(split_name("a.tar.gz"), ("a.tar", "gz"));
        assert_eq!(split_name(".gitignore"), (".gitignore", ""));
        assert_eq!(split_name("plain"), ("plain", ""));
        assert_eq!(split_name("trailing."), ("trailing", ""));
    }

    #[test]
    fn reorder_template_supports_named_and_numbered_groups() {
        let regex =
            Regex::new(r"^(?P<show>.+?)\.(?P<season>\d{2})x(?P<episode>\d{2})\..*$").unwrap();
        let template = "{show} - S{season}E{episode}";
        validate_reorder_template(&regex, template).unwrap();
        let result = apply_reorder(&regex, "Show.01x02.1080p.mkv", template, 0);
        assert_eq!(result, "Show - S01E02");

        let naive = Regex::new(r"^(\d{4})-(.+)$").unwrap();
        assert_eq!(
            apply_reorder(&naive, "2026-title", "{2}-{1}", 0),
            "title-2026"
        );
        assert_eq!(
            apply_reorder(&naive, "2026-title", "{{literal}} {1}", 0),
            "{literal} 2026"
        );
        assert_eq!(apply_reorder(&naive, "no-match", "{0}", 0), "no-match");
    }

    #[test]
    fn reorder_occurrence_and_validation() {
        let regex = Regex::new(r"\d+").unwrap();
        assert_eq!(apply_reorder(&regex, "a1b2c3", "[{0}]", 2), "a1b[2]c3");
        assert_eq!(apply_reorder(&regex, "a1b2c3", "[{0}]", 9), "a1b2c3");
        assert_eq!(validate_reorder_template(&regex, "{0}").unwrap(), ());
        assert!(validate_reorder_template(&regex, "{1}").is_err());
        assert!(validate_reorder_template(&regex, "{missing}").is_err());
        assert!(validate_reorder_template(&regex, "{0").is_err());
        assert!(validate_reorder_template(&regex, "}").is_err());
    }

    #[test]
    fn move_supports_anchors_and_occurrence() {
        let regex = Regex::new(r"\[(.+?)\]").unwrap();
        assert_eq!(
            apply_move(&regex, "title [tag]", Anchor::End, "", 0, 0).unwrap(),
            "title [tag]"
        );
        assert_eq!(
            apply_move(&regex, "[tag] title", Anchor::End, "", 0, 0).unwrap(),
            " title[tag]"
        );
        assert_eq!(
            apply_move(&regex, "a[tag]b", Anchor::Start, "", 0, 0).unwrap(),
            "[tag]ab"
        );
        assert_eq!(
            apply_move(&regex, "a[tag]b", Anchor::Index, "", 3, 0).unwrap(),
            "ab[tag]"
        );
        assert_eq!(
            apply_move(&regex, "a[tag]b", Anchor::Index, "", -1, 0).unwrap(),
            "a[tag]b"
        );
        let digits = Regex::new(r"\d").unwrap();
        assert_eq!(
            apply_move(&digits, "x1y2", Anchor::Before, "y", 0, 2).unwrap(),
            "x12y"
        );
        assert!(apply_move(&regex, "a[tag]b", Anchor::After, "missing", 0, 0).is_err());
    }

    #[test]
    fn sequence_formats_counter() {
        assert_eq!(
            sequence_name("photo", Anchor::End, "_", 1, 1, 3, 2).unwrap(),
            "photo_002"
        );
        assert_eq!(
            sequence_name("photo", Anchor::Start, "", 10, 5, 2, 3).unwrap(),
            "20photo"
        );
        assert_eq!(
            sequence_name("photo", Anchor::End, "-", 1, 1, 3, 1).unwrap(),
            "photo-001"
        );
    }

    #[test]
    fn rules_json_rejects_bad_rules() {
        let unknown = parse_rules_json(r#"[{"kind":"replace","pattern":"a","oops":1}]"#);
        assert!(unknown.is_err());
        let bad_type = parse_rules_json(r#"[{"kind":"replace","pattern":1}]"#);
        assert!(bad_type.is_err());
        let bad_mode = parse_rules_json(r#"[{"kind":"case","mode":"weird"}]"#);
        assert!(bad_mode.is_err());
        let bad_digits = parse_rules_json(r#"[{"kind":"sequence","digits":33}]"#);
        assert!(bad_digits.is_err());
        let wrapped = parse_rules_json(r#"{"rules":[{"kind":"case","mode":"upper"}]}"#).unwrap();
        assert_eq!(wrapped.len(), 1);
    }

    #[test]
    fn rules_pipeline_transforms_stem_and_ext() {
        let rules = parse_rules_json(
            r#"[
                {"kind":"replace","pattern":"^IMG_","replacement":""},
                {"kind":"reorder","pattern":"^(\\d+)_(.+)$","replacement":"{2}-{1}"},
                {"kind":"case","mode":"lower"},
                {"kind":"case","field":"ext","mode":"lower"}
            ]"#,
        )
        .unwrap();
        let name = apply_rules(Path::new("IMG_42_Photo.TXT"), &rules, 1).unwrap();
        assert_eq!(name, "photo-42.txt");
    }

    #[test]
    fn preview_plan_has_no_ops_and_keeps_files() {
        let dir = std::env::temp_dir().join(format!("fcmd-rename-plan-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("alpha.txt");
        fs::write(&file, "a").unwrap();

        let compute = |path: &Path| Ok(ComputedName::Stem(format!("{}-x", stem_of(path))));
        let (outcomes, ops) = build_outcomes(std::slice::from_ref(&file), true, &compute);

        assert!(ops.is_empty(), "预览不应产生改名操作");
        assert_eq!(outcomes.len(), 1);
        assert_eq!(outcomes[0].status, "preview");
        assert_eq!(outcomes[0].to, Some(dir.join("alpha-x.txt")));
        assert!(file.exists(), "预览不得动文件");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn conflict_check_does_not_reuse_skipped_sources() {
        let dir = std::env::temp_dir().join(format!("fcmd-rename-conflict-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        fs::write(&a, "A").unwrap();
        fs::write(&b, "B").unwrap();

        let compute = |_path: &Path| Ok(ComputedName::Stem("b".to_string()));
        let (outcomes, ops) = build_outcomes(&[a.clone(), b.clone()], false, &compute);

        assert!(
            ops.is_empty(),
            "a -> b 不应被允许，因为 b 自己不变、不会腾出位置"
        );
        let a_outcome = outcomes.iter().find(|item| item.from == a).unwrap();
        assert_eq!(a_outcome.status, "skipped");
        assert_eq!(a_outcome.detail.as_deref(), Some("目标已存在"));
        assert_eq!(fs::read_to_string(&a).unwrap(), "A");
        assert_eq!(fs::read_to_string(&b).unwrap(), "B");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn swap_candidates_are_allowed_and_two_phase_applies() {
        let dir = std::env::temp_dir().join(format!("fcmd-rename-swap-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let left = dir.join("left.txt");
        let right = dir.join("right.txt");
        fs::write(&left, "L").unwrap();
        fs::write(&right, "R").unwrap();

        let compute = |path: &Path| {
            let next = if path == left { "right" } else { "left" };
            Ok(ComputedName::Stem(next.to_string()))
        };
        let (mut outcomes, ops) = build_outcomes(&[left.clone(), right.clone()], false, &compute);
        assert_eq!(ops.len(), 2, "交换的两个文件应都进入执行计划");
        apply_ops(&ops, &mut outcomes);
        assert_eq!(fs::read_to_string(&left).unwrap(), "R");
        assert_eq!(fs::read_to_string(&right).unwrap(), "L");
        assert_eq!(outcomes[0].status, "renamed");
        assert_eq!(outcomes[1].status, "renamed");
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

    #[test]
    fn lookup_key_is_stable_for_existing_and_relative_paths() {
        let dir = std::env::temp_dir().join(format!("fcmd-rename-key-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("key.txt");
        fs::write(&file, "x").unwrap();
        assert_eq!(
            lookup_key(&file),
            lookup_key(&dir.join(".").join("key.txt"))
        );
        assert_eq!(
            lookup_key(Path::new("same.txt")),
            lookup_key(Path::new("./same.txt"))
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
