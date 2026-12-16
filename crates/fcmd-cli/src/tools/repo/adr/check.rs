//! `fcmd adr check`：落地状态、代码落点与交接小节校验。

use super::*;

/// 校验不通过的摘要文案：JSON 与文本两个出口共用，避免两处漂移。
pub(super) fn check_message(problems: &[Finding], warnings: &[Finding]) -> String {
    format!(
        "ADR 校验未通过：{} 处问题 · {} 条警告",
        problems.len(),
        warnings.len()
    )
}

pub(super) fn run_check(ctx: &Ctx, root: &Path, dir: Option<&Path>) -> ToolResult {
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

pub(super) fn check_sources(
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

pub(super) fn check_file(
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

pub(super) fn check_anchor(
    root: &Path,
    display: &str,
    phase: &str,
    cell: &str,
    problems: &mut Vec<Finding>,
) {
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

pub(super) fn code_paths(cell: &str) -> Vec<String> {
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

pub(super) fn has_code_ext(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| CODE_EXTS.contains(&ext))
}
