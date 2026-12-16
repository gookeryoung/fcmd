//! 改名规则：JSON 解析、单项变换与整组规则求值。

use super::*;

pub(super) fn compile_regex(pattern: &str, ignore_case: bool) -> Result<Regex, FcmdError> {
    let mut builder = RegexBuilder::new(pattern);
    builder.case_insensitive(ignore_case);
    builder.build().map_err(|err| {
        FcmdError::data(format!("无效的正则表达式 {pattern:?}: {err}"))
            .with_code("rename.invalid-regex")
            .with_hint("检查正则表达式语法后重试")
    })
}

pub(super) fn stem_of(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub(super) fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub(super) fn split_name(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(index) if index > 0 => (&name[..index], &name[index + 1..]),
        _ => (name, ""),
    }
}

pub(super) fn insert_text(stem: &str, text: &str, position: i64) -> String {
    let chars: Vec<char> = stem.chars().collect();
    let index = char_index_to_byte(stem, clamp_position(&chars, position));
    let mut result = String::with_capacity(stem.len() + text.len());
    result.push_str(&stem[..index]);
    result.push_str(text);
    result.push_str(&stem[index..]);
    result
}

pub(super) fn clamp_position(chars: &[char], position: i64) -> usize {
    if position < 0 {
        let len = chars.len() as i64;
        len.saturating_add(position).max(0) as usize
    } else {
        position.min(chars.len() as i64) as usize
    }
}

pub(super) fn char_index_to_byte(text: &str, char_index: usize) -> usize {
    text.char_indices()
        .nth(char_index)
        .map(|(index, _)| index)
        .unwrap_or(text.len())
}

pub(super) fn change_case(stem: &str, mode: CaseMode) -> String {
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

pub(super) fn parse_case_mode(value: &str) -> Option<CaseMode> {
    match value {
        "keep" => Some(CaseMode::Keep),
        "lower" => Some(CaseMode::Lower),
        "upper" => Some(CaseMode::Upper),
        "title" => Some(CaseMode::Title),
        "sentence" => Some(CaseMode::Sentence),
        _ => None,
    }
}

pub(super) fn validate_reorder_template(regex: &Regex, template: &str) -> Result<(), String> {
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

pub(super) fn expand_reorder(caps: &Captures<'_>, template: &str) -> String {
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

pub(super) fn apply_reorder(
    regex: &Regex,
    text: &str,
    template: &str,
    occurrence: usize,
) -> String {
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

pub(super) fn anchor_index(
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

pub(super) fn apply_move(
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

pub(super) fn apply_insert(text: &str, rule: &Rule) -> Result<String, FcmdError> {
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

pub(super) fn apply_replace(text: &str, rule: &Rule) -> String {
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

pub(super) fn format_counter(value: i128, digits: u32) -> String {
    format!("{:0width$}", value, width = digits as usize)
}

pub(super) fn sequence_name(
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

pub(super) fn apply_sequence(
    text: &str,
    rule: &Rule,
    position: usize,
) -> Result<String, FcmdError> {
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

pub(super) fn apply_rule(text: &str, rule: &Rule, position: usize) -> Result<String, FcmdError> {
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

pub(super) fn validate_final_name(name: &str) -> Result<String, FcmdError> {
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

pub(super) fn apply_rules(
    path: &Path,
    rules: &[Rule],
    position: usize,
) -> Result<String, FcmdError> {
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

pub(super) fn rule_error(message: impl Into<String>) -> FcmdError {
    FcmdError::data(message)
        .with_code("rename.invalid-rules")
        .with_hint("用 --rules 传入 JSON 数组或 @规则文件.json")
}

pub(super) fn get_string(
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

pub(super) fn get_bool(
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

pub(super) fn get_int(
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

pub(super) fn parse_rules_json(source: &str) -> Result<Vec<Rule>, FcmdError> {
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

pub(super) const RULE_FIELDS: &[&str] = &[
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

pub(super) fn load_rules(text: &str) -> Result<Vec<Rule>, FcmdError> {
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
