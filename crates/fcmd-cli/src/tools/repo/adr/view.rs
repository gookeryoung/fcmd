//! `fcmd adr view`：索引构建与终端 / JSON 渲染。

use super::*;

pub(super) fn run_view(ctx: &Ctx, root: &Path, dir: Option<&Path>, all: bool) -> ToolResult {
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

pub(super) fn build_view(root: &Path, dir: &Path, sources: &[Source]) -> ViewReport {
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

pub(super) fn render_view(report: &ViewReport, all: bool, printer: &Printer) -> String {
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
pub(super) fn summary_chips(printer: &Printer, summary: &Summary) -> String {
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

pub(super) fn status_style(status: &str) -> Style {
    match status {
        "Implemented" => Style::SUCCESS,
        "Accepted" => Style::fg(34),
        "Proposed" => Style::fg(33),
        _ => Style::MUTED,
    }
}

pub(super) fn status_icon(status: &str) -> &'static str {
    match status {
        "Implemented" => "✓",
        "Accepted" => "●",
        "Proposed" => "○",
        _ => "·",
    }
}

pub(super) fn short_code(code: &str) -> String {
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
