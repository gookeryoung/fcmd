//! ADR 文档模型与 Markdown 解析：落地表、阶段状态与条目视图。

use super::*;

pub(super) struct Source {
    pub(super) name: String,
    pub(super) text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum PhaseState {
    NotStarted,
    InProgress,
    Landed,
    Dropped,
}

impl PhaseState {
    pub(super) fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "未开始" => Some(Self::NotStarted),
            "进行中" => Some(Self::InProgress),
            "已落地" => Some(Self::Landed),
            "未采用" => Some(Self::Dropped),
            _ => None,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::NotStarted => "未开始",
            Self::InProgress => "进行中",
            Self::Landed => "已落地",
            Self::Dropped => "未采用",
        }
    }

    /// 文本视图里的状态标记：圆点表示活跃，`✓` / `–` 表示收口。
    pub(super) fn icon(self) -> &'static str {
        match self {
            Self::InProgress => "●",
            Self::NotStarted => "○",
            Self::Landed => "✓",
            Self::Dropped => "–",
        }
    }

    pub(super) fn is_pending(self) -> bool {
        matches!(self, Self::NotStarted | Self::InProgress)
    }

    /// 排序键：正在做的排在还没排期的前面。
    pub(super) fn rank(self) -> u8 {
        match self {
            Self::InProgress => 0,
            Self::NotStarted => 1,
            Self::Landed | Self::Dropped => 2,
        }
    }

    pub(super) fn style(self) -> Style {
        match self {
            Self::InProgress => Style::fg(33),
            Self::Landed => Style::SUCCESS,
            Self::NotStarted | Self::Dropped => Style::MUTED,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub(super) struct Phase {
    pub(super) id: String,
    pub(super) state: PhaseState,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(super) code: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(super) test: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(super) commit: String,
}

#[derive(Debug, Clone)]
pub(super) struct Adr {
    pub(super) file: String,
    pub(super) number: String,
    pub(super) title: String,
    pub(super) status: String,
    pub(super) phases: Vec<Phase>,
}

#[derive(Debug, Default, Serialize)]
pub(super) struct Summary {
    pub(super) adrs: usize,
    pub(super) phases: usize,
    pub(super) landed: usize,
    pub(super) dropped: usize,
    pub(super) in_progress: usize,
    pub(super) not_started: usize,
}

#[derive(Debug, Default, Serialize)]
pub(super) struct Counts {
    pub(super) landed: usize,
    pub(super) dropped: usize,
    pub(super) in_progress: usize,
    pub(super) not_started: usize,
}

#[derive(Debug, Serialize)]
pub(super) struct AdrView {
    pub(super) file: String,
    pub(super) number: String,
    pub(super) title: String,
    pub(super) status: String,
    pub(super) counts: Counts,
    pub(super) phases: Vec<Phase>,
}

#[derive(Debug, Serialize)]
pub(super) struct Skipped {
    pub(super) file: String,
    pub(super) reason: String,
}

#[derive(Debug, Serialize)]
pub(super) struct ViewReport {
    pub(super) adr_dir: String,
    pub(super) summary: Summary,
    pub(super) adrs: Vec<AdrView>,
    pub(super) skipped: Vec<Skipped>,
}

#[derive(Debug, Default, Serialize)]
pub(crate) struct Checked {
    pub(crate) adrs: usize,
    pub(crate) phases: usize,
    pub(crate) landed: usize,
}

#[derive(Debug, Serialize)]
pub(super) struct CheckReport {
    pub(super) adr_dir: String,
    pub(super) checked: Checked,
    pub(super) problems: Vec<Finding>,
    pub(super) warnings: Vec<Finding>,
}

#[derive(Debug, Serialize)]
pub(super) struct InitReport {
    pub(super) adr_dir: String,
    pub(super) created: Vec<String>,
    pub(super) kept: Vec<String>,
}

#[derive(Debug, Serialize)]
pub(super) struct NewReport {
    pub(super) adr_dir: String,
    pub(super) file: String,
    pub(super) number: String,
    pub(super) title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) date: Option<String>,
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
    pub(super) fn new(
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

    pub(super) fn render(&self, printer: &Printer) -> String {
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

pub(super) fn resolve_dir(root: &Path, dir: Option<&Path>) -> PathBuf {
    match dir {
        Some(dir) => dir.to_path_buf(),
        None => root.join("docs").join("adr"),
    }
}

pub(super) fn load(dir: &Path) -> Result<Vec<Source>, FcmdError> {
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
pub(super) fn display_path(root: &Path, path: &Path) -> String {
    let relative = path.strip_prefix(root).unwrap_or(path);
    fcmd_core::paths::machine_path(relative)
}

/// 二级标题匹配：`## 落地状态` / `## 交接（…）`。`###` 不算。
pub(super) fn h2_heading(line: &str) -> Option<&str> {
    line.trim_start().strip_prefix("## ")
}

pub(super) fn section(text: &str, heading: &str) -> Option<String> {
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

pub(super) fn cells_of(line: &str) -> Vec<String> {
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

pub(super) fn is_separator(cells: &[String]) -> bool {
    !cells.is_empty()
        && cells.iter().all(|cell| {
            let core = cell.trim_matches(':');
            core.len() >= 3 && core.chars().all(|ch| ch == '-')
        })
}

pub(super) struct Landing {
    pub(super) has_header: bool,
    pub(super) header_ok: bool,
    pub(super) rows: Vec<Vec<String>>,
}

pub(super) fn parse_landing(text: &str) -> Landing {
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

pub(super) fn parse_status(text: &str) -> Option<String> {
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
pub(super) fn parse_title(text: &str) -> (Option<String>, String) {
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

pub(super) fn number_of(name: &str) -> Option<&str> {
    let stem = name.strip_suffix(".md")?;
    let (number, rest) = stem.split_once('-')?;
    if number.len() == 4 && number.chars().all(|ch| ch.is_ascii_digit()) && !rest.is_empty() {
        Some(number)
    } else {
        None
    }
}

pub(super) fn valid_file_name(name: &str) -> bool {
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

pub(super) fn parse_adr(file: &str, raw: &str) -> Option<Adr> {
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
