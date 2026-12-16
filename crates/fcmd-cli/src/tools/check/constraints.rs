//! 约束台账检查：CONSTRAINTS.md 与代码 / 文档引用对账。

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
                        format!("分组表列头应为「| # | 约束 | 校验 | 来源 |」，实际为「{line}」"),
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
                Problem::new(CHECK, "rule", LEDGER, format!("{first}: 「约束」列为空")).at(line_no),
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
