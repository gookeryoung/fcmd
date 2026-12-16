//! 项目 `.env` 文件的安全读写（ADR 0030）。
//!
//! 只支持可逆的安全子集：空行、`#` 注释、可选 `export ` 前缀、`KEY=VALUE`、
//! 单双引号与基本转义；`${VAR}` 与 `$(...)` 按字面保存，不插值、不执行。
//! 写入通过逐行编辑保留注释、空行、键顺序、BOM 与 CRLF / LF。

use crate::error::FcmdError;
use crate::textfile::TextFile;

/// 一条键值记录在文件里的出现位置（`line` 为去掉 BOM 后的 0 起行号）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub key: String,
    pub value: String,
    pub export: bool,
    pub line: usize,
}

/// 解析后的 `.env` 文档：保留所有出现，包括重复键。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Document {
    pub entries: Vec<Entry>,
}

impl Document {
    /// 最后一次出现的键值对（重复键后出现者生效）。
    pub fn get(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().rev().find(|entry| entry.key == key)
    }

    /// 有效键值列表：按首次出现顺序；重复键的值取最后一次出现。
    pub fn effective(&self) -> Vec<&Entry> {
        let mut out: Vec<&Entry> = Vec::new();
        for entry in &self.entries {
            if let Some(existing) = out.iter_mut().find(|item| item.key == entry.key) {
                *existing = entry;
            } else {
                out.push(entry);
            }
        }
        out
    }
}

fn invalid_line(source: &str, line: usize, reason: &str) -> FcmdError {
    FcmdError::data(format!(
        "{source} 第 {} 行不是合法 dotenv：{reason}",
        line + 1
    ))
    .with_code("env.invalid-line")
    .with_hint("修正该行的 dotenv 写法后重试")
}

/// 键名限定 `[A-Za-z_][A-Za-z0-9_]*`。
pub fn is_valid_key(key: &str) -> bool {
    let mut bytes = key.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return false;
    }
    bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

pub fn validate_key(key: &str) -> Result<(), FcmdError> {
    if is_valid_key(key) {
        Ok(())
    } else {
        Err(FcmdError::data(format!(
            "键名不合法：{key:?}（必须匹配 [A-Za-z_][A-Za-z0-9_]*）"
        ))
        .with_code("env.invalid-key")
        .with_hint("键名只允许字母、数字和下划线，且不能以数字开头"))
    }
}

pub fn validate_value(value: &str) -> Result<(), FcmdError> {
    if value.contains(['\r', '\n', '\0']) {
        Err(FcmdError::data("值不能包含换行、回车或 NUL")
            .with_code("env.invalid-value")
            .with_hint("改成不含换行、回车或 NUL 的单行值后重试"))
    } else {
        Ok(())
    }
}

/// 解析整份 `.env` 文本；任何一行不合法都带行号报错。
pub fn parse(source: &str, text: &str) -> Result<Document, FcmdError> {
    let body = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut entries = Vec::new();
    for (index, raw_line) in body.lines().enumerate() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut rest = trimmed;
        let mut export = false;
        let export_tail = rest.strip_prefix("export").filter(|after| {
            after
                .chars()
                .next()
                .is_some_and(|ch| ch == ' ' || ch == '\t')
        });
        if let Some(after) = export_tail {
            export = true;
            rest = after.trim_start();
        }
        let Some((raw_key, raw_value)) = rest.split_once('=') else {
            return Err(invalid_line(source, index, "缺少 ="));
        };
        let key = raw_key.trim();
        if !is_valid_key(key) {
            return Err(invalid_line(source, index, &format!("键名不合法：{key:?}")));
        }
        let raw_value = raw_value.trim_start();
        let value = if let Some(after) = raw_value.strip_prefix('\'') {
            let Some(end) = after.find('\'') else {
                return Err(invalid_line(source, index, "单引号没有闭合"));
            };
            let trailing = after[end + 1..].trim();
            if !trailing.is_empty() && !trailing.starts_with('#') {
                return Err(invalid_line(source, index, "单引号后有多余内容"));
            }
            after[..end].to_string()
        } else if let Some(tail) = raw_value.strip_prefix('"') {
            let mut out = String::new();
            let mut chars = tail.char_indices();
            let mut closed = None;
            while let Some((offset, ch)) = chars.next() {
                if ch == '"' {
                    closed = Some(offset + 1);
                    break;
                }
                if ch == '\\' {
                    if let Some((_, next)) = chars.next() {
                        match next {
                            '\\' => out.push('\\'),
                            '"' => out.push('"'),
                            '\'' => out.push('\''),
                            't' => out.push('\t'),
                            other => {
                                out.push('\\');
                                out.push(other);
                            }
                        }
                    } else {
                        return Err(invalid_line(
                            source,
                            index,
                            "双引号字符串结尾多了一个反斜杠",
                        ));
                    }
                } else {
                    out.push(ch);
                }
            }
            let Some(end) = closed else {
                return Err(invalid_line(source, index, "双引号没有闭合"));
            };
            let trailing = tail[end..].trim();
            if !trailing.is_empty() && !trailing.starts_with('#') {
                return Err(invalid_line(source, index, "双引号后有多余内容"));
            }
            out
        } else {
            let mut cut = raw_value.len();
            for (offset, ch) in raw_value.char_indices() {
                if ch == '#'
                    && (offset == 0
                        || raw_value[..offset]
                            .chars()
                            .next_back()
                            .is_some_and(char::is_whitespace))
                {
                    cut = offset;
                    break;
                }
            }
            raw_value[..cut].trim_end().to_string()
        };
        if value.contains('\0') || value.contains('\r') || value.contains('\n') {
            return Err(invalid_line(source, index, "值不能包含换行、回车或 NUL"));
        }
        entries.push(Entry {
            key: key.to_string(),
            value,
            export,
            line: index,
        });
    }
    Ok(Document { entries })
}

/// 把值编码为可写回文本的形式：含空白、引号、`#`、反斜杠或控制字符时加双引号。
pub fn encode_value(value: &str) -> String {
    let needs_quote = value
        .chars()
        .any(|ch| ch.is_whitespace() || ch.is_control() || matches!(ch, '"' | '\'' | '#' | '\\'));
    if !needs_quote {
        return value.to_string();
    }
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// 渲染一行（不含换行）；调用方应先校验键名与值。
pub fn render_line(key: &str, value: &str, export: bool) -> String {
    format!(
        "{}{}={}",
        if export { "export " } else { "" },
        key,
        encode_value(value)
    )
}

/// 计划一次 `set`：返回更新后的文本与是否有实际变化；不写盘。
pub fn set_text(
    source: &str,
    original: &str,
    key: &str,
    value: &str,
) -> Result<(String, bool), FcmdError> {
    validate_key(key)?;
    validate_value(value)?;
    let document = parse(source, original)?;
    let mut doc = TextFile::parse(original);
    let matches: Vec<&Entry> = document
        .entries
        .iter()
        .filter(|entry| entry.key == key)
        .collect();
    let line = matches
        .first()
        .map(|entry| render_line(key, value, entry.export))
        .unwrap_or_else(|| render_line(key, value, false));
    if let Some(first) = matches.first() {
        doc.lines[first.line] = line;
        for entry in matches.iter().skip(1).rev() {
            doc.lines.remove(entry.line);
        }
    } else {
        doc.lines.push(line);
    }
    let updated = doc.render();
    let changed = updated != original;
    Ok((updated, changed))
}

/// 计划一次 `unset`：删除所有同名行，返回更新后的文本与是否删除了键；不写盘。
pub fn unset_text(source: &str, original: &str, key: &str) -> Result<(String, bool), FcmdError> {
    validate_key(key)?;
    let document = parse(source, original)?;
    let mut lines: Vec<usize> = document
        .entries
        .iter()
        .filter(|entry| entry.key == key)
        .map(|entry| entry.line)
        .collect();
    if lines.is_empty() {
        return Ok((original.to_string(), false));
    }
    let mut doc = TextFile::parse(original);
    lines.sort_unstable();
    for index in lines.into_iter().rev() {
        doc.lines.remove(index);
    }
    Ok((doc.render(), true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_comments_blank_export_quotes_and_escapes() {
        let text = "\u{feff}# 注释\n\nA=one\n\nexport B='two words'\nC=\"line\\t\\\"quoted\\\" \\\\ ok\"\nD=value # comment\nE=a#b\n";
        let doc = parse(".env", text).expect("合法 dotenv");
        let values: Vec<(&str, &str)> = doc
            .effective()
            .iter()
            .map(|entry| (entry.key.as_str(), entry.value.as_str()))
            .collect();
        assert_eq!(
            values,
            vec![
                ("A", "one"),
                ("B", "two words"),
                ("C", "line\t\"quoted\" \\ ok"),
                ("D", "value"),
                ("E", "a#b"),
            ]
        );
        assert!(doc.get("B").unwrap().export);
        assert!(!doc.get("A").unwrap().export);
    }

    #[test]
    fn keeps_variable_syntax_literal() {
        let doc = parse(".env", "A=${HOME}\nB=$(whoami)\n").expect("字面保存");
        assert_eq!(doc.get("A").unwrap().value, "${HOME}");
        assert_eq!(doc.get("B").unwrap().value, "$(whoami)");
        assert_eq!(render_line("A", "${HOME}", false), "A=${HOME}",);
        assert_eq!(render_line("B", "$(whoami)", false), "B=$(whoami)");
    }

    #[test]
    fn duplicate_keys_last_wins_and_keeps_first_order() {
        let doc = parse(".env", "A=1\nB=2\nA=3\n").expect("重复键");
        assert_eq!(doc.get("A").unwrap().value, "3");
        let effective: Vec<&str> = doc
            .effective()
            .iter()
            .map(|entry| entry.key.as_str())
            .collect();
        assert_eq!(effective, vec!["A", "B"]);
        assert_eq!(doc.effective()[0].value, "3");
    }

    #[test]
    fn invalid_lines_report_line_number() {
        let err = parse(".env", "A=1\n\nBAD LINE\n").expect_err("缺等号");
        assert_eq!(err.exit_code().as_i32(), 4);
        assert_eq!(err.code(), Some("env.invalid-line"));
        assert!(err.to_string().contains("第 3 行"), "{err}");

        let err = parse(".env", "1BAD=x\n").expect_err("非法键");
        assert!(err.to_string().contains("第 1 行"), "{err}");

        let err = parse(".env", "A=\"unclosed\n").expect_err("双引号未闭合");
        assert!(err.to_string().contains("第 1 行"), "{err}");

        let err = parse(".env", "A='unclosed\n").expect_err("单引号未闭合");
        assert!(err.to_string().contains("第 1 行"), "{err}");

        let err = parse(".env", "A=\"x\"y\n").expect_err("引号后有多余内容");
        assert!(err.to_string().contains("第 1 行"), "{err}");
    }

    #[test]
    fn rejects_cr_and_nul_inside_values() {
        let err = parse(".env", "A=bad\rvalue\n").expect_err("含回车");
        assert_eq!(err.code(), Some("env.invalid-line"));
        let err = parse(".env", "A=bad\0value\n").expect_err("含 NUL");
        assert_eq!(err.code(), Some("env.invalid-line"));
    }

    #[test]
    fn validates_keys_and_values() {
        assert!(is_valid_key("API_KEY"));
        assert!(is_valid_key("_x1"));
        assert!(!is_valid_key(""));
        assert!(!is_valid_key("1A"));
        assert!(!is_valid_key("A-B"));
        assert_eq!(
            validate_key("A-B").expect_err("非法键").code(),
            Some("env.invalid-key")
        );
        assert!(validate_value("line\twith tab").is_ok());
        for bad in ["a\nb", "a\rb", "a\0b"] {
            let err = validate_value(bad).expect_err("非法值");
            assert_eq!(err.exit_code().as_i32(), 4);
            assert_eq!(err.code(), Some("env.invalid-value"));
        }
    }

    #[test]
    fn encodes_values_that_need_quotes_and_roundtrips() {
        for value in [
            "",
            "plain",
            "two words",
            "has#hash",
            "with # space",
            "quote \" and '",
            "back\\slash",
            "tab\there",
            "${HOME}",
            "$(echo hi)",
        ] {
            let line = render_line("KEY", value, false);
            let doc = parse(".env", &line).expect("回读编码结果");
            assert_eq!(doc.get("KEY").unwrap().value, value, "行：{line}");
        }
        assert_eq!(render_line("KEY", "a b", false), "KEY=\"a b\"");
        assert_eq!(render_line("KEY", "x#y", false), "KEY=\"x#y\"");
        assert_eq!(render_line("KEY", "", true), "export KEY=");
    }

    #[test]
    fn set_folds_duplicates_keeps_export_and_other_lines() {
        let original = "# top\nexport A=old\nB=keep\nA=second\n\n# end\n";
        let (updated, changed) = set_text(".env", original, "A", "new value").expect("set");
        assert!(changed);
        assert_eq!(updated, "# top\nexport A=\"new value\"\nB=keep\n\n# end\n");
    }

    #[test]
    fn set_is_noop_when_line_already_matches() {
        let original = "A=old\n";
        let (updated, changed) = set_text(".env", original, "A", "old").expect("set");
        assert!(!changed);
        assert_eq!(updated, original);
    }

    #[test]
    fn set_preserves_bom_and_crlf() {
        let original = "\u{feff}# 注释\r\nA=1\r\n";
        let (updated, changed) = set_text(".env", original, "B", "2").expect("set");
        assert!(changed);
        assert_eq!(updated, "\u{feff}# 注释\r\nA=1\r\nB=2\r\n");
        let (updated, changed) = unset_text(".env", &updated, "A").expect("unset");
        assert!(changed);
        assert_eq!(updated, "\u{feff}# 注释\r\nB=2\r\n");
    }

    #[test]
    fn set_new_file_uses_lf_without_bom_and_trailing_newline() {
        let (updated, changed) = set_text(".env", "", "API_KEY", "secret").expect("set");
        assert!(changed);
        assert_eq!(updated, "API_KEY=secret\n");
    }

    #[test]
    fn unset_removes_all_occurrences_and_is_idempotent() {
        let original = "A=1\nB=2\nexport A=3\n";
        let (updated, removed) = unset_text(".env", original, "A").expect("unset");
        assert!(removed);
        assert_eq!(updated, "B=2\n");
        let (again, removed) = unset_text(".env", &updated, "A").expect("再删");
        assert!(!removed);
        assert_eq!(again, updated);
        let (unchanged, removed) = unset_text(".env", original, "MISSING").expect("不存在");
        assert!(!removed);
        assert_eq!(unchanged, original);
    }

    #[test]
    fn set_rejects_invalid_existing_file_without_producing_text() {
        let err = set_text(".env", "A=1\nBROKEN\n", "C", "3").expect_err("坏文件");
        assert!(err.to_string().contains("第 2 行"), "{err}");
        let err = set_text(".env", "", "C", "line1\nline2").expect_err("换行值");
        assert_eq!(err.code(), Some("env.invalid-value"));
    }
}
