//! `fcmd adr`：ADR 一览、落地校验与起草。
//!
//! 视图只读、宽容（格式坏的文件跳过），校验严格（一条不满足即失败）。
//! 结论通过 `--json` 的 `error.details` 给出可定位的明细；口径见 ADR 0015。
//! 只读 `docs/adr/*.md` 与文件系统：不调 git、不联网；写入只发生在 `init` / `new`。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use fcmd_core::style::Style;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::Serialize;

pub const NAME: &str = "adr";

/// 不是 ADR 的两份说明文件。
const SKIP: [&str; 2] = ["README.md", "TEMPLATE.md"];
/// `adr init` 生成的两份文件；`adr new` 优先用目录里的模板。
const TEMPLATE_FILE: &str = "TEMPLATE.md";
const README_FILE: &str = "README.md";
/// slug 的最大长度：文件名要留在 `NNNN-` 之后还好读。
const SLUG_LIMIT: usize = 60;
/// 代码落点里认得的扩展名：与旧版 `check_adr.py` 保持一致。
const CODE_EXTS: [&str; 10] = [
    "rs", "toml", "py", "md", "yml", "yaml", "sh", "ps1", "json", "lock",
];
const LANDING: &str = "落地状态";
const HANDOVER: &str = "交接";
const LANDING_HEADER: [&str; 5] = ["期", "状态", "代码落点", "测试", "提交"];
const VALID_STATUS: [&str; 3] = ["Proposed", "Accepted", "Implemented"];
const RETIRED_STATUS: [&str; 2] = ["Superseded", "Deprecated"];
/// 文本视图里代码落点的最大显示宽度（字符）。
const CODE_LIMIT: usize = 72;

#[derive(Debug, Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct AdrArgs {
    /// 仓库根目录：代码落点相对它解析
    #[arg(long, value_name = "DIR", default_value = ".")]
    pub root: PathBuf,

    /// ADR 目录；默认 <root>/docs/adr
    #[arg(long, value_name = "DIR")]
    pub dir: Option<PathBuf>,

    /// 连已收口的 ADR 也列出来（只影响文本视图）
    #[arg(long)]
    pub all: bool,

    #[command(subcommand)]
    pub command: Option<AdrCommand>,
}

#[derive(Debug, Subcommand)]
pub enum AdrCommand {
    /// 校验落地表：Status、代码落点、提交号、交接
    Check(CheckArgs),
    /// 建目录骨架：写入 TEMPLATE.md 与 README.md（已存在则保留）
    Init(InitArgs),
    /// 按下一号新建一份 ADR 草稿
    New(NewArgs),
}

#[derive(Debug, Args)]
pub struct CheckArgs {
    /// 仓库根目录：代码落点相对它解析
    #[arg(long, value_name = "DIR", default_value = ".")]
    pub root: PathBuf,

    /// ADR 目录；默认 <root>/docs/adr
    #[arg(long, value_name = "DIR")]
    pub dir: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct InitArgs {
    /// 仓库根目录：ADR 目录相对它解析
    #[arg(long, value_name = "DIR", default_value = ".")]
    pub root: PathBuf,

    /// ADR 目录；默认 <root>/docs/adr
    #[arg(long, value_name = "DIR")]
    pub dir: Option<PathBuf>,

    /// 覆盖已存在的 TEMPLATE.md 与 README.md
    #[arg(long)]
    pub force: bool,
}

#[derive(Debug, Args)]
pub struct NewArgs {
    /// 主题：小写 kebab-case，落在 NNNN-<slug>.md
    #[arg(value_name = "SLUG")]
    pub slug: String,

    /// 仓库根目录：ADR 目录相对它解析
    #[arg(long, value_name = "DIR", default_value = ".")]
    pub root: PathBuf,

    /// ADR 目录；默认 <root>/docs/adr
    #[arg(long, value_name = "DIR")]
    pub dir: Option<PathBuf>,

    /// 标题；默认把 slug 的短横线换成空格
    #[arg(long, value_name = "TEXT")]
    pub title: Option<String>,

    /// 写入 Date 行的日期；不给就不写这一行
    #[arg(long, value_name = "YYYY-MM-DD")]
    pub date: Option<String>,
}

pub fn run(ctx: &Ctx, args: &AdrArgs) -> ToolResult {
    match &args.command {
        Some(AdrCommand::Check(check)) => run_check(ctx, &check.root, check.dir.as_deref()),
        Some(AdrCommand::Init(init)) => run_init(ctx, init),
        Some(AdrCommand::New(new)) => run_new(ctx, new),
        None => run_view(ctx, &args.root, args.dir.as_deref(), args.all),
    }
}

struct Source {
    name: String,
    text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum PhaseState {
    NotStarted,
    InProgress,
    Landed,
    Dropped,
}

impl PhaseState {
    fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "未开始" => Some(Self::NotStarted),
            "进行中" => Some(Self::InProgress),
            "已落地" => Some(Self::Landed),
            "未采用" => Some(Self::Dropped),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::NotStarted => "未开始",
            Self::InProgress => "进行中",
            Self::Landed => "已落地",
            Self::Dropped => "未采用",
        }
    }

    /// 文本视图里的状态标记：圆点表示活跃，`✓` / `–` 表示收口。
    fn icon(self) -> &'static str {
        match self {
            Self::InProgress => "●",
            Self::NotStarted => "○",
            Self::Landed => "✓",
            Self::Dropped => "–",
        }
    }

    fn is_pending(self) -> bool {
        matches!(self, Self::NotStarted | Self::InProgress)
    }

    /// 排序键：正在做的排在还没排期的前面。
    fn rank(self) -> u8 {
        match self {
            Self::InProgress => 0,
            Self::NotStarted => 1,
            Self::Landed | Self::Dropped => 2,
        }
    }

    fn style(self) -> Style {
        match self {
            Self::InProgress => Style::fg(33),
            Self::Landed => Style::SUCCESS,
            Self::NotStarted | Self::Dropped => Style::MUTED,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
struct Phase {
    id: String,
    state: PhaseState,
    #[serde(skip_serializing_if = "String::is_empty")]
    code: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    test: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    commit: String,
}

#[derive(Debug, Clone)]
struct Adr {
    file: String,
    number: String,
    title: String,
    status: String,
    phases: Vec<Phase>,
}

#[derive(Debug, Default, Serialize)]
struct Summary {
    adrs: usize,
    phases: usize,
    landed: usize,
    dropped: usize,
    in_progress: usize,
    not_started: usize,
}

#[derive(Debug, Default, Serialize)]
struct Counts {
    landed: usize,
    dropped: usize,
    in_progress: usize,
    not_started: usize,
}

#[derive(Debug, Serialize)]
struct AdrView {
    file: String,
    number: String,
    title: String,
    status: String,
    counts: Counts,
    phases: Vec<Phase>,
}

#[derive(Debug, Serialize)]
struct Skipped {
    file: String,
    reason: String,
}

#[derive(Debug, Serialize)]
struct ViewReport {
    adr_dir: String,
    summary: Summary,
    adrs: Vec<AdrView>,
    skipped: Vec<Skipped>,
}

#[derive(Debug, Default, Serialize)]
pub(crate) struct Checked {
    pub(crate) adrs: usize,
    pub(crate) phases: usize,
    pub(crate) landed: usize,
}

#[derive(Debug, Serialize)]
struct CheckReport {
    adr_dir: String,
    checked: Checked,
    problems: Vec<Finding>,
    warnings: Vec<Finding>,
}

#[derive(Debug, Serialize)]
struct InitReport {
    adr_dir: String,
    created: Vec<String>,
    kept: Vec<String>,
}

#[derive(Debug, Serialize)]
struct NewReport {
    adr_dir: String,
    file: String,
    number: String,
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    date: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Level {
    Error,
    Warn,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Finding {
    pub(crate) level: Level,
    pub(crate) rule: &'static str,
    pub(crate) file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) phase: Option<String>,
    pub(crate) message: String,
}

/// 一次 ADR 校验的结果：`fcmd adr check` 与 `fcmd check adr` 共用。
/// 只在 `tool-check` 打开时才有第二个消费者，否则是死代码（feature 矩阵会报警告）。
#[cfg(feature = "tool-check")]
pub(crate) struct Audit {
    pub(crate) checked: Checked,
    pub(crate) problems: Vec<Finding>,
    pub(crate) warnings: Vec<Finding>,
}

/// 只读校验 ADR 目录：规则与 `fcmd adr check` 完全同一份，出口各自渲染。
#[cfg(feature = "tool-check")]
pub(crate) fn audit(root: &Path, dir: Option<&Path>) -> Result<Audit, FcmdError> {
    let dir = resolve_dir(root, dir);
    let sources = load(&dir)?;
    let (problems, warnings, checked) = check_sources(root, &dir, &sources);
    Ok(Audit {
        checked,
        problems,
        warnings,
    })
}

impl Finding {
    fn new(
        level: Level,
        rule: &'static str,
        file: &str,
        phase: Option<&str>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            level,
            rule,
            file: file.to_string(),
            phase: phase.map(str::to_string),
            message: message.into(),
        }
    }

    fn render(&self, printer: &Printer) -> String {
        let phase = self.phase.as_deref().unwrap_or("—");
        format!(
            "{}  {}  [{}]  {}",
            self.file,
            printer.paint(Style::MUTED, phase),
            printer.paint(Style::MUTED, self.rule),
            self.message
        )
    }
}

// ---------------------------------------------------------------- 文件与目录

fn resolve_dir(root: &Path, dir: Option<&Path>) -> PathBuf {
    match dir {
        Some(dir) => dir.to_path_buf(),
        None => root.join("docs").join("adr"),
    }
}

fn load(dir: &Path) -> Result<Vec<Source>, FcmdError> {
    if !dir.exists() {
        return Err(FcmdError::precondition(format!(
            "找不到 ADR 目录 {}（用 --dir 指定，或先建 docs/adr）",
            dir.display()
        ))
        .with_code("adr.missing-dir")
        .with_hint("用 --dir 指定 ADR 目录，或先运行 fcmd adr init"));
    }
    if !dir.is_dir() {
        return Err(
            FcmdError::precondition(format!("{} 不是目录", dir.display()))
                .with_code("adr.invalid-dir")
                .with_hint("把 --dir 指向目录后重试"),
        );
    }

    let mut sources = Vec::new();
    let entries = std::fs::read_dir(dir)
        .map_err(|err| FcmdError::failure(format!("无法读取 {}：{err}", dir.display())))?;
    for entry in entries {
        let entry = entry
            .map_err(|err| FcmdError::failure(format!("无法读取 {}：{err}", dir.display())))?;
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.ends_with(".md") || SKIP.contains(&name.as_str()) {
            continue;
        }
        if !entry
            .file_type()
            .map(|kind| kind.is_file())
            .unwrap_or(false)
        {
            continue;
        }
        let text = std::fs::read_to_string(entry.path()).map_err(|err| {
            FcmdError::data(format!("无法以 UTF-8 读取 {name}：{err}"))
                .with_code("adr.invalid-utf8")
                .with_hint("确认文件存在且为 UTF-8 编码后重试")
        })?;
        sources.push(Source { name, text });
    }
    sources.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(sources)
}

/// 展示用路径：能相对 root 就相对，统一用 `/`。
fn display_path(root: &Path, path: &Path) -> String {
    let relative = path.strip_prefix(root).unwrap_or(path);
    fcmd_core::paths::machine_path(relative)
}

// ---------------------------------------------------------------- Markdown 解析

fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// 二级标题匹配：`## 落地状态` / `## 交接（…）`。`###` 不算。
fn h2_heading(line: &str) -> Option<&str> {
    line.trim_start().strip_prefix("## ")
}

fn section(text: &str, heading: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.iter().position(|line| {
        h2_heading(line).is_some_and(|rest| rest.trim_start().starts_with(heading))
    })?;
    let body: Vec<&str> = lines[start + 1..]
        .iter()
        .take_while(|line| h2_heading(line).is_none())
        .copied()
        .collect();
    Some(body.join("\n"))
}

fn cells_of(line: &str) -> Vec<String> {
    let trimmed = line.trim();
    let inner = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    inner
        .split('|')
        .map(|cell| {
            cell.trim()
                .replace('`', "")
                .replace("**", "")
                .trim()
                .to_string()
        })
        .collect()
}

fn is_separator(cells: &[String]) -> bool {
    !cells.is_empty()
        && cells.iter().all(|cell| {
            let core = cell.trim_matches(':');
            core.len() >= 3 && core.chars().all(|ch| ch == '-')
        })
}

struct Landing {
    has_header: bool,
    header_ok: bool,
    rows: Vec<Vec<String>>,
}

fn parse_landing(text: &str) -> Landing {
    let mut landing = Landing {
        has_header: false,
        header_ok: false,
        rows: Vec::new(),
    };
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('|') {
            continue;
        }
        let cells = cells_of(trimmed);
        if is_separator(&cells) {
            continue;
        }
        if !landing.has_header {
            landing.has_header = true;
            landing.header_ok = cells.len() >= LANDING_HEADER.len()
                && cells[..LANDING_HEADER.len()]
                    .iter()
                    .map(String::as_str)
                    .eq(LANDING_HEADER);
            continue;
        }
        landing.rows.push(cells);
    }
    landing
}

fn parse_status(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let rest = line.trim().strip_prefix("Status:")?;
        let value = rest.split_whitespace().next().unwrap_or("");
        if value.is_empty() {
            None
        } else {
            Some(value.to_string())
        }
    })
}

/// 解析一级标题：返回（标题里的编号，标题文本）。
fn parse_title(text: &str) -> (Option<String>, String) {
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix("# ") else {
            continue;
        };
        let rest = rest.trim();
        if let Some(after) = rest.strip_prefix("ADR ") {
            let digits: String = after.chars().take_while(|ch| ch.is_ascii_digit()).collect();
            let tail = after[digits.len()..].trim_start();
            let title = tail
                .strip_prefix(':')
                .or_else(|| tail.strip_prefix('：'))
                .map(|text| text.trim().to_string())
                .unwrap_or_else(|| rest.to_string());
            return (
                if digits.is_empty() {
                    None
                } else {
                    Some(digits)
                },
                title,
            );
        }
        return (None, rest.to_string());
    }
    (None, String::new())
}

fn number_of(name: &str) -> Option<&str> {
    let stem = name.strip_suffix(".md")?;
    let (number, rest) = stem.split_once('-')?;
    if number.len() == 4 && number.chars().all(|ch| ch.is_ascii_digit()) && !rest.is_empty() {
        Some(number)
    } else {
        None
    }
}

fn valid_file_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".md") else {
        return false;
    };
    let Some((number, rest)) = stem.split_once('-') else {
        return false;
    };
    number.len() == 4
        && number.chars().all(|ch| ch.is_ascii_digit())
        && !rest.is_empty()
        && !rest.starts_with('-')
        && !rest.ends_with('-')
        && !rest.contains("--")
        && rest
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
}

fn parse_adr(file: &str, raw: &str) -> Option<Adr> {
    let text = strip_bom(raw);
    let landing = parse_landing(&section(text, LANDING)?);

    let mut phases = Vec::new();
    for row in &landing.rows {
        if row.len() < 2 {
            continue;
        }
        let Some(state) = PhaseState::parse(&row[1]) else {
            continue;
        };
        phases.push(Phase {
            id: row[0].clone(),
            state,
            code: row.get(2).cloned().unwrap_or_default(),
            test: row.get(3).cloned().unwrap_or_default(),
            commit: row.get(4).cloned().unwrap_or_default(),
        });
    }

    let (declared, title) = parse_title(text);
    let number = declared
        .or_else(|| number_of(file).map(str::to_string))
        .unwrap_or_default();

    Some(Adr {
        file: file.to_string(),
        number,
        title: if title.is_empty() {
            file.to_string()
        } else {
            title
        },
        status: parse_status(text).unwrap_or_else(|| "?".to_string()),
        phases,
    })
}

// ---------------------------------------------------------------- 视图

fn run_view(ctx: &Ctx, root: &Path, dir: Option<&Path>, all: bool) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let dir = resolve_dir(root, dir);
    let sources = load(&dir)?;
    let report = build_view(root, &dir, &sources);

    if printer.is_json() {
        printer.data(&report);
    } else {
        printer.block(&render_view(&report, all, &printer));
    }
    Ok(())
}

fn build_view(root: &Path, dir: &Path, sources: &[Source]) -> ViewReport {
    let mut report = ViewReport {
        adr_dir: display_path(root, dir),
        summary: Summary::default(),
        adrs: Vec::new(),
        skipped: Vec::new(),
    };

    for source in sources {
        let Some(adr) = parse_adr(&source.name, &source.text) else {
            report.skipped.push(Skipped {
                file: display_path(root, &dir.join(&source.name)),
                reason: format!("缺少「## {LANDING}」小节"),
            });
            continue;
        };

        let mut counts = Counts::default();
        for phase in &adr.phases {
            match phase.state {
                PhaseState::Landed => counts.landed += 1,
                PhaseState::Dropped => counts.dropped += 1,
                PhaseState::InProgress => counts.in_progress += 1,
                PhaseState::NotStarted => counts.not_started += 1,
            }
        }

        report.summary.adrs += 1;
        report.summary.phases += adr.phases.len();
        report.summary.landed += counts.landed;
        report.summary.dropped += counts.dropped;
        report.summary.in_progress += counts.in_progress;
        report.summary.not_started += counts.not_started;

        report.adrs.push(AdrView {
            file: adr.file,
            number: adr.number,
            title: adr.title,
            status: adr.status,
            counts,
            phases: adr.phases,
        });
    }

    report
}

fn render_view(report: &ViewReport, all: bool, printer: &Printer) -> String {
    let summary = &report.summary;
    let mut out = String::new();

    out.push_str(&printer.paint(Style::PLAIN.bold(), &report.adr_dir));
    out.push_str(&format!(
        "  {}\n",
        printer.paint(
            Style::MUTED,
            &format!("{} 份 ADR · {} 期", summary.adrs, summary.phases)
        )
    ));

    if report.adrs.is_empty() {
        out.push_str(&format!(
            "\n{}\n",
            printer.paint(Style::MUTED, "没有 ADR（README.md 与 TEMPLATE.md 不算）")
        ));
    } else {
        out.push_str(&format!("{}\n", summary_chips(printer, summary)));
    }

    for adr in &report.adrs {
        let mut open: Vec<&Phase> = adr
            .phases
            .iter()
            .filter(|phase| phase.state.is_pending())
            .collect();
        open.sort_by_key(|phase| phase.state.rank());
        if open.is_empty() && !all {
            continue;
        }

        out.push('\n');
        out.push_str(&format!(
            "{}  {}\n",
            printer.paint(Style::MUTED, &adr.number),
            printer.paint(Style::PLAIN.bold(), &adr.title)
        ));

        let closed = adr.phases.len() - open.len();
        out.push_str(&format!(
            "      {}  ·  {}\n",
            printer.paint(
                status_style(&adr.status),
                &format!("{} {}", status_icon(&adr.status), adr.status),
            ),
            printer.paint(
                Style::MUTED,
                &format!("已收口 {closed}/{} 期", adr.phases.len())
            )
        ));

        let id_width = open
            .iter()
            .map(|phase| phase.id.chars().count())
            .max()
            .unwrap_or(0);
        for phase in open {
            let state = printer.paint(
                phase.state.style(),
                &format!("{} {}", phase.state.icon(), phase.state.label()),
            );
            let id = format!("{:<width$}", phase.id, width = id_width);
            let code = short_code(&phase.code);
            let code = if code.is_empty() {
                printer.paint(Style::MUTED, "—")
            } else {
                printer.paint(Style::fg(36), &code)
            };
            out.push_str(&format!("        {state}  {id}  {code}\n"));
        }
    }

    if !report.skipped.is_empty() {
        out.push('\n');
        out.push_str(&format!(
            "{} {}\n",
            printer.paint(Style::fg(33), "!"),
            printer.paint(
                Style::MUTED,
                &format!(
                    "跳过 {} 份格式异常（跑 `fcmd adr check` 看细节）",
                    report.skipped.len()
                )
            )
        ));
        for skipped in &report.skipped {
            out.push_str(&format!(
                "  {}  {}\n",
                skipped.file,
                printer.paint(Style::MUTED, &skipped.reason)
            ));
        }
    }

    out
}

/// 一行状态统计：先看收口，再看活跃；数量为 0 的项压暗。
fn summary_chips(printer: &Printer, summary: &Summary) -> String {
    [
        (PhaseState::Landed, summary.landed),
        (PhaseState::InProgress, summary.in_progress),
        (PhaseState::NotStarted, summary.not_started),
        (PhaseState::Dropped, summary.dropped),
    ]
    .iter()
    .map(|(state, count)| {
        let style = if *count == 0 {
            Style::MUTED
        } else {
            state.style()
        };
        printer.paint(
            style,
            &format!("{} {} {}", state.icon(), state.label(), count),
        )
    })
    .collect::<Vec<_>>()
    .join("   ")
}

fn status_style(status: &str) -> Style {
    match status {
        "Implemented" => Style::SUCCESS,
        "Accepted" => Style::fg(34),
        "Proposed" => Style::fg(33),
        _ => Style::MUTED,
    }
}

fn status_icon(status: &str) -> &'static str {
    match status {
        "Implemented" => "✓",
        "Accepted" => "●",
        "Proposed" => "○",
        _ => "·",
    }
}

fn short_code(code: &str) -> String {
    let code = code.trim();
    if code.is_empty() || code == "—" || code == "-" {
        return String::new();
    }
    let total = code.chars().count();
    let mut short: String = code.chars().take(CODE_LIMIT).collect();
    if total > CODE_LIMIT {
        short.push('…');
    }
    short
}

// ---------------------------------------------------------------- 校验

/// 校验不通过的摘要文案：JSON 与文本两个出口共用，避免两处漂移。
fn check_message(problems: &[Finding], warnings: &[Finding]) -> String {
    format!(
        "ADR 校验未通过：{} 处问题 · {} 条警告",
        problems.len(),
        warnings.len()
    )
}

fn run_check(ctx: &Ctx, root: &Path, dir: Option<&Path>) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let dir = resolve_dir(root, dir);
    let sources = load(&dir)?;
    let (problems, warnings, checked) = check_sources(root, &dir, &sources);

    if printer.is_json() {
        if problems.is_empty() {
            printer.data(&CheckReport {
                adr_dir: display_path(root, &dir),
                checked,
                problems,
                warnings,
            });
            return Ok(());
        }
        let mut details = Vec::with_capacity(problems.len() + warnings.len());
        details.extend(problems.iter().cloned());
        details.extend(warnings.iter().cloned());
        let payload = serde_json::to_value(&details)
            .map_err(|err| FcmdError::internal(format!("序列化明细失败：{err}")))?;
        return Err(FcmdError::check_failed_with_details(
            check_message(&problems, &warnings),
            payload,
        )
        .with_code("adr.check-failed")
        .with_hint("按明细修复 ADR 后重跑 fcmd adr check"));
    }

    for finding in &problems {
        printer.fail(finding.render(&printer));
    }
    for finding in &warnings {
        printer.line(format!(
            "{} {}",
            printer.paint(Style::fg(33), "!"),
            finding.render(&printer)
        ));
    }

    if problems.is_empty() {
        let warn = if warnings.is_empty() {
            printer.paint(Style::MUTED, "警告 0")
        } else {
            printer.paint(Style::fg(33), &format!("警告 {}", warnings.len()))
        };
        printer.ok(format!(
            "ADR 校验通过：{} 份 · {} 期 · 已落地 {} · {warn}",
            checked.adrs, checked.phases, checked.landed
        ));
        return Ok(());
    }

    Err(FcmdError::check_failed(check_message(&problems, &warnings))
        .with_code("adr.check-failed")
        .with_hint("按明细修复 ADR 后重跑 fcmd adr check"))
}

fn check_sources(
    root: &Path,
    dir: &Path,
    sources: &[Source],
) -> (Vec<Finding>, Vec<Finding>, Checked) {
    let mut problems = Vec::new();
    let mut warnings = Vec::new();
    let mut checked = Checked {
        adrs: sources.len(),
        ..Checked::default()
    };
    let mut numbers: HashMap<String, String> = HashMap::new();

    for source in sources {
        let display = display_path(root, &dir.join(&source.name));

        if !valid_file_name(&source.name) {
            problems.push(Finding::new(
                Level::Error,
                "file-name",
                &display,
                None,
                format!(
                    "文件名应为 NNNN-<topic>.md（四位数字 + 小写短横线），实际 {}",
                    source.name
                ),
            ));
            continue;
        }

        let number = number_of(&source.name).unwrap_or_default().to_string();
        if let Some(first) = numbers.get(&number) {
            problems.push(Finding::new(
                Level::Error,
                "number-duplicate",
                &display,
                None,
                format!("编号 {number} 与 {first} 重复"),
            ));
        } else {
            numbers.insert(number.clone(), display.clone());
        }

        let (phases, landed) = check_file(
            root,
            &source.name,
            &display,
            &source.text,
            &mut problems,
            &mut warnings,
        );
        checked.phases += phases;
        checked.landed += landed;
    }

    (problems, warnings, checked)
}

fn check_file(
    root: &Path,
    file: &str,
    display: &str,
    raw: &str,
    problems: &mut Vec<Finding>,
    warnings: &mut Vec<Finding>,
) -> (usize, usize) {
    let text = strip_bom(raw);

    let (declared, _title) = parse_title(text);
    if let (Some(declared), Some(number)) = (declared.as_deref(), number_of(file))
        && declared.parse::<u32>().ok() != number.parse::<u32>().ok()
    {
        problems.push(Finding::new(
            Level::Error,
            "title-number-mismatch",
            display,
            None,
            format!("标题编号 ADR {declared} 与文件名编号 {number} 不一致"),
        ));
    }

    let status = parse_status(text);
    match status.as_deref() {
        None => problems.push(Finding::new(
            Level::Error,
            "status-missing",
            display,
            None,
            "缺少 `Status:` 行",
        )),
        Some(value) if RETIRED_STATUS.contains(&value) => problems.push(Finding::new(
            Level::Error,
            "status-retired",
            display,
            None,
            format!("Status={value}：作废的 ADR 应直接删除，不保留"),
        )),
        Some(value) if !VALID_STATUS.contains(&value) => problems.push(Finding::new(
            Level::Error,
            "status-invalid",
            display,
            None,
            format!("Status={value} 不合法（只允许 Proposed / Accepted / Implemented）"),
        )),
        Some(_) => {}
    }

    let mut phases = 0;
    let mut landed_phases = 0;
    let mut has_in_progress = false;
    let mut has_landed = false;
    let mut all_closed = true;
    let mut landing_seen = false;

    if let Some(landing_text) = section(text, LANDING) {
        landing_seen = true;
        let landing = parse_landing(&landing_text);

        if !landing.has_header {
            problems.push(Finding::new(
                Level::Error,
                "landing-header",
                display,
                None,
                "落地状态表缺表头（| 期 | 状态 | 代码落点 | 测试 | 提交 |）",
            ));
        } else if !landing.header_ok {
            problems.push(Finding::new(
                Level::Error,
                "landing-header",
                display,
                None,
                "落地状态表头应为 | 期 | 状态 | 代码落点 | 测试 | 提交 |",
            ));
        }
        if landing.rows.is_empty() {
            problems.push(Finding::new(
                Level::Error,
                "landing-empty",
                display,
                None,
                "落地状态表没有任何期",
            ));
        }

        for row in &landing.rows {
            if row.len() < 2 {
                continue;
            }
            phases += 1;
            let phase = row[0].as_str();
            let Some(state) = PhaseState::parse(&row[1]) else {
                problems.push(Finding::new(
                    Level::Error,
                    "state-invalid",
                    display,
                    Some(phase),
                    format!(
                        "状态「{}」不合法（只允许 未开始 / 进行中 / 已落地 / 未采用）",
                        row[1]
                    ),
                ));
                all_closed = false;
                continue;
            };

            match state {
                PhaseState::InProgress => {
                    has_in_progress = true;
                    all_closed = false;
                }
                PhaseState::NotStarted => all_closed = false,
                PhaseState::Landed => {
                    has_landed = true;
                    landed_phases += 1;
                    check_anchor(
                        root,
                        display,
                        phase,
                        row.get(2).map(String::as_str).unwrap_or(""),
                        problems,
                    );
                    let commit = row.get(4).map(|cell| cell.trim()).unwrap_or("");
                    if commit.is_empty() || commit == "—" || commit == "-" {
                        problems.push(Finding::new(
                            Level::Error,
                            "commit-empty",
                            display,
                            Some(phase),
                            "已落地但「提交」列为空，应填 commit sha",
                        ));
                    }
                }
                PhaseState::Dropped => {}
            }
        }
    } else {
        problems.push(Finding::new(
            Level::Error,
            "landing-missing",
            display,
            None,
            format!("缺少「## {LANDING}」小节"),
        ));
    }

    if status.as_deref() == Some("Implemented") && has_in_progress {
        problems.push(Finding::new(
            Level::Error,
            "implemented-in-progress",
            display,
            None,
            "Status=Implemented 但仍有「进行中」的期",
        ));
    }
    if status.as_deref() == Some("Accepted") && landing_seen && all_closed && phases > 0 {
        warnings.push(Finding::new(
            Level::Warn,
            "accepted-all-landed",
            display,
            None,
            "全部期已落地或未采用，但 Status 仍是 Accepted，考虑改为 Implemented",
        ));
    }
    if status.as_deref() == Some("Proposed") && has_landed {
        warnings.push(Finding::new(
            Level::Warn,
            "proposed-has-landed",
            display,
            None,
            "Status=Proposed 但已有「已落地」的期",
        ));
    }

    match section(text, HANDOVER) {
        None => problems.push(Finding::new(
            Level::Error,
            "handover-missing",
            display,
            None,
            format!("缺少「## {HANDOVER}」小节"),
        )),
        Some(body) => {
            if !body.contains("当前阶段") {
                problems.push(Finding::new(
                    Level::Error,
                    "handover-field",
                    display,
                    None,
                    "交接小节缺「当前阶段」",
                ));
            }
            if !body.contains("下一步") {
                problems.push(Finding::new(
                    Level::Error,
                    "handover-field",
                    display,
                    None,
                    "交接小节缺「下一步」",
                ));
            }
        }
    }

    (phases, landed_phases)
}

fn check_anchor(root: &Path, display: &str, phase: &str, cell: &str, problems: &mut Vec<Finding>) {
    let paths = code_paths(cell);
    if paths.is_empty() {
        problems.push(Finding::new(
            Level::Error,
            "code-path-absent",
            display,
            Some(phase),
            "已落地但代码落点里没有可校验的路径",
        ));
        return;
    }
    for path in paths {
        if !root.join(&path).exists() {
            problems.push(Finding::new(
                Level::Error,
                "code-path-missing",
                display,
                Some(phase),
                format!("代码落点不存在 {path}"),
            ));
        }
    }
}

fn code_paths(cell: &str) -> Vec<String> {
    // 只认带已知扩展名的 token；不要求含 `/`——根目录的 `.cnb.yml` / `Cargo.toml`
    // 同样是可校验的代码落点（ADR 0015 P1 只改了 `.cnb.yml`）。
    cell.split(|ch: char| ch == '、' || ch == ',' || ch == '，' || ch.is_whitespace())
        .map(|token| {
            token
                .trim()
                .trim_matches(|ch: char| {
                    ch == '`'
                        || ch == '*'
                        || ch == '<'
                        || ch == '>'
                        || ch == '。'
                        || ch == '；'
                        || ch == ';'
                })
                .trim()
        })
        .filter(|token| !token.is_empty() && has_code_ext(token))
        .map(|token| token.trim_start_matches("./").to_string())
        .collect()
}

fn has_code_ext(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| CODE_EXTS.contains(&ext))
}

// ---------------------------------------------------------------- 起草

/// `adr init` 写出的模板；与仓库里的 `docs/adr/TEMPLATE.md` 逐字一致，由单测对齐。
const TEMPLATE_BODY: &str = r#"# ADR NNNN: <决策标题>

Status: Proposed
Date: YYYY-MM-DD
Related: <涉及的代码文件 / 相关 ADR>

## 背景

<为什么现在要做这个决策。现状是什么，问题在哪，用 `文件:行号` 标注证据。>

## 决策记录

**这张表是 ADR 存在的理由。** 「被否决项」一列必须写完——它是唯一能阻止同一话题
被反复重启的东西，也是只有当时在场的人才知道的信息。

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | <议题；整体方案选型也占一行> | <结论> | <依据> | <否决了什么，为什么> | <文件 / 端点> |

门禁：`Proposed` → `Accepted` 前本表不得有「待定」。结论只在本表出现一次，别处只引用编号。

## 不变量

跨需求长期生效、且**未来改动必须遵守**的性质。违反了就是 bug，不是「实现细节不同」。

- **I1 <不变量名>**：<判定口径，要能被测试断言>
- **I2 <不变量名>**：<判定口径>

若某条不变量需要长期硬性约束，在 `Accepted` 前登记进 `docs/CONSTRAINTS.md`，来源写 `ADR NNNN I#`。

## 方案

<目录 / 数据模型 / 接口 / 算法 / 兼容与迁移。不适用的小节保留标题写「无」，便于横向对照。>

### 兼容与迁移

<破坏性变更的影响范围、迁移步骤、回滚方式。无则写「无破坏性变更」。>

### 边界与例外

<边界条件与处理口径。>

## 测试清单

<按层列出：单元 / CLI E2E / wheel E2E / 手动验证。>

## 分期

| 期 | 内容 | 风险 |
|---|---|---|
| **P0** | <最小可用切面> | 低 |
| **P1** | <扩展> | 中 |

## 后果

- **正向**：<收益>
- **负向**：<成本 / 复杂度上升点>
- **风险与缓解**：<可选>

被否决的替代方案见「决策记录」对应行，此处不重复。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P0 | 未开始 | `<path>` | `<test path>` | — |
| P1 | 未开始 | `<path>` | `<test path>` | — |

> 状态只取「未开始 / 进行中 / 已落地 / 未采用」。标「已落地」的期必须有真实存在的代码与测试路径。

## 交接（会话结束更新）

- 当前阶段：<P?>
- 已完成：<具体>
- 下一步：<具体动作>
- 已知坑：<环境 / 测试 / 数据约束>
"#;

/// `adr init` 写出的口径文档：只说跨仓库通用的规则，不写某个仓库的落地细节。
const README_BODY: &str = r#"# ADR 索引与口径

> 决策记录（Architecture Decision Record）按编号存于本目录，文件名 `NNNN-<topic>.md`。
> 它记录「当时选了什么、否决了什么、为什么」——这部分才是半年后重新讨论同一话题时最贵的信息。

## 什么时候写

- 改 CLI 契约、配置 schema、持久化格式、分发方式或数据迁移；
- 架构或协作流程有实质分叉，且选错的代价高；
- 引入需要权衡的硬约束（体积 / 启动开销 / 跨平台）。

按仓库的变更分级决定：最高一级写 ADR，小改与常规功能写进任务描述即可。

## 状态口径

| `Status` | 含义 |
| --- | --- |
| `Proposed` | 已起草，待人工评审 |
| `Accepted` | 已评审通过，但仍有未开始的分期 |
| `Implemented` | 分期全部落地 |

不使用 `Superseded` / `Deprecated`：被替代或作废的 ADR 连同索引与引用一起删除，
追溯走 `git log`；编号不再复用。

## 新建

```bash
fcmd adr new <slug>    # 取现有最大编号 +1，按 TEMPLATE.md 落一份草稿
fcmd adr init          # 只补 TEMPLATE.md 与 README.md（已存在则保留）
```

`adr new` 优先用本目录的 `TEMPLATE.md`，没有才用内置模板；标题缺省由 slug 推出，
`Date` 只在给了 `--date YYYY-MM-DD` 时才写。

## 校验

```bash
fcmd adr check         # 接入 CI 与提交前门禁
fcmd adr               # 未落地项一览（只读，不参与门禁）
```

规则：文件名编号与标题编号一致、编号唯一、`Status` 只取三值、落地表五列、期状态只取
未开始 / 进行中 / 已落地 / 未采用；标「已落地」的期，代码落点必须真实存在且填了提交号；
交接小节必须有「当前阶段」与「下一步」。
"#;

fn run_init(ctx: &Ctx, args: &InitArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let report = prepare(&args.root, args.dir.as_deref(), args.force)?;

    if printer.is_json() {
        printer.data(&report);
        return Ok(());
    }

    if report.created.is_empty() {
        printer.ok(format!(
            "{} 已有 TEMPLATE.md 与 README.md，未改动",
            report.adr_dir
        ));
        return Ok(());
    }
    for path in &report.created {
        printer.ok(format!("写入 {path}"));
    }
    for path in &report.kept {
        printer.line(printer.paint(Style::MUTED, &format!("保留 {path}（已存在）")));
    }
    printer.line(printer.paint(Style::MUTED, "下一步：fcmd adr new <slug>"));
    Ok(())
}

/// 建目录并写入模板与口径；已存在的文件默认保留，`force` 才覆盖。
fn prepare(root: &Path, dir: Option<&Path>, force: bool) -> Result<InitReport, FcmdError> {
    let dir = resolve_dir(root, dir);
    if dir.exists() && !dir.is_dir() {
        return Err(
            FcmdError::precondition(format!("{} 不是目录", dir.display()))
                .with_code("adr.invalid-dir")
                .with_hint("把 --dir 指向目录后重试"),
        );
    }
    std::fs::create_dir_all(&dir).map_err(|err| {
        FcmdError::precondition(format!("无法创建 {}：{err}", dir.display()))
            .with_code("adr.write-failed")
            .with_hint("检查目标目录权限后重试")
    })?;

    let mut report = InitReport {
        adr_dir: display_path(root, &dir),
        created: Vec::new(),
        kept: Vec::new(),
    };
    for (name, body) in [(TEMPLATE_FILE, TEMPLATE_BODY), (README_FILE, README_BODY)] {
        let path = dir.join(name);
        if path.exists() && !force {
            report.kept.push(display_path(root, &path));
            continue;
        }
        fcmd_core::fsutil::write_atomic(&path, body.as_bytes()).map_err(|err| {
            let message = format!("无法写入 {}：{err}", path.display());
            if err.is_symlink_precondition() {
                FcmdError::precondition(message)
                    .with_code("adr.write-failed")
                    .with_hint("检查目标路径的符号链接后重试")
            } else {
                FcmdError::failure(message)
                    .with_code("adr.write-failed")
                    .with_hint("检查目标目录权限与占用后重试")
            }
        })?;
        report.created.push(display_path(root, &path));
    }
    Ok(report)
}

fn run_new(ctx: &Ctx, args: &NewArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let report = create_draft(
        &args.root,
        args.dir.as_deref(),
        &args.slug,
        args.title.as_deref(),
        args.date.as_deref(),
    )?;

    if printer.is_json() {
        printer.data(&report);
        return Ok(());
    }
    printer.ok(format!(
        "新建 {}（ADR {} · {}）",
        report.file, report.number, report.title
    ));
    if report.date.is_none() {
        printer.line(printer.paint(
            Style::MUTED,
            "未写 Date 行：需要时补一行 Date: YYYY-MM-DD（不给 --date 就不猜本地时区）",
        ));
    }
    printer.line(printer.paint(
        Style::MUTED,
        "下一步：写背景与决策记录，再跑 fcmd adr check",
    ));
    Ok(())
}

/// 取下一号落一份草稿：模板优先用目录里的，标题缺省由 slug 推。
fn create_draft(
    root: &Path,
    dir: Option<&Path>,
    slug: &str,
    title: Option<&str>,
    date: Option<&str>,
) -> Result<NewReport, FcmdError> {
    let slug = slug.trim();
    if !valid_slug(slug) {
        return Err(FcmdError::data(format!(
            "slug「{slug}」不合法：只允许小写字母、数字与单个短横线（如 release-command）"
        ))
        .with_code("adr.invalid-slug")
        .with_hint("slug 只用小写字母、数字和单个短横线（如 release-command）"));
    }

    let date = match date {
        Some(text) if valid_date(text.trim()) => Some(text.trim().to_string()),
        Some(text) => {
            return Err(
                FcmdError::data(format!("--date 应为 YYYY-MM-DD，实际 {}", text.trim()))
                    .with_code("adr.invalid-date")
                    .with_hint("--date 使用 YYYY-MM-DD 格式"),
            );
        }
        None => None,
    };

    let dir = resolve_dir(root, dir);
    if !dir.is_dir() {
        return Err(FcmdError::precondition(format!(
            "找不到 ADR 目录 {}（先跑 fcmd adr init）",
            dir.display()
        ))
        .with_code("adr.missing-dir")
        .with_hint("先运行 fcmd adr init"));
    }

    let number = format!("{:04}", next_number(&dir)?);
    let title = title
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| slug.replace('-', " "));
    let path = dir.join(format!("{number}-{slug}.md"));
    if path.exists() {
        return Err(FcmdError::precondition(format!(
            "{} 已存在，换个 slug",
            display_path(root, &path)
        ))
        .with_code("adr.file-exists")
        .with_hint("换一个 slug 后重试"));
    }

    let template = std::fs::read_to_string(dir.join(TEMPLATE_FILE))
        .ok()
        .filter(|text| !text.trim().is_empty())
        .unwrap_or_else(|| TEMPLATE_BODY.to_string());
    let body = render_template(&template, &number, &title, date.as_deref());
    fcmd_core::fsutil::write_atomic(&path, body.as_bytes()).map_err(|err| {
        let message = format!("无法写入 {}：{err}", path.display());
        if err.is_symlink_precondition() {
            FcmdError::precondition(message)
                .with_code("adr.write-failed")
                .with_hint("检查目标路径的符号链接后重试")
        } else {
            FcmdError::failure(message)
                .with_code("adr.write-failed")
                .with_hint("检查目标目录权限与占用后重试")
        }
    })?;

    Ok(NewReport {
        adr_dir: display_path(root, &dir),
        file: display_path(root, &path),
        number,
        title,
        date,
    })
}

/// 下一号：现有 `NNNN-*.md` 的最大编号 + 1，从 0001 起。
fn next_number(dir: &Path) -> Result<u32, FcmdError> {
    let mut max = 0u32;
    let entries = std::fs::read_dir(dir)
        .map_err(|err| FcmdError::failure(format!("无法读取 {}：{err}", dir.display())))?;
    for entry in entries {
        let entry = entry
            .map_err(|err| FcmdError::failure(format!("无法读取 {}：{err}", dir.display())))?;
        let name = entry.file_name().to_string_lossy().to_string();
        if let Some(number) = number_of(&name).and_then(|text| text.parse::<u32>().ok()) {
            max = max.max(number);
        }
    }
    if max >= 9999 {
        return Err(FcmdError::data("ADR 编号已用到 9999，无法再分配")
            .with_code("adr.number-exhausted")
            .with_hint("ADR 编号已到上限，需调整编号方案"));
    }
    Ok(max + 1)
}

fn valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= SLUG_LIMIT
        && !slug.starts_with('-')
        && !slug.ends_with('-')
        && !slug.contains("--")
        && slug
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
}

/// 只校验形状与范围：日期算术归 `fcmd date`，这里不重复实现日历。
fn valid_date(text: &str) -> bool {
    if !text.is_ascii() || text.len() != 10 {
        return false;
    }
    let parts: Vec<&str> = text.split('-').collect();
    if parts.len() != 3
        || parts[0].len() != 4
        || parts[1].len() != 2
        || parts[2].len() != 2
        || parts[0].parse::<u32>().is_err()
    {
        return false;
    }
    let (Ok(month), Ok(day)) = (parts[1].parse::<u32>(), parts[2].parse::<u32>()) else {
        return false;
    };
    (1..=12).contains(&month) && (1..=31).contains(&day)
}

/// 用模板生成正文：替换编号与标题，按需补 / 去 `Date` 行。
fn render_template(template: &str, number: &str, title: &str, date: Option<&str>) -> String {
    let mut out = String::new();
    let mut titled = false;
    for line in template.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("Date:") {
            if let Some(date) = date {
                out.push_str(&format!("Date: {date}\n"));
            }
            continue;
        }
        if !titled && trimmed.starts_with("# ADR ") {
            out.push_str(&line.replace("NNNN", number).replace("<决策标题>", title));
            out.push('\n');
            titled = true;
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    if !titled {
        out.insert_str(0, &format!("# ADR {number}: {title}\n\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# ADR 0001: 示例决策\n\nStatus: Accepted\n\n## 落地状态\n\n| 期 | 状态 | 代码落点 | 测试 | 提交 |\n| --- | --- | --- | --- | --- |\n| P0 | 已落地 | `src/lib.rs` | `tests/a.rs` | `abc1234` |\n| P1 | 未开始 | `src/lib.rs` | — | — |\n\n## 交接\n\n- 当前阶段：P1\n- 下一步：实现\n";

    fn temp_root(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("fcmd-adr-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src")).expect("建目录");
        std::fs::write(root.join("src/lib.rs"), "").expect("写文件");
        root
    }

    fn source(name: &str, text: &str) -> Source {
        Source {
            name: name.to_string(),
            text: text.to_string(),
        }
    }

    #[test]
    fn parses_phases_and_title() {
        let adr = parse_adr("0001-demo.md", SAMPLE).expect("应能解析");
        assert_eq!(adr.number, "0001");
        assert_eq!(adr.title, "示例决策");
        assert_eq!(adr.status, "Accepted");
        assert_eq!(adr.phases.len(), 2);
        assert_eq!(adr.phases[0].state, PhaseState::Landed);
        assert_eq!(adr.phases[1].state, PhaseState::NotStarted);
    }

    #[test]
    fn tolerates_bom_and_crlf() {
        let text = format!("\u{feff}{}", SAMPLE.replace('\n', "\r\n"));
        assert!(parse_adr("0001-demo.md", &text).is_some());
    }

    #[test]
    fn section_stops_at_next_h2() {
        // 三级标题属于当前二级小节，只有下一个 `##` 才结束。
        let text = "## 落地状态\n\n| 期 | 状态 |\n\n### 子节\n\n## 交接\n";
        let body = section(text, LANDING).expect("应找到小节");
        assert!(body.contains("| 期 | 状态 |"));
        assert!(body.contains("### 子节"));
        assert!(!body.contains("交接"));
    }

    #[test]
    fn missing_landing_is_skipped_in_view() {
        assert!(parse_adr("0001-demo.md", "# ADR 0001: x\n\nStatus: Proposed\n").is_none());
    }

    #[test]
    fn clean_adr_has_no_findings() {
        let root = temp_root("clean");
        let sources = vec![source("0001-demo.md", SAMPLE)];
        let (problems, warnings, checked) = check_sources(&root, &root.join("docs/adr"), &sources);
        assert!(problems.is_empty(), "问题：{problems:?}");
        assert!(warnings.is_empty());
        assert_eq!(checked.phases, 2);
        assert_eq!(checked.landed, 1);
    }

    fn check_ctx(root: &Path) -> Ctx {
        Ctx::without_config_in(
            root.join("home"),
            true,
            false,
            0,
            Some(fcmd_core::ColorMode::Never),
        )
    }

    #[test]
    fn check_reports_check_failed_when_problems_found() {
        let root = temp_root("check-failed");
        let dir = root.join("docs/adr");
        std::fs::create_dir_all(&dir).expect("建 ADR 目录");
        // 两条错误：代码落点不存在、已落地但提交为空。
        std::fs::write(
            dir.join("0001-demo.md"),
            "# ADR 0001: 示例\n\nStatus: Accepted\n\n## 落地状态\n\n\
             | 期 | 状态 | 代码落点 | 测试 | 提交 |\n| --- | --- | --- | --- | --- |\n\
             | P0 | 已落地 | `src/missing.rs` | — | — |\n\n## 交接\n\n- 当前阶段：P0\n- 下一步：修\n",
        )
        .expect("写 ADR");

        let err = run_check(&check_ctx(&root), &root, None).expect_err("有 error 级问题应失败");
        assert_eq!(err.exit_code(), fcmd_core::ExitCode::CheckFailed);
        assert_eq!(err.kind(), "check_failed");
        assert!(
            err.details().is_some_and(|details| details.is_array()),
            "明细应是数组"
        );
    }

    #[test]
    fn check_passes_when_only_warnings() {
        let root = temp_root("check-warn");
        let dir = root.join("docs/adr");
        std::fs::create_dir_all(&dir).expect("建 ADR 目录");
        // 全部期未开始但 Status 已是 Accepted：只有一条 warning，不改变退出码。
        std::fs::write(
            dir.join("0002-warn.md"),
            "# ADR 0002: 只有警告\n\nStatus: Accepted\n\n## 落地状态\n\n\
             | 期 | 状态 | 代码落点 | 测试 | 提交 |\n| --- | --- | --- | --- | --- |\n\
             | P0 | 未开始 | — | — | — |\n\n## 交接\n\n- 当前阶段：P0\n- 下一步：实现\n",
        )
        .expect("写 ADR");

        run_check(&check_ctx(&root), &root, None).expect("只有警告应通过");
    }

    #[test]
    fn missing_anchor_and_commit_are_reported() {
        let root = temp_root("broken");
        let text = SAMPLE
            .replace("`src/lib.rs`", "`src/missing.rs`")
            .replace("| `abc1234` |", "| — |");
        let sources = vec![source("0001-demo.md", &text)];
        let (problems, _, _) = check_sources(&root, &root.join("docs/adr"), &sources);
        let rules: Vec<&str> = problems.iter().map(|finding| finding.rule).collect();
        assert!(rules.contains(&"code-path-missing"), "实际：{rules:?}");
        assert!(rules.contains(&"commit-empty"), "实际：{rules:?}");
    }

    #[test]
    fn file_name_and_number_rules() {
        let root = temp_root("names");
        let first = SAMPLE.replace("ADR 0001", "ADR 0002");
        let second = first.clone();
        let sources = vec![
            source("demo.md", SAMPLE),
            source("0002-first.md", &first),
            source("0002-second.md", &second),
        ];
        let (problems, _, _) = check_sources(&root, &root.join("docs/adr"), &sources);
        let rules: Vec<&str> = problems.iter().map(|finding| finding.rule).collect();
        assert!(rules.contains(&"file-name"), "实际：{rules:?}");
        assert!(rules.contains(&"number-duplicate"), "实际：{rules:?}");
    }

    #[test]
    fn implemented_with_in_progress_is_error() {
        let root = temp_root("implemented");
        let text = SAMPLE
            .replace("Status: Accepted", "Status: Implemented")
            .replace("| P1 | 未开始 |", "| P1 | 进行中 |");
        let sources = vec![source("0001-demo.md", &text)];
        let (problems, _, _) = check_sources(&root, &root.join("docs/adr"), &sources);
        assert!(
            problems
                .iter()
                .any(|finding| finding.rule == "implemented-in-progress")
        );
    }

    #[test]
    fn missing_handover_is_error() {
        let root = temp_root("handover");
        let text = SAMPLE.replace("## 交接", "## 备注");
        let sources = vec![source("0001-demo.md", &text)];
        let (problems, _, _) = check_sources(&root, &root.join("docs/adr"), &sources);
        assert!(
            problems
                .iter()
                .any(|finding| finding.rule == "handover-missing")
        );
    }

    #[test]
    fn title_number_mismatch_is_error() {
        let root = temp_root("title");
        let text = SAMPLE.replace("ADR 0001", "ADR 0002");
        let sources = vec![source("0001-demo.md", &text)];
        let (problems, _, _) = check_sources(&root, &root.join("docs/adr"), &sources);
        assert!(
            problems
                .iter()
                .any(|finding| finding.rule == "title-number-mismatch")
        );
    }

    #[test]
    fn code_paths_ignore_prose_and_directories() {
        let paths = code_paths("`crates/fcmd-cli/src/tools/adr.rs`、`docs/adr` 与说明");
        assert_eq!(paths, vec!["crates/fcmd-cli/src/tools/adr.rs"]);
    }

    #[test]
    fn code_paths_accept_root_files() {
        // 根目录文件没有 `/`，但仍是可校验的落点（P1 只改 `.cnb.yml`）。
        let paths = code_paths("`.cnb.yml`、`Cargo.toml` 与说明");
        assert_eq!(paths, vec![".cnb.yml", "Cargo.toml"]);
    }

    #[test]
    fn view_text_has_summary_status_and_aligned_phase_rows() {
        let ctx = Ctx {
            home: PathBuf::from("."),
            json: false,
            quiet: false,
            verbosity: 0,
            color: false,
        };
        let printer = Printer::new(&ctx, NAME);
        let report = ViewReport {
            adr_dir: "docs/adr".to_string(),
            summary: Summary {
                adrs: 1,
                phases: 2,
                landed: 1,
                dropped: 0,
                in_progress: 0,
                not_started: 1,
            },
            adrs: vec![AdrView {
                file: "0001-demo.md".to_string(),
                number: "0001".to_string(),
                title: "示例决策".to_string(),
                status: "Accepted".to_string(),
                counts: Counts {
                    landed: 1,
                    dropped: 0,
                    in_progress: 0,
                    not_started: 1,
                },
                phases: vec![
                    Phase {
                        id: "P0".to_string(),
                        state: PhaseState::Landed,
                        code: "src/lib.rs".to_string(),
                        test: String::new(),
                        commit: "abc1234".to_string(),
                    },
                    Phase {
                        id: "P1".to_string(),
                        state: PhaseState::NotStarted,
                        code: "src/lib.rs".to_string(),
                        test: String::new(),
                        commit: String::new(),
                    },
                ],
            }],
            skipped: Vec::new(),
        };

        let text = render_view(&report, false, &printer);
        assert!(text.starts_with("docs/adr  1 份 ADR · 2 期\n"));
        assert!(text.contains("✓ 已落地 1"));
        assert!(text.contains("○ 未开始 1"));
        assert!(text.contains("0001  示例决策"));
        assert!(text.contains("● Accepted  ·  已收口 1/2 期"));
        assert!(
            text.contains("        ○ 未开始  P1  src/lib.rs"),
            "期行未按预期对齐：\n{text}"
        );
        assert!(!text.contains('\u{1b}'));
    }

    #[test]
    fn slug_rules_match_file_names() {
        for good in ["release-command", "adr", "p2", "x1-y2"] {
            assert!(valid_slug(good), "{good} 应合法");
        }
        for bad in ["", "-x", "x-", "a--b", "Release", "a_b", "中文", "a b"] {
            assert!(!valid_slug(bad), "{bad} 应不合法");
        }
    }

    #[test]
    fn date_requires_strict_shape() {
        assert!(valid_date("2026-12-15"));
        for bad in [
            "2026-13-01",
            "2026-00-10",
            "2026-1-5",
            "2026/12/15",
            "２０２６-１２-１５",
            "",
        ] {
            assert!(!valid_date(bad), "{bad} 应不合法");
        }
    }

    #[test]
    fn next_number_starts_at_one_and_ignores_other_docs() {
        let root = temp_root("number");
        let dir = root.join("docs/adr");
        std::fs::create_dir_all(&dir).expect("建 ADR 目录");
        assert_eq!(next_number(&dir).expect("空目录应从 1 起"), 1);

        std::fs::write(dir.join("0007-seven.md"), "").expect("写 ADR");
        std::fs::write(dir.join("README.md"), "").expect("写说明");
        std::fs::write(dir.join("notes.md"), "").expect("写笔记");
        assert_eq!(next_number(&dir).expect("应取最大编号 +1"), 8);
    }

    #[test]
    fn init_writes_skeleton_and_keeps_existing_files() {
        let root = temp_root("skeleton");

        let first = prepare(&root, None, false).expect("应能建骨架");
        assert_eq!(
            first.created,
            vec!["docs/adr/TEMPLATE.md", "docs/adr/README.md"]
        );
        assert!(first.kept.is_empty());

        let second = prepare(&root, None, false).expect("重复 init 应成功");
        assert!(second.created.is_empty(), "第二次不应重写：{second:?}");
        assert_eq!(second.kept.len(), 2);

        let forced = prepare(&root, None, true).expect("--force 应成功");
        assert_eq!(forced.created.len(), 2);
    }

    #[test]
    fn new_draft_is_check_clean_and_numbers_increment() {
        let root = temp_root("draft");
        prepare(&root, None, false).expect("建骨架");

        let first = create_draft(&root, None, "release-command", None, None).expect("应能落草稿");
        assert_eq!(first.number, "0001");
        assert_eq!(first.file, "docs/adr/0001-release-command.md");
        assert_eq!(first.title, "release command");
        assert_eq!(first.date, None);

        let path = root.join("docs/adr/0001-release-command.md");
        let text = std::fs::read_to_string(&path).expect("读草稿");
        assert!(text.starts_with("# ADR 0001: release command\n"), "{text}");
        assert!(!text.contains("Date:"), "没给 --date 不应写 Date：\n{text}");
        assert!(text.contains("Status: Proposed"));

        let dir = root.join("docs/adr");
        let sources = load(&dir).expect("读 ADR 目录");
        let (problems, warnings, checked) = check_sources(&root, &dir, &sources);
        assert!(problems.is_empty(), "新草稿应通过结构校验：{problems:?}");
        assert!(warnings.is_empty(), "警告：{warnings:?}");
        assert_eq!(checked.adrs, 1);

        let second = create_draft(
            &root,
            None,
            "next-one",
            Some("下一件事"),
            Some("2026-12-15"),
        )
        .expect("第二份");
        assert_eq!(second.number, "0002");
        assert_eq!(second.title, "下一件事");
        let text = std::fs::read_to_string(root.join("docs/adr/0002-next-one.md")).expect("读草稿");
        assert!(text.contains("# ADR 0002: 下一件事\n"));
        assert!(text.contains("Date: 2026-12-15\n"));
    }

    #[test]
    fn new_rejects_bad_slug_and_date() {
        let root = temp_root("reject");
        prepare(&root, None, false).expect("建骨架");

        let slug = create_draft(&root, None, "Bad_Slug", None, None).expect_err("slug 应被拒");
        assert_eq!(slug.exit_code(), fcmd_core::ExitCode::Data);

        let date =
            create_draft(&root, None, "ok", None, Some("2026-13-01")).expect_err("日期应被拒");
        assert_eq!(date.exit_code(), fcmd_core::ExitCode::Data);
    }

    #[test]
    fn new_requires_existing_directory() {
        let root = temp_root("no-dir");
        let err = create_draft(&root, None, "demo", None, None).expect_err("缺目录应失败");
        assert_eq!(err.exit_code(), fcmd_core::ExitCode::Precondition);
    }

    #[test]
    fn render_template_adds_title_when_missing() {
        let text = render_template("Status: Proposed\n", "0009", "foo", None);
        assert!(
            text.starts_with("# ADR 0009: foo\n\nStatus: Proposed\n"),
            "{text}"
        );
    }

    #[test]
    fn embedded_template_matches_repo_doc() {
        // 模板有两份（源码常量 + docs/adr/TEMPLATE.md）；这条测试防止它们漂移。
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/adr/TEMPLATE.md");
        let text = std::fs::read_to_string(&path).expect("读取 docs/adr/TEMPLATE.md");
        assert_eq!(text.replace("\r\n", "\n"), TEMPLATE_BODY);
    }
}
