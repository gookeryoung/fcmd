//! `fcmd check`：仓库治理门禁——文档质量、硬约束台账、版本单源、ADR 落地与文档命令引用校验。
//!
//! 文档与台账两项原来是 `scripts/check_docs.py` 与 `scripts/check_constraints.py`，
//! 版本单源原来是 `scripts/verify_version.py`，现在规则都只有这一份实现（ADR 0020）：
//! `make doc-lint` / `make constraint-check` / `make version` 与 CI 的治理阶段都转发到这里；
//! ADR 校验的规则仍在 `tools/adr.rs`，这里只做聚合，出口形状与另外几项统一。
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
//! ADR 规则见 `tools/adr.rs`：`rule` 与 `fcmd adr check` 同一套；`phase` 字段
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
    let audit = crate::tools::adr::audit(root, None)?;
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
fn adr_problem(finding: &crate::tools::adr::Finding) -> Problem {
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
        crate::tools::adr::Level::Warn => problem.warn(),
        crate::tools::adr::Level::Error => problem,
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

// ---------------------------------------------------------------- 文档门禁

mod docs {
    use super::*;

    const CHECK: &str = "docs";

    pub(super) fn check(root: &Path) -> Result<Outcome, FcmdError> {
        let mut files: Vec<PathBuf> = Vec::new();
        let readme = root.join("README.md");
        if readme.is_file() {
            files.push(readme);
        }
        walk(&root.join("docs"), 0, &mut files)?;
        let agents = root.join("AGENTS.md");
        if agents.is_file() {
            files.push(agents);
        }

        let constraints = constraint_ids(&root.join("docs").join("CONSTRAINTS.md"))?;
        let adrs = dir_ids(&root.join("docs").join("adr"), adr_number)?;
        let specs = dir_ids(&root.join("docs").join("specs"), spec_number)?;

        let mut problems = Vec::new();
        for file in &files {
            scan_file(root, file, &constraints, &adrs, &specs, &mut problems)?;
        }
        check_spec_labels(root, &mut problems)?;

        Ok(Outcome {
            scope: Scope::Docs,
            checked: files.len(),
            detail: format!(
                "{} 个文件（link / anchor / table / ref / size / spec）",
                files.len()
            ),
            problems,
            warnings: Vec::new(),
        })
    }

    /// 递归收集 `*.md`：按名字排序保证问题顺序稳定；跳过点目录与 `__pycache__`。
    fn walk(dir: &Path, depth: usize, files: &mut Vec<PathBuf>) -> Result<(), FcmdError> {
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
                walk(&path, depth + 1, files)?;
            } else if path.extension().and_then(|ext| ext.to_str()) == Some("md") {
                files.push(path);
            }
        }
        Ok(())
    }

    fn scan_file(
        root: &Path,
        path: &Path,
        constraints: &HashSet<String>,
        adrs: &HashSet<String>,
        specs: &HashSet<String>,
        problems: &mut Vec<Problem>,
    ) -> Result<(), FcmdError> {
        let rel = rel_posix(root, path)?;
        let (text, size) = read_text(path)?;
        let stripped = strip_fences(&text);
        let skip_ref = SKIP_REF.iter().any(|prefix| rel.starts_with(prefix));

        let limit = match rel.as_str() {
            "AGENTS.md" => MAX_BYTES_AGENTS,
            "docs/CONSTRAINTS.md" => MAX_BYTES_CONSTRAINTS,
            _ => MAX_BYTES,
        };
        if size > limit {
            let kilobytes = size as f64 / 1024.0;
            problems.push(Problem::new(
                CHECK,
                "size",
                &rel,
                format!(
                    "{kilobytes:.1} KB 超过上限 {} KB——先拆文件，再谈放宽上限",
                    limit / 1024
                ),
            ));
        }

        check_tables(&rel, &stripped, problems);
        if skip_ref {
            return Ok(());
        }

        check_links(path, &rel, &text, problems)?;
        check_refs(&rel, &text, constraints, adrs, specs, problems);
        Ok(())
    }

    /// 去掉围栏代码块：返回与原文行号一一对应的行，围栏内一律为空串。
    pub(super) fn strip_fences(text: &str) -> Vec<&str> {
        let mut lines = Vec::new();
        let mut in_fence = false;
        for line in text.lines() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
                in_fence = !in_fence;
                lines.push("");
            } else if in_fence {
                lines.push("");
            } else {
                lines.push(line);
            }
        }
        lines
    }

    fn check_tables(rel: &str, lines: &[&str], problems: &mut Vec<Problem>) {
        let mut header: Option<usize> = None;
        for (index, raw) in lines.iter().enumerate() {
            let line = raw.trim();
            if !line.starts_with('|') {
                header = None;
                continue;
            }
            let cells = columns(line);
            match header {
                None => header = Some(cells),
                Some(expected) if cells != expected => problems.push(
                    Problem::new(
                        CHECK,
                        "table",
                        rel,
                        format!("有 {cells} 列，表头是 {expected} 列"),
                    )
                    .at(index + 1),
                ),
                _ => {}
            }
        }
    }

    pub(super) fn columns(line: &str) -> usize {
        let inner = line.strip_prefix('|').unwrap_or(line);
        let inner = inner.strip_suffix('|').unwrap_or(inner);
        inner.split('|').count()
    }

    /// 扫描 `[text](target)`；代码块里的内容不特殊处理（与旧脚本一致）。
    pub(super) fn links(text: &str) -> Vec<(String, usize)> {
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let mut found = Vec::new();
        let mut index = 0;
        while index < chars.len() {
            if chars[index].1 != '[' {
                index += 1;
                continue;
            }
            let mut close = index + 1;
            while close < chars.len() && chars[close].1 != ']' {
                close += 1;
            }
            if close >= chars.len() {
                break;
            }
            if close + 1 >= chars.len() || chars[close + 1].1 != '(' {
                index += 1;
                continue;
            }
            let start = close + 2;
            let mut end = start;
            while end < chars.len() && chars[end].1 != ')' && !chars[end].1.is_whitespace() {
                end += 1;
            }
            if end < chars.len() && chars[end].1 == ')' && end > start {
                let target: String = chars[start..end].iter().map(|(_, ch)| *ch).collect();
                found.push((target, chars[index].0));
                index = end + 1;
                continue;
            }
            index += 1;
        }
        found
    }

    pub(super) fn is_external(target: &str) -> bool {
        target.starts_with("http:")
            || target.starts_with("https:")
            || target.starts_with("mailto:")
            || target.starts_with('#')
            || target.starts_with('/')
            || target.starts_with('<')
    }

    fn check_links(
        path: &Path,
        rel: &str,
        text: &str,
        problems: &mut Vec<Problem>,
    ) -> Result<(), FcmdError> {
        let mut cache: HashMap<PathBuf, HashSet<String>> = HashMap::new();
        for (target, offset) in links(text) {
            if is_external(&target) {
                continue;
            }
            let line = line_of(text, offset);
            let (path_part, anchor) = match target.split_once('#') {
                Some((path_part, anchor)) => (path_part, anchor),
                None => (target.as_str(), ""),
            };
            let resolved = if path_part.is_empty() {
                path.to_path_buf()
            } else {
                match path.parent() {
                    Some(parent) => parent.join(path_part),
                    None => PathBuf::from(path_part),
                }
            };
            if !path_part.is_empty() && !resolved.exists() {
                problems.push(
                    Problem::new(CHECK, "link", rel, format!("链接目标不存在：{target}")).at(line),
                );
                continue;
            }
            if anchor.is_empty()
                || resolved.extension().and_then(|ext| ext.to_str()) != Some("md")
                || !resolved.exists()
            {
                continue;
            }
            if let Entry::Vacant(slot) = cache.entry(resolved.clone()) {
                slot.insert(anchors_of(&resolved)?);
            }
            if let Some(anchors) = cache.get(&resolved)
                && !anchors.is_empty()
                && !anchors.contains(&anchor.to_lowercase())
            {
                problems.push(
                    Problem::new(CHECK, "anchor", rel, format!("锚点不存在：{target}")).at(line),
                );
            }
        }
        Ok(())
    }

    fn anchors_of(path: &Path) -> Result<HashSet<String>, FcmdError> {
        let (text, _) = read_text(path)?;
        let mut anchors = HashSet::new();
        for line in text.lines() {
            if let Some(heading) = heading_text(line) {
                anchors.insert(slugify(heading));
            }
        }
        Ok(anchors)
    }

    /// `^#{1,6}\s+(.*)$`：`#` 后面必须有空白，否则不是标题。
    pub(super) fn heading_text(line: &str) -> Option<&str> {
        let hashes = line.chars().take_while(|ch| *ch == '#').count();
        if !(1..=6).contains(&hashes) {
            return None;
        }
        let rest = &line[hashes..];
        let trimmed = rest.trim_start();
        if trimmed.len() == rest.len() {
            return None;
        }
        Some(trimmed)
    }

    /// GitHub 风格锚点：小写、去标点、空白折叠成连字符。
    pub(super) fn slugify(text: &str) -> String {
        let lowered = text.trim().to_lowercase().replace('`', "");
        let mut slug = String::new();
        let mut in_space = false;
        for ch in lowered.chars() {
            if ch.is_whitespace() {
                if !in_space {
                    slug.push('-');
                    in_space = true;
                }
            } else if is_word(ch) || ch == '-' {
                slug.push(ch);
                in_space = false;
            }
        }
        slug
    }

    fn check_refs(
        rel: &str,
        text: &str,
        constraints: &HashSet<String>,
        adrs: &HashSet<String>,
        specs: &HashSet<String>,
        problems: &mut Vec<Problem>,
    ) {
        if !constraints.is_empty() {
            for (ident, offset) in scan_h_refs(text) {
                if !constraints.contains(&ident) {
                    problems.push(
                        Problem::new(
                            CHECK,
                            "ref",
                            rel,
                            format!("引用了台账里不存在的约束 {ident}"),
                        )
                        .at(line_of(text, offset)),
                    );
                }
            }
        }
        if !adrs.is_empty() {
            for (number, offset) in scan_number_refs(text, "ADR", true) {
                if !adrs.contains(&number) {
                    problems.push(
                        Problem::new(CHECK, "ref", rel, format!("引用了不存在的 ADR {number}"))
                            .at(line_of(text, offset)),
                    );
                }
            }
        }
        if !specs.is_empty() {
            for (number, offset) in scan_number_refs(text, "S", false) {
                if !specs.contains(&number) {
                    problems.push(
                        Problem::new(CHECK, "ref", rel, format!("引用了不存在的规格书 S{number}"))
                            .at(line_of(text, offset)),
                    );
                }
            }
        }
    }

    /// 台账里定义的 `H<n>`（`| H1 | …` 形式的表格行）。
    fn constraint_ids(path: &Path) -> Result<HashSet<String>, FcmdError> {
        let mut ids = HashSet::new();
        if !path.is_file() {
            return Ok(ids);
        }
        let (text, _) = read_text(path)?;
        for line in text.lines() {
            let trimmed = line.trim_start();
            let Some(rest) = trimmed.strip_prefix('|') else {
                continue;
            };
            let first = rest.split('|').next().unwrap_or("").trim();
            if is_h_id(first) {
                ids.insert(first.to_string());
            }
        }
        Ok(ids)
    }

    fn is_h_id(text: &str) -> bool {
        let Some(digits) = text.strip_prefix('H') else {
            return false;
        };
        !digits.is_empty() && digits.chars().all(|ch| ch.is_ascii_digit())
    }

    /// 目录里符合命名规则的四位编号集合（ADR / 规格书共用）。
    fn dir_ids(
        dir: &Path,
        number_of: fn(&str) -> Option<String>,
    ) -> Result<HashSet<String>, FcmdError> {
        let mut ids = HashSet::new();
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(ids),
            Err(err) => {
                return Err(FcmdError::failure(format!(
                    "无法读取目录 {}：{err}",
                    dir.display()
                )));
            }
        };
        for entry in entries {
            let entry = entry.map_err(|err| {
                FcmdError::failure(format!("无法读取目录 {}：{err}", dir.display()))
            })?;
            let name = entry.file_name().to_string_lossy().to_string();
            if let Some(number) = number_of(&name) {
                ids.insert(number);
            }
        }
        Ok(ids)
    }

    pub(super) fn adr_number(name: &str) -> Option<String> {
        let stem = name.strip_suffix(".md")?;
        let head = stem.get(..4)?;
        if !head.chars().all(|ch| ch.is_ascii_digit()) {
            return None;
        }
        if stem.as_bytes().get(4) != Some(&b'-') {
            return None;
        }
        Some(head.to_string())
    }

    pub(super) fn spec_number(name: &str) -> Option<String> {
        let stem = name.strip_suffix(".md")?;
        let (head, rest) = stem.split_at_checked(4)?;
        if !head.chars().all(|ch| ch.is_ascii_digit()) {
            return None;
        }
        let rest = rest.strip_prefix('-')?;
        if rest.is_empty()
            || !rest
                .chars()
                .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
        {
            return None;
        }
        Some(head.to_string())
    }

    /// 规格书的「规格编号」必须与文件名编号一致。
    fn check_spec_labels(root: &Path, problems: &mut Vec<Problem>) -> Result<(), FcmdError> {
        let dir = root.join("docs").join("specs");
        let entries = match fs::read_dir(&dir) {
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
            let name = entry.file_name().to_string_lossy().to_string();
            let Some(number) = spec_number(&name) else {
                continue;
            };
            let rel = format!("docs/specs/{name}");
            let (text, _) = read_text(&entry.path())?;
            match declared_spec_number(&text) {
                None => problems.push(Problem::new(
                    CHECK,
                    "spec",
                    &rel,
                    format!("缺少「规格编号：S{number}」行"),
                )),
                Some(declared) if declared != number => problems.push(Problem::new(
                    CHECK,
                    "spec",
                    &rel,
                    format!("文件名编号 {number} 与正文规格编号 S{declared} 不一致"),
                )),
                Some(_) => {}
            }
        }
        Ok(())
    }

    pub(super) fn declared_spec_number(text: &str) -> Option<String> {
        let marker = "规格编号：S";
        let start = text.find(marker)? + marker.len();
        let digits: String = text.get(start..)?.chars().take(4).collect();
        if digits.chars().count() == 4 && digits.chars().all(|ch| ch.is_ascii_digit()) {
            Some(digits)
        } else {
            None
        }
    }
}

// ---------------------------------------------------------------- 硬约束台账

mod constraints {
    use super::*;

    const CHECK: &str = "constraints";
    const LEDGER: &str = "docs/CONSTRAINTS.md";
    const MAKE_SH: &str = "scripts/make.sh";
    const NOISE: [&str; 4] = ["-", "—", "n/a", "N/A"];

    pub(super) fn check(root: &Path) -> Result<Outcome, FcmdError> {
        let ledger_path = root.join(LEDGER);
        if !ledger_path.is_file() {
            return Err(FcmdError::precondition(format!(
                "没有找到 {LEDGER}：先建硬约束台账，或只跑 `fcmd check docs`"
            ))
            .with_code("check.missing-ledger")
            .with_hint("先建 docs/CONSTRAINTS.md，或只运行 fcmd check docs"));
        }
        let make_path = root.join(MAKE_SH);
        if !make_path.is_file() {
            return Err(FcmdError::precondition(format!(
                "没有找到 {MAKE_SH}：台账「校验」列的 make 目标要在这里核对"
            ))
            .with_code("check.missing-make-script")
            .with_hint("确认 --root 指向完整仓库根目录后重试"));
        }
        let (ledger, _) = read_text(&ledger_path)?;
        let (make_script, _) = read_text(&make_path)?;
        let targets = make_targets(&make_script);

        let mut problems = Vec::new();
        let mut tables = 0usize;
        let mut rows = 0usize;
        let mut defined: HashSet<String> = HashSet::new();
        let mut seen: Vec<(String, usize)> = Vec::new();

        for (index, raw) in ledger.lines().enumerate() {
            let line = raw.trim();
            if !line.starts_with('|') {
                continue;
            }
            let cells = cells_of(line);
            let first = cells.first().cloned().unwrap_or_default();

            if first == "#" && cells.len() >= 4 {
                tables += 1;
                if cells[1] != "约束" || cells[2] != "校验" || cells[3] != "来源" {
                    problems.push(
                        Problem::new(
                            CHECK,
                            "header",
                            LEDGER,
                            format!(
                                "分组表列头应为「| # | 约束 | 校验 | 来源 |」，实际为「{line}」"
                            ),
                        )
                        .at(index + 1),
                    );
                }
                continue;
            }
            if cells.iter().all(|cell| is_separator(cell)) {
                continue;
            }
            if !is_h_id(&first) {
                continue;
            }

            rows += 1;
            defined.insert(first.clone());
            match seen.iter_mut().find(|(ident, _)| *ident == first) {
                Some((_, times)) => *times += 1,
                None => seen.push((first.clone(), 1)),
            }

            let rule = cells.get(1).cloned().unwrap_or_default();
            let check_cell = cells.get(2).cloned().unwrap_or_default();
            let source = cells.get(3).cloned().unwrap_or_default();
            let line_no = index + 1;

            if rule.is_empty() || is_noise(&rule) {
                problems.push(
                    Problem::new(CHECK, "rule", LEDGER, format!("{first}: 「约束」列为空"))
                        .at(line_no),
                );
            }
            if check_cell.is_empty() || is_noise(&check_cell) {
                problems.push(
                    Problem::new(
                        CHECK,
                        "check",
                        LEDGER,
                        format!("{first}: 「校验」列为空——没有校验手段的约束无法被守住"),
                    )
                    .at(line_no),
                );
            } else if !check_cell.starts_with("人工:") {
                let found = make_refs(&check_cell);
                if found.is_empty() {
                    problems.push(
                        Problem::new(
                            CHECK,
                            "check",
                            LEDGER,
                            format!(
                                "{first}: 「校验」列既不是「人工:…」也没有 make 命令，收到「{check_cell}」"
                            ),
                        )
                        .at(line_no),
                    );
                }
                for target in found {
                    if !targets.contains(&target) {
                        problems.push(
                            Problem::new(
                                CHECK,
                                "check",
                                LEDGER,
                                format!(
                                    "{first}: 校验引用了不存在的 make 目标 `{target}`（{MAKE_SH} 里没有）"
                                ),
                            )
                            .at(line_no),
                        );
                    }
                }
            }

            if source.is_empty() || is_noise(&source) {
                problems.push(
                    Problem::new(CHECK, "source", LEDGER, format!("{first}: 「来源」列为空"))
                        .at(line_no),
                );
            } else {
                for rel in doc_paths(&source) {
                    if !root.join(&rel).exists() {
                        problems.push(
                            Problem::new(
                                CHECK,
                                "source",
                                LEDGER,
                                format!("{first}: 来源引用了不存在的文件 {rel}"),
                            )
                            .at(line_no),
                        );
                    }
                }
            }
        }

        if tables == 0 {
            problems.push(Problem::new(
                CHECK,
                "table",
                LEDGER,
                "没有找到任何分组表（列头应为 | # | 约束 | 校验 | 来源 |）",
            ));
        }
        if rows == 0 {
            problems.push(Problem::new(
                CHECK,
                "rows",
                LEDGER,
                "没有解析到任何约束条目",
            ));
        }
        for (ident, times) in &seen {
            if *times > 1 {
                problems.push(Problem::new(
                    CHECK,
                    "duplicate",
                    LEDGER,
                    format!("{ident}: 编号重复出现 {times} 次（编号必须全表唯一）"),
                ));
            }
        }

        // 正文里引用的 H# 必须在台账内有定义；「已删除」段允许提及旧编号。
        let body = match ledger.find("## 已删除") {
            Some(position) => &ledger[..position],
            None => ledger.as_str(),
        };
        for (ident, offset) in scan_h_refs(body) {
            if !defined.contains(&ident) {
                problems.push(
                    Problem::new(
                        CHECK,
                        "ref",
                        LEDGER,
                        format!("正文引用了未定义的 {ident}（若已删除，请把引用一并清掉）"),
                    )
                    .at(line_of(body, offset)),
                );
            }
        }

        Ok(Outcome {
            scope: Scope::Constraints,
            checked: rows,
            detail: format!(
                "{tables} 个分组表 / {rows} 条约束 / {} 个唯一编号",
                defined.len()
            ),
            problems,
            warnings: Vec::new(),
        })
    }

    pub(super) fn cells_of(line: &str) -> Vec<String> {
        let inner = line.strip_prefix('|').unwrap_or(line);
        let inner = inner.strip_suffix('|').unwrap_or(inner);
        inner
            .split('|')
            .map(|cell| cell.trim().replace('`', ""))
            .collect()
    }

    pub(super) fn is_separator(cell: &str) -> bool {
        let cell = cell.strip_prefix(':').unwrap_or(cell);
        let cell = cell.strip_suffix(':').unwrap_or(cell);
        cell.len() >= 3 && cell.chars().all(|ch| ch == '-')
    }

    fn is_noise(text: &str) -> bool {
        NOISE.contains(&text)
    }

    fn is_h_id(text: &str) -> bool {
        let Some(digits) = text.strip_prefix('H') else {
            return false;
        };
        !digits.is_empty() && digits.chars().all(|ch| ch.is_ascii_digit())
    }

    /// `scripts/make.sh` 的 case 分支目标（允许 `b|build)` 这种别名）。
    pub(super) fn make_targets(script: &str) -> HashSet<String> {
        let mut targets = HashSet::new();
        for line in script.lines() {
            let trimmed = line.trim_start();
            let Some(position) = trimmed.find(')') else {
                continue;
            };
            let head = &trimmed[..position];
            if !head.chars().all(|ch| {
                ch.is_ascii_alphanumeric() || matches!(ch, '_' | '|' | '-') || ch.is_whitespace()
            }) {
                continue;
            }
            if !trimmed[position + 1..].trim_start().starts_with("cmd_") {
                continue;
            }
            for part in head.split('|') {
                let name = part.trim();
                if !name.is_empty() {
                    targets.insert(name.to_string());
                }
            }
        }
        targets
    }

    /// 「校验」列里的 `make <目标>`（可多个）。
    pub(super) fn make_refs(cell: &str) -> Vec<String> {
        let chars: Vec<char> = cell.chars().collect();
        let needle: Vec<char> = "make".chars().collect();
        let mut refs = Vec::new();
        let mut index = 0;
        while index < chars.len() {
            if index + needle.len() > chars.len()
                || !chars[index..index + needle.len()].iter().eq(needle.iter())
            {
                index += 1;
                continue;
            }
            let mut end = index + needle.len();
            let spaces = end;
            while end < chars.len() && chars[end].is_whitespace() {
                end += 1;
            }
            let start = end;
            while end < chars.len()
                && (chars[end].is_ascii_alphanumeric() || chars[end] == '_' || chars[end] == '-')
            {
                end += 1;
            }
            if end > spaces && end > start {
                refs.push(chars[start..end].iter().collect());
            }
            index = end.max(index + 1);
        }
        refs
    }

    /// 「来源」列里提到的 `docs/…` 路径（去掉句末标点）。
    pub(super) fn doc_paths(source: &str) -> Vec<String> {
        let chars: Vec<char> = source.chars().collect();
        let marker: Vec<char> = "docs/".chars().collect();
        let mut paths = Vec::new();
        let mut index = 0;
        while index < chars.len() {
            if index + marker.len() > chars.len()
                || !chars[index..index + marker.len()].iter().eq(marker.iter())
            {
                index += 1;
                continue;
            }
            let start = index;
            let mut end = index + marker.len();
            while end < chars.len()
                && !chars[end].is_whitespace()
                && !matches!(chars[end], '`' | '）' | ')' | '，' | ',')
            {
                end += 1;
            }
            let mut path: String = chars[start..end].iter().collect();
            while path.ends_with('。') || path.ends_with('；') || path.ends_with(';') {
                path.pop();
            }
            paths.push(path);
            index = end;
        }
        paths
    }
}

// ---------------------------------------------------------------- 版本单源

mod version {
    use super::*;

    const CHECK: &str = "version";
    const CRATES: [&str; 3] = ["fcmd-core", "fcmd-cli", "fcmd-py"];

    pub(super) fn check(root: &Path) -> Result<Outcome, FcmdError> {
        let cargo_path = root.join("Cargo.toml");
        if !cargo_path.is_file() {
            return Err(FcmdError::precondition(
                "没有找到 Cargo.toml：版本门禁要核对 [workspace.package] 的版本源",
            )
            .with_code("check.missing-version-source")
            .with_hint("用 --root 指向仓库根目录后重试"));
        }
        let pyproject_path = root.join("pyproject.toml");
        if !pyproject_path.is_file() {
            return Err(FcmdError::precondition(
                "没有找到 pyproject.toml：版本门禁要确认它没有写静态版本号",
            )
            .with_code("check.missing-version-source")
            .with_hint("用 --root 指向仓库根目录后重试"));
        }

        let mut problems = Vec::new();
        let mut checked = 0usize;

        // 1) workspace 版本源：Cargo.toml 的 [workspace.package].version
        checked += 1;
        let cargo = parse_toml(root, "Cargo.toml")?;
        let workspace_version = cargo
            .get("workspace")
            .and_then(|workspace| workspace.get("package"))
            .and_then(|package| package.get("version"))
            .and_then(|version| version.as_str());
        let detail_version = match workspace_version {
            Some(version) => format!("workspace = {version}"),
            None => {
                problems.push(Problem::new(
                    CHECK,
                    "workspace-version",
                    "Cargo.toml",
                    "缺少 [workspace.package] 的 version",
                ));
                "workspace 版本缺失".to_string()
            }
        };

        // 2) 三个 crate 必须继承 workspace 版本，禁止各自手写。
        for crate_name in CRATES {
            checked += 1;
            let rel = format!("crates/{crate_name}/Cargo.toml");
            if !root.join(&rel).is_file() {
                problems.push(Problem::new(
                    CHECK,
                    "crate-missing",
                    rel,
                    "缺少这个 crate 的 Cargo.toml",
                ));
                continue;
            }
            let manifest = parse_toml(root, &rel)?;
            let inherited = manifest
                .get("package")
                .and_then(|package| package.get("version"))
                .and_then(|version| version.get("workspace"))
                .and_then(|workspace| workspace.as_bool())
                .unwrap_or(false);
            if !inherited {
                problems.push(Problem::new(
                    CHECK,
                    "inherit",
                    rel,
                    "没有继承 version.workspace（禁止手写版本号）",
                ));
            }
        }

        // 3) pyproject 只能由 maturin 从 Cargo 读版本：dynamic=["version"] 且没有静态 version。
        checked += 1;
        let pyproject = parse_toml(root, "pyproject.toml")?;
        let project = pyproject.get("project");
        let dynamic = project
            .and_then(|project| project.get("dynamic"))
            .and_then(|dynamic| dynamic.as_array())
            .is_some_and(|items| items.iter().any(|item| item.as_str() == Some("version")));
        if !dynamic {
            problems.push(Problem::new(
                CHECK,
                "dynamic-version",
                "pyproject.toml",
                "「[project]」必须写 dynamic = [\"version\"]",
            ));
        }
        if project.and_then(|project| project.get("version")).is_some() {
            problems.push(Problem::new(
                CHECK,
                "static-version",
                "pyproject.toml",
                "「[project]」写了静态 version，会和 Cargo 版本漂开",
            ));
        }

        Ok(Outcome {
            scope: Scope::Version,
            checked,
            detail: format!(
                "{detail_version} · {} 个 crate 继承 · pyproject 动态版本",
                CRATES.len()
            ),
            problems,
            warnings: Vec::new(),
        })
    }

    fn parse_toml(root: &Path, rel: &str) -> Result<toml::Value, FcmdError> {
        let (text, _) = read_text(&root.join(rel))?;
        toml::from_str(&text).map_err(|err| {
            FcmdError::data(format!("{rel} 不是合法 TOML：{err}"))
                .with_code("check.invalid-toml")
                .with_hint("修正文件中的 TOML 语法后重试")
        })
    }
}

// ---------------------------------------------------------------- 文档里的命令

#[path = "check_commands.rs"]
mod commands;

#[cfg(test)]
mod tests {
    use super::*;

    fn render(problems: &[Problem]) -> Vec<String> {
        problems.iter().map(Problem::render).collect()
    }

    #[test]
    fn headings_need_a_space_after_hashes() {
        assert_eq!(docs::heading_text("## 标题"), Some("标题"));
        assert_eq!(docs::heading_text("####### 七级"), None);
        assert_eq!(docs::heading_text("#标题"), None);
        assert_eq!(docs::heading_text("正文"), None);
    }

    #[test]
    fn slugify_matches_github_style() {
        assert_eq!(docs::slugify("3. 命令分类与颜色"), "3-命令分类与颜色");
        assert_eq!(docs::slugify("`fcmd check` 与 CI"), "fcmd-check-与-ci");
        assert_eq!(docs::slugify("H5 / H6"), "h5-h6");
        assert_eq!(
            docs::slugify("落地状态（随实现更新）"),
            "落地状态随实现更新"
        );
    }

    #[test]
    fn fences_keep_line_numbers_and_hide_tables() {
        let text = "| a | b |\n```\n| x |\n```\n| c |\n";
        let lines = docs::strip_fences(text);
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[0], "| a | b |");
        assert_eq!(lines[1], "");
        assert_eq!(lines[2], "");
        assert_eq!(lines[3], "");
        assert_eq!(lines[4], "| c |");
    }

    #[test]
    fn column_count_only_strips_one_leading_pipe() {
        assert_eq!(docs::columns("| a | b |"), 2);
        assert_eq!(docs::columns("| a | b"), 2);
        assert_eq!(docs::columns("||"), 1);
    }

    #[test]
    fn links_skip_images_and_keep_nested_target() {
        let links = docs::links("见 [文档](../docs/guide.md#用法) 与 ![图](img/a.png)");
        let targets: Vec<&str> = links.iter().map(|(target, _)| target.as_str()).collect();
        assert_eq!(targets, vec!["../docs/guide.md#用法", "img/a.png"]);
    }

    #[test]
    fn links_reject_spaces_in_target() {
        let links = docs::links("[a](bad target.md)");
        assert!(links.is_empty());
    }

    #[test]
    fn external_links_are_ignored() {
        for target in [
            "https://example.com",
            "http://example.com",
            "mailto:a@b.c",
            "#anchor",
            "/abs/path",
            "<generated>",
        ] {
            assert!(docs::is_external(target), "{target}");
        }
        assert!(!docs::is_external("../docs/x.md"));
    }

    #[test]
    fn h_refs_need_word_boundaries() {
        let refs: Vec<String> = scan_h_refs("H1、H12 与 xH3、H4a")
            .into_iter()
            .map(|(ident, _)| ident)
            .collect();
        assert_eq!(refs, vec!["H1", "H12"]);
    }

    #[test]
    fn number_refs_accept_spaces_only_for_adr() {
        let adrs: Vec<String> = scan_number_refs("ADR 0012 与 ADR0013", "ADR", true)
            .into_iter()
            .map(|(number, _)| number)
            .collect();
        assert_eq!(adrs, vec!["0012", "0013"]);

        let specs: Vec<String> = scan_number_refs("S0001 与 S 0002", "S", false)
            .into_iter()
            .map(|(number, _)| number)
            .collect();
        assert_eq!(specs, vec!["0001"]);
    }

    #[test]
    fn spec_and_adr_file_names_are_parsed() {
        assert_eq!(
            docs::adr_number("0015-adr-command.md").as_deref(),
            Some("0015")
        );
        assert_eq!(docs::adr_number("README.md"), None);
        assert_eq!(docs::adr_number("15-short.md"), None);

        assert_eq!(
            docs::spec_number("0001-cli-contract.md").as_deref(),
            Some("0001")
        );
        assert_eq!(docs::spec_number("0001-CLI.md"), None);
        assert_eq!(docs::spec_number("0001.md"), None);
    }

    #[test]
    fn declared_spec_number_reads_the_label() {
        assert_eq!(
            docs::declared_spec_number("规格编号：S0005\n"),
            Some("0005".to_string())
        );
        assert_eq!(docs::declared_spec_number("没有这一行"), None);
    }

    #[test]
    fn make_targets_reads_case_branches() {
        let script = "case \"$CMD\" in\n  help) cmd_help ;;\n  b|build) cmd_build ;;\n  *) exit 2 ;;\nesac\n";
        let targets = constraints::make_targets(script);
        assert!(targets.contains("help"));
        assert!(targets.contains("build"));
        assert!(targets.contains("b"));
        assert!(!targets.contains("*"));
    }

    #[test]
    fn ledger_cells_strip_backticks() {
        assert_eq!(
            constraints::cells_of("| `H1` | 约束 | `make check` |"),
            vec!["H1", "约束", "make check"]
        );
        assert!(constraints::is_separator("---"));
        assert!(constraints::is_separator(":---:"));
        assert!(!constraints::is_separator("--"));
    }

    #[test]
    fn make_refs_only_take_commands() {
        assert_eq!(
            constraints::make_refs("`make check` 与 `make wheel-smoke`"),
            vec!["check", "wheel-smoke"]
        );
        assert!(constraints::make_refs("人工:审查 diff").is_empty());
    }

    #[test]
    fn doc_paths_stop_at_punctuation() {
        assert_eq!(
            constraints::doc_paths("ADR 0001、docs/adr/0001-x.md。"),
            vec!["docs/adr/0001-x.md"]
        );
        assert!(constraints::doc_paths("AGENTS.md §5").is_empty());
    }

    #[test]
    fn problems_render_without_line_when_unknown() {
        let problem = Problem::new("docs", "link", "README.md", "链接目标不存在：x.md");
        assert_eq!(
            render(&[problem]),
            ["README.md  [link] 链接目标不存在：x.md"]
        );

        let problem = Problem::new("docs", "table", "docs/a.md", "有 3 列").at(7);
        assert_eq!(render(&[problem]), ["docs/a.md:7  [table] 有 3 列"]);
    }

    #[test]
    fn adr_findings_keep_rule_phase_and_level() {
        let warning = adr_problem(&crate::tools::adr::Finding {
            level: crate::tools::adr::Level::Warn,
            rule: "commit-empty",
            file: "docs/adr/0010-x.md".to_string(),
            phase: Some("P1".to_string()),
            message: "已落地但提交列是空".to_string(),
        });
        assert_eq!(warning.check, "adr");
        assert_eq!(warning.level, "warn");
        assert_eq!(warning.phase.as_deref(), Some("P1"));
        assert_eq!(
            warning.render(),
            "docs/adr/0010-x.md P1  [commit-empty] 已落地但提交列是空"
        );

        let error = adr_problem(&crate::tools::adr::Finding {
            level: crate::tools::adr::Level::Error,
            rule: "status-missing",
            file: "docs/adr/0011-y.md".to_string(),
            phase: None,
            message: "缺少 `Status:` 行".to_string(),
        });
        assert_eq!(error.level, "error");
        assert!(error.phase.is_none());
    }

    #[test]
    fn adr_scope_reports_problems_from_the_shared_rules() {
        let root = temp_root("adr-broken");
        fs::create_dir_all(root.join("docs/adr")).expect("建 ADR 目录");
        fs::write(
            root.join("docs/adr/0001-demo.md"),
            "# ADR 0001: demo\n\n## 背景\n",
        )
        .expect("写 ADR");

        let outcome = adr_scope(&root).expect("ADR 目录存在，不该是前置条件失败");
        assert_eq!(outcome.scope.id(), "adr");
        assert_eq!(outcome.checked, 1);
        assert!(
            outcome
                .problems
                .iter()
                .any(|problem| problem.rule == "status-missing"),
            "缺 Status 要报 status-missing：{:?}",
            render(&outcome.problems)
        );
        assert!(
            outcome
                .problems
                .iter()
                .all(|problem| problem.check == "adr")
        );
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn adr_scope_without_directory_is_a_precondition() {
        let root = temp_root("adr-missing");
        fs::create_dir_all(&root).expect("建临时目录");
        let error = adr_scope(&root).expect_err("没有 docs/adr 应当是前置条件失败");
        assert_eq!(error.kind(), "precondition");
        assert!(error.to_string().contains("docs/adr"), "{error}");
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn version_scope_passes_on_inherited_versions() {
        let root = version_fixture("version-ok");
        let outcome = version::check(&root).expect("版本文件齐全，不该是前置条件失败");
        assert_eq!(outcome.scope.id(), "version");
        assert_eq!(outcome.checked, 5);
        assert!(
            outcome.problems.is_empty(),
            "{:?}",
            render(&outcome.problems)
        );
        assert!(
            outcome.detail.contains("workspace = 0.1.0"),
            "{}",
            outcome.detail
        );
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn version_scope_reports_manual_and_static_versions() {
        let root = version_fixture("version-broken");
        fs::write(
            root.join("crates/fcmd-cli/Cargo.toml"),
            "[package]\nname = \"fcmd-cli\"\nversion = \"0.1.0\"\n",
        )
        .expect("写 crate 清单");
        fs::write(
            root.join("pyproject.toml"),
            "[project]\nname = \"fcmd\"\nversion = \"0.1.0\"\n",
        )
        .expect("写 pyproject");

        let outcome = version::check(&root).expect("文件存在，不该是前置条件失败");
        let rules: Vec<&str> = outcome.problems.iter().map(|p| p.rule).collect();
        assert!(rules.contains(&"inherit"), "{rules:?}");
        assert!(rules.contains(&"dynamic-version"), "{rules:?}");
        assert!(rules.contains(&"static-version"), "{rules:?}");
        assert!(
            outcome
                .problems
                .iter()
                .all(|problem| problem.check == "version")
        );
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn version_scope_without_pyproject_is_a_precondition() {
        let root = temp_root("version-no-pyproject");
        fs::create_dir_all(&root).expect("建临时目录");
        fs::write(
            root.join("Cargo.toml"),
            "[workspace.package]\nversion = \"0.1.0\"\n",
        )
        .expect("写 Cargo.toml");
        let error = version::check(&root).expect_err("缺 pyproject 应当是前置条件失败");
        assert_eq!(error.kind(), "precondition");
        assert!(error.to_string().contains("pyproject.toml"), "{error}");
        fs::remove_dir_all(&root).ok();
    }

    fn version_fixture(name: &str) -> PathBuf {
        let root = temp_root(name);
        fs::create_dir_all(root.join("crates/fcmd-core")).expect("建 crate 目录");
        fs::create_dir_all(root.join("crates/fcmd-cli")).expect("建 crate 目录");
        fs::create_dir_all(root.join("crates/fcmd-py")).expect("建 crate 目录");
        fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"0.1.0\"\n",
        )
        .expect("写 Cargo.toml");
        for crate_name in ["fcmd-core", "fcmd-cli", "fcmd-py"] {
            fs::write(
                root.join("crates").join(crate_name).join("Cargo.toml"),
                format!("[package]\nname = \"{crate_name}\"\nversion.workspace = true\n"),
            )
            .expect("写 crate 清单");
        }
        fs::write(
            root.join("pyproject.toml"),
            "[project]\nname = \"fcmd\"\ndynamic = [\"version\"]\n",
        )
        .expect("写 pyproject.toml");
        root
    }

    /// 每个用例独占的临时根目录：名字带 pid，避免并发测试互相踩。
    fn temp_root(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("fcmd-check-{name}-{}", std::process::id()))
    }
}
