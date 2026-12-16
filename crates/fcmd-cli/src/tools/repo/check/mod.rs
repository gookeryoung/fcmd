//! `fcmd check`：仓库治理门禁——文档质量、硬约束台账、版本单源、ADR 落地与文档命令引用校验。
//!
//! 文档与台账两项原来是 `scripts/check_docs.py` 与 `scripts/check_constraints.py`，
//! 版本单源原来是 `scripts/verify_version.py`，现在规则都只有这一份实现（ADR 0020）：
//! `make doc-lint` / `make constraint-check` / `make version` 与 CI 的治理阶段都转发到这里；
//! ADR 校验的规则仍在 `tools/repo/adr/`，这里只做聚合，出口形状与另外几项统一。
//!
//! **只报不改**：不提供 `--fix`。自动改写会让文档漂移变成「门禁帮我改的」，
//! 改动来源消失后没人再对内容负责；问题交给人与 agent 显式处理。
//!
//! 文档规则（任一不满足即检查不通过）：
//! - `link`：相对链接指向的文件必须存在
//! - `anchor`：`file.md#小节` 的锚点必须在该文件里真的存在
//! - `table`：表格每行列数必须与表头一致
//! - `ref`：正文里的 `H<n>` / `ADR NNNN` / `S0001` 必须能解析到台账 / 目录
//! - `size`：单文件体积上限
//! - `spec`：规格书的「规格编号」必须与文件名一致
//!
//! 台账规则：分组表列头、编号唯一、「校验」列可执行、「来源」列的文件存在、
//! 正文引用的 `H<n>` 都有定义。
//!
//! ADR 规则见 `tools/repo/adr/`：`rule` 与 `fcmd adr check` 同一套；`phase` 字段
//! 只在 ADR 明细上出现。

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use clap::{Args, ValueEnum};
use fcmd_core::paths::machine_path;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::Serialize;
mod commands;
mod constraints;
mod docs;
mod version;

#[cfg(test)]
mod tests;

pub const NAME: &str = "check";

/// 单文件体积上限（字节）：超过先拆文件，再谈放宽上限。
const MAX_BYTES: usize = 32 * 1024;
const MAX_BYTES_AGENTS: usize = 12 * 1024;
const MAX_BYTES_CONSTRAINTS: usize = 16 * 1024;

/// 只读放行：这些目录只做体积 / 表格判定，不判 link / ref（多为快照或引用外部路径）。
const SKIP_REF: [&str; 3] = ["docs/releases/", "docs/benchmarks/", "tests/fixtures/"];

/// 目录递归上限：防符号链接成环时把门禁挂住。
const MAX_DEPTH: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Scope {
    /// 文档：链接 / 锚点 / 表格列数 / 引用 / 体积 / 规格编号
    Docs,
    /// 硬约束台账：列头、编号唯一、校验命令、来源
    Constraints,
    /// 版本单源：workspace 版本、crate 继承、pyproject 动态版本
    Version,
    /// ADR 落地表：Status、代码落点、提交号、交接（与 `fcmd adr check` 同一套规则）
    Adr,
    /// 文档里的 `fcmd <工具> [子命令]` 必须对得上 clap 命令树
    Commands,
}

impl Scope {
    /// 稳定的机器标识，进 `--json` 的 `checks[].id`。
    fn id(self) -> &'static str {
        match self {
            Self::Docs => "docs",
            Self::Constraints => "constraints",
            Self::Version => "version",
            Self::Adr => "adr",
            Self::Commands => "commands",
        }
    }

    /// 人读标题：中英之间留空格（`ADR 门禁`）。
    fn headline(self) -> &'static str {
        match self {
            Self::Docs => "文档门禁",
            Self::Constraints => "台账门禁",
            Self::Version => "版本门禁",
            Self::Adr => "ADR 门禁",
            Self::Commands => "命令门禁",
        }
    }

    /// 计数的单位：`checked` 在不同检查里指的东西不同。
    fn unit(self) -> &'static str {
        match self {
            Self::Docs => "个文件",
            Self::Constraints => "条约束",
            Self::Version => "个版本落点",
            Self::Adr => "份 ADR",
            Self::Commands => "个文件",
        }
    }
}

/// 缺省顺序：文档 → 台账 → 版本 → ADR → 命令，先查最便宜的。
const ALL: [Scope; 5] = [
    Scope::Docs,
    Scope::Constraints,
    Scope::Version,
    Scope::Adr,
    Scope::Commands,
];

#[derive(Debug, Args)]
pub struct CheckArgs {
    /// 仓库根目录（相对路径按当前目录解析）
    #[arg(long, value_name = "DIR", default_value = ".")]
    pub root: PathBuf,

    /// 只跑其中一项检查（缺省：全部）
    #[arg(value_name = "CHECK", value_enum)]
    pub scope: Option<Scope>,
}

/// 一处可定位的问题。`rule` 是稳定 id，`message` 允许改文案。
#[derive(Debug, Clone, Serialize)]
pub struct Problem {
    /// 哪项检查报的：`docs` / `constraints` / `adr`
    pub check: &'static str,
    /// `error` 计入不通过；`warn` 只提示（目前只有 ADR 会产生警告）。
    pub level: &'static str,
    pub rule: &'static str,
    /// 相对仓库根的路径（POSIX 分隔）。
    pub file: String,
    /// 行号（1 起）；规则拿不到行时省略。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    /// ADR 的期号（如 `P1`）；其他检查不出现。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    pub message: String,
}

impl Problem {
    fn new(
        check: &'static str,
        rule: &'static str,
        file: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            check,
            level: "error",
            rule,
            file: file.into(),
            line: None,
            phase: None,
            message: message.into(),
        }
    }

    fn at(mut self, line: usize) -> Self {
        self.line = Some(line);
        self
    }

    fn phase(mut self, phase: impl Into<String>) -> Self {
        self.phase = Some(phase.into());
        self
    }

    fn warn(mut self) -> Self {
        self.level = "warn";
        self
    }

    fn render(&self) -> String {
        let head = match self.line {
            Some(line) => format!("{}:{line}", self.file),
            None => self.file.clone(),
        };
        let phase = match &self.phase {
            Some(phase) => format!(" {phase}"),
            None => String::new(),
        };
        format!("{head}{phase}  [{}] {}", self.rule, self.message)
    }
}

#[derive(Debug)]
struct Outcome {
    scope: Scope,
    checked: usize,
    /// 人读摘要（只出现在文本模式）。
    detail: String,
    problems: Vec<Problem>,
    /// 不阻断的提示；只有 ADR 检查会产生。
    warnings: Vec<Problem>,
}

#[derive(Debug, Serialize)]
struct CheckSummary {
    id: &'static str,
    /// 检查了多少项：`docs` 是文件数，`constraints` 是约束条目数。
    checked: usize,
    problems: usize,
}

#[derive(Debug, Serialize)]
struct Report {
    root: String,
    checks: Vec<CheckSummary>,
    problems: Vec<Problem>,
    /// 只有 ADR 检查会产出警告；通过也可能带警告。
    warnings: Vec<Problem>,
}

pub fn run(ctx: &Ctx, args: &CheckArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    if !args.root.is_dir() {
        return Err(FcmdError::precondition(format!(
            "{} 不是目录：--root 要指向仓库根",
            args.root.display()
        ))
        .with_code("check.root-not-directory")
        .with_hint("用 --root 指向仓库根目录后重试"));
    }

    let mut outcomes = Vec::new();
    for scope in ALL {
        if args.scope.is_some() && args.scope != Some(scope) {
            continue;
        }
        outcomes.push(match scope {
            Scope::Docs => docs::check(&args.root)?,
            Scope::Constraints => constraints::check(&args.root)?,
            Scope::Version => version::check(&args.root)?,
            Scope::Adr => adr_scope(&args.root)?,
            Scope::Commands => commands::check(&args.root)?,
        });
    }

    let problems: Vec<Problem> = outcomes
        .iter()
        .flat_map(|outcome| outcome.problems.iter().cloned())
        .collect();
    let warnings: Vec<Problem> = outcomes
        .iter()
        .flat_map(|outcome| outcome.warnings.iter().cloned())
        .collect();

    if printer.is_json() {
        if problems.is_empty() {
            printer.data(&Report {
                root: machine_path(&args.root),
                checks: outcomes
                    .iter()
                    .map(|outcome| CheckSummary {
                        id: outcome.scope.id(),
                        checked: outcome.checked,
                        problems: outcome.problems.len(),
                    })
                    .collect(),
                problems,
                warnings,
            });
            return Ok(());
        }
        // 失败明细与 `adr check` 同构：先问题、后警告。
        let mut details = problems.clone();
        details.extend(warnings);
        let details = serde_json::to_value(&details)
            .map_err(|err| FcmdError::internal(format!("序列化明细失败：{err}")))?;
        return Err(
            FcmdError::check_failed_with_details(failure_message(&outcomes), details)
                .with_code("check.failed")
                .with_hint("按 problems 明细修复后重跑 fcmd check"),
        );
    }

    for problem in &problems {
        printer.fail(problem.render());
    }
    for warning in &warnings {
        printer.line(format!("! {}", warning.render()));
    }
    for outcome in &outcomes {
        if outcome.problems.is_empty() {
            printer.ok(format!(
                "{}通过：{}",
                outcome.scope.headline(),
                outcome.detail
            ));
        } else {
            printer.line(format!(
                "{}：{} {}，{} 处问题",
                outcome.scope.headline(),
                outcome.checked,
                outcome.scope.unit(),
                outcome.problems.len()
            ));
        }
    }

    if problems.is_empty() {
        return Ok(());
    }
    Err(FcmdError::check_failed(failure_message(&outcomes))
        .with_code("check.failed")
        .with_hint("按明细修复后重跑 fcmd check"))
}

fn failure_message(outcomes: &[Outcome]) -> String {
    let total: usize = outcomes.iter().map(|outcome| outcome.problems.len()).sum();
    let parts: Vec<String> = outcomes
        .iter()
        .filter(|outcome| !outcome.problems.is_empty())
        .map(|outcome| format!("{} {} 处", outcome.scope.headline(), outcome.problems.len()))
        .collect();
    format!(
        "治理门禁未通过：共 {total} 处问题（{}）；只报不改，请显式修改后重跑",
        parts.join("、")
    )
}

/// ADR 落地校验：规则仍是 `fcmd adr check` 那一份（ADR 0020 P1），
/// 这里只把结果映射成统一的明细形状，警告不阻断。
fn adr_scope(root: &Path) -> Result<Outcome, FcmdError> {
    let audit = crate::tools::repo::adr::audit(root, None)?;
    let detail = format!(
        "{} 份 · {} 期（已落地 {}）· 警告 {}",
        audit.checked.adrs,
        audit.checked.phases,
        audit.checked.landed,
        audit.warnings.len()
    );
    Ok(Outcome {
        scope: Scope::Adr,
        checked: audit.checked.adrs,
        detail,
        problems: audit.problems.iter().map(adr_problem).collect(),
        warnings: audit.warnings.iter().map(adr_problem).collect(),
    })
}

/// `adr check` 的 `Finding` → `check` 的统一明细：`phase` 原样带过去，`warn` 只降级不丢。
fn adr_problem(finding: &crate::tools::repo::adr::Finding) -> Problem {
    let problem = Problem::new(
        "adr",
        finding.rule,
        finding.file.clone(),
        finding.message.clone(),
    );
    let problem = match &finding.phase {
        Some(phase) => problem.phase(phase.clone()),
        None => problem,
    };
    match finding.level {
        crate::tools::repo::adr::Level::Warn => problem.warn(),
        crate::tools::repo::adr::Level::Error => problem,
    }
}

// ---------------------------------------------------------------- 共用小工具

/// 读 UTF-8 文本：返回去掉 BOM 的内容与原始字节数（体积按文件算）。
fn read_text(path: &Path) -> Result<(String, usize), FcmdError> {
    let bytes = fs::read(path)
        .map_err(|err| FcmdError::failure(format!("无法读取 {}：{err}", path.display())))?;
    let size = bytes.len();
    let text = String::from_utf8(bytes).map_err(|_| {
        FcmdError::data(format!(
            "{} 不是 UTF-8 文本：先转码，再跑门禁",
            path.display()
        ))
        .with_code("check.non-utf8-file")
        .with_hint("把文件转为 UTF-8 编码后重试")
    })?;
    Ok((text.trim_start_matches('\u{feff}').to_string(), size))
}

/// 相对仓库根的 POSIX 路径：规则输出与 `SKIP_REF` 前缀都按 `/` 比较。
fn rel_posix(root: &Path, path: &Path) -> Result<String, FcmdError> {
    let rel = path.strip_prefix(root).map_err(|_| {
        FcmdError::internal(format!(
            "{} 不在仓库根 {} 下",
            path.display(),
            root.display()
        ))
    })?;
    let parts: Vec<String> = rel
        .components()
        .map(|part| part.as_os_str().to_string_lossy().to_string())
        .collect();
    Ok(parts.join("/"))
}

/// 字节偏移对应的行号（1 起）。
fn line_of(text: &str, offset: usize) -> usize {
    text.as_bytes()[..offset]
        .iter()
        .filter(|byte| **byte == b'\n')
        .count()
        + 1
}

/// Python `\w` 的近似：字母（含汉字）、数字、下划线。
fn is_word(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// 约束台账里的编号形状：`H` 后跟一串 ASCII 数字（`H1`、`H12`）。
pub(super) fn is_h_id(text: &str) -> bool {
    let Some(digits) = text.strip_prefix('H') else {
        return false;
    };
    !digits.is_empty() && digits.chars().all(|ch| ch.is_ascii_digit())
}

/// 扫描 `\bH\d+\b`，返回（`H12`，字节偏移）。
fn scan_h_refs(text: &str) -> Vec<(String, usize)> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut found = Vec::new();
    for (index, (offset, ch)) in chars.iter().enumerate() {
        if *ch != 'H' {
            continue;
        }
        if index > 0 && is_word(chars[index - 1].1) {
            continue;
        }
        let mut end = index + 1;
        while end < chars.len() && chars[end].1.is_ascii_digit() {
            end += 1;
        }
        if end == index + 1 {
            continue;
        }
        if end < chars.len() && is_word(chars[end].1) {
            continue;
        }
        let digits: String = chars[index + 1..end].iter().map(|(_, c)| *c).collect();
        found.push((format!("H{digits}"), *offset));
    }
    found
}

/// 扫描 `\bPREFIX\s*\d{4}\b`（`S0001` 与 `ADR 0012` 共用），返回（四位数字，字节偏移）。
fn scan_number_refs(text: &str, prefix: &str, allow_space: bool) -> Vec<(String, usize)> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let needle: Vec<char> = prefix.chars().collect();
    let mut found = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        if !starts_with_at(&chars, index, &needle) {
            index += 1;
            continue;
        }
        if index > 0 && is_word(chars[index - 1].1) {
            index += 1;
            continue;
        }
        let mut end = index + needle.len();
        if allow_space {
            while end < chars.len() && chars[end].1.is_whitespace() {
                end += 1;
            }
        }
        if end + 4 > chars.len()
            || !chars[end..end + 4]
                .iter()
                .all(|(_, ch)| ch.is_ascii_digit())
        {
            index += 1;
            continue;
        }
        let after = end + 4;
        if after < chars.len() && is_word(chars[after].1) {
            index += 1;
            continue;
        }
        let number: String = chars[end..after].iter().map(|(_, ch)| *ch).collect();
        found.push((number, chars[index].0));
        index = after;
    }
    found
}

fn starts_with_at(chars: &[(usize, char)], index: usize, needle: &[char]) -> bool {
    index + needle.len() <= chars.len()
        && chars[index..index + needle.len()]
            .iter()
            .map(|(_, ch)| *ch)
            .eq(needle.iter().copied())
}

/// 递归收集 `*.md`：按名字排序保证问题顺序稳定；跳过点目录与 `__pycache__`。
fn collect_markdown(dir: &Path, depth: usize, files: &mut Vec<PathBuf>) -> Result<(), FcmdError> {
    if depth > MAX_DEPTH {
        return Err(FcmdError::failure(format!(
            "{} 超过 {MAX_DEPTH} 层：疑似符号链接成环",
            dir.display()
        )));
    }
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
        Err(err) => {
            return Err(FcmdError::failure(format!(
                "无法读取目录 {}：{err}",
                dir.display()
            )));
        }
    };
    let mut entries: Vec<_> = entries
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| FcmdError::failure(format!("无法读取目录 {}：{err}", dir.display())))?;
    entries.sort_by_key(|entry| entry.file_name());

    for entry in entries {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || name == "__pycache__" {
            continue;
        }
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|err| FcmdError::failure(format!("无法读取 {}：{err}", path.display())))?;
        // 符号链接按目标判断，与「人看目录」的直觉一致。
        let is_dir = if file_type.is_symlink() {
            path.is_dir()
        } else {
            file_type.is_dir()
        };
        if is_dir {
            collect_markdown(&path, depth + 1, files)?;
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("md") {
            files.push(path);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- 文档门禁

// ---------------------------------------------------------------- 硬约束台账

// ---------------------------------------------------------------- 版本单源

// ---------------------------------------------------------------- 文档里的命令
