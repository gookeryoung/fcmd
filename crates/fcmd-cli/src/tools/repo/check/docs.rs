//! 文档门禁：链接、锚点、表格、引用、体积与规格标签检查。

use super::*;

const CHECK: &str = "docs";

pub(super) fn check(root: &Path) -> Result<Outcome, FcmdError> {
    let mut files: Vec<PathBuf> = Vec::new();
    let readme = root.join("README.md");
    if readme.is_file() {
        files.push(readme);
    }
    collect_markdown(&root.join("docs"), 0, &mut files)?;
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
            problems
                .push(Problem::new(CHECK, "anchor", rel, format!("锚点不存在：{target}")).at(line));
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
        let entry = entry
            .map_err(|err| FcmdError::failure(format!("无法读取目录 {}：{err}", dir.display())))?;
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
