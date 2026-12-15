//! `fcmd regex`：正则匹配、查找、替换与分割。
//!
//! 语法与 Rust `regex-lite` 一致：支持捕获组、命名组、字符类与常用量词；
//! 不支持反向引用和 lookaround（Python `re` 的这两项也不在轻量引擎范围内）。
//! 文本可以放在参数里，也可以从标准输入读。

use std::io::{self, IsTerminal, Read};

use clap::{Args, Subcommand};
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use regex_lite::Regex;
use serde_json::json;

pub const NAME: &str = "regex";

#[derive(Debug, Args)]
pub struct RegexArgs {
    #[command(subcommand)]
    pub command: RegexCommand,
}

#[derive(Debug, Subcommand)]
pub enum RegexCommand {
    /// 从文本开头匹配（不是全文搜索）
    Match {
        /// 正则表达式
        pattern: String,
        /// 待匹配的文本；省略或传 `-` 时读标准输入
        text: Option<String>,
    },
    /// 查找所有非重叠匹配
    Find {
        /// 正则表达式
        pattern: String,
        /// 待查找的文本；省略或传 `-` 时读标准输入
        text: Option<String>,
    },
    /// 替换所有匹配；替换串用 `$1` / `$name` 引用捕获组
    Replace {
        /// 正则表达式
        pattern: String,
        /// 替换字符串，例如 `[$1]`
        replacement: String,
        /// 待替换的文本；省略或传 `-` 时读标准输入
        text: Option<String>,
    },
    /// 按正则分割
    Split {
        /// 分隔符正则
        pattern: String,
        /// 待分割的文本；省略或传 `-` 时读标准输入
        text: Option<String>,
    },
}

pub fn run(ctx: &Ctx, args: &RegexArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);

    match &args.command {
        RegexCommand::Match { pattern, text } => {
            let regex = compile(pattern)?;
            let text = read_text(text.as_deref())?;
            emit_match(&printer, &regex, &text)
        }
        RegexCommand::Find { pattern, text } => {
            let regex = compile(pattern)?;
            let text = read_text(text.as_deref())?;
            let matches: Vec<String> = regex
                .find_iter(&text)
                .map(|item| item.as_str().to_string())
                .collect();
            if printer.is_json() {
                printer.data(&json!({ "action": "find", "result": matches }));
            } else if matches.is_empty() {
                printer.line("未匹配");
            } else {
                for item in matches {
                    printer.line(item);
                }
            }
            Ok(())
        }
        RegexCommand::Replace {
            pattern,
            replacement,
            text,
        } => {
            let regex = compile(pattern)?;
            let text = read_text(text.as_deref())?;
            let replacement = crate::tools::replacement::normalize(replacement);
            let result = regex.replace_all(&text, replacement.as_str()).to_string();
            if printer.is_json() {
                printer.data(&json!({ "action": "replace", "result": result }));
            } else {
                printer.line(result);
            }
            Ok(())
        }
        RegexCommand::Split { pattern, text } => {
            let regex = compile(pattern)?;
            let text = read_text(text.as_deref())?;
            let parts: Vec<String> = regex.split(&text).map(str::to_string).collect();
            if printer.is_json() {
                printer.data(&json!({ "action": "split", "result": parts }));
            } else {
                for part in parts {
                    printer.line(part);
                }
            }
            Ok(())
        }
    }
}

fn compile(pattern: &str) -> Result<Regex, FcmdError> {
    Regex::new(pattern)
        .map_err(|err| FcmdError::data(format!("无效的正则表达式 {pattern:?}: {err}")))
}

fn read_text(text: Option<&str>) -> Result<String, FcmdError> {
    match text {
        Some("-") => read_stdin(),
        Some(value) => Ok(value.to_string()),
        None => {
            if io::stdin().is_terminal() {
                return Err(FcmdError::data(
                    "没有输入：传入 TEXT，或用 `-` / 管道喂数据",
                ));
            }
            read_stdin()
        }
    }
}

fn read_stdin() -> Result<String, FcmdError> {
    let mut text = String::new();
    io::stdin()
        .lock()
        .read_to_string(&mut text)
        .map_err(|err| FcmdError::failure(format!("读取标准输入失败：{err}")))?;
    Ok(text)
}

fn emit_match(printer: &Printer, regex: &Regex, text: &str) -> ToolResult {
    let captures = regex.captures(text);
    let Some(captures) = captures else {
        if printer.is_json() {
            printer.data(&json!({ "action": "match", "result": null }));
        } else {
            printer.line("未匹配");
        }
        return Ok(());
    };
    let Some(whole) = captures.get(0) else {
        if printer.is_json() {
            printer.data(&json!({ "action": "match", "result": null }));
        } else {
            printer.line("未匹配");
        }
        return Ok(());
    };
    if whole.start() != 0 {
        if printer.is_json() {
            printer.data(&json!({ "action": "match", "result": null }));
        } else {
            printer.line("未匹配");
        }
        return Ok(());
    }

    let groups: Vec<String> = (1..captures.len())
        .map(|index| {
            captures
                .get(index)
                .map(|group| group.as_str().to_string())
                .unwrap_or_default()
        })
        .collect();
    let start = char_offset(text, whole.start());
    let end = char_offset(text, whole.end());

    if printer.is_json() {
        printer.data(&json!({
            "action": "match",
            "result": {
                "match": whole.as_str(),
                "start": start,
                "end": end,
                "groups": groups,
            },
        }));
    } else {
        printer.line(format!("match: {}", whole.as_str()));
        printer.line(format!("start: {start}"));
        printer.line(format!("end: {end}"));
        printer.line(format!("groups: {}", groups.join(",")));
    }
    Ok(())
}

fn char_offset(text: &str, byte_index: usize) -> usize {
    text[..byte_index].chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_is_anchored_at_start() {
        let regex = Regex::new(r"\d+").unwrap();
        assert!(regex.captures("abc123").is_some());
        let captures = regex.captures("abc123").unwrap();
        assert_ne!(captures.get(0).unwrap().start(), 0);
    }

    #[test]
    fn find_returns_non_overlapping_matches() {
        let regex = Regex::new("aa").unwrap();
        let matches: Vec<&str> = regex.find_iter("aaaa").map(|m| m.as_str()).collect();
        assert_eq!(matches, vec!["aa", "aa"]);
    }

    #[test]
    fn replace_supports_numeric_capture_refs() {
        let regex = Regex::new(r"(\w+)").unwrap();
        assert_eq!(regex.replace_all("hi", "[$1]"), "[hi]");
    }

    #[test]
    fn split_keeps_edge_empty_parts() {
        let regex = Regex::new(",").unwrap();
        let parts: Vec<&str> = regex.split(",a,b").collect();
        assert_eq!(parts, vec!["", "a", "b"]);
    }

    #[test]
    fn char_offsets_are_not_byte_offsets() {
        assert_eq!(char_offset("你a", 3), 1);
    }

    #[test]
    fn invalid_pattern_is_data_error() {
        let err = compile("[unclosed").unwrap_err();
        assert_eq!(err.kind(), "data");
    }
}
