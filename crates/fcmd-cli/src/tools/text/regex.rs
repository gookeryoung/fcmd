//! `fcmd regex`：正则匹配、整串匹配、查找、替换与分割。
//!
//! 语法与 Rust `regex-lite` 一致：支持捕获组、命名组、字符类、内联标志与常用量词；
//! 不支持反向引用和 lookaround（Python `re` 的这两项也不在轻量引擎范围内）。
//! 文本可以放在参数里，也可以从标准输入读。全局标志 `--ignore-case` / `--multiline` /
//! `--dotall` 对所有子命令生效。

use clap::{Args, Subcommand};
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use regex_lite::{Regex, RegexBuilder};
use serde_json::json;

use crate::tools::common;

pub const NAME: &str = "regex";

#[derive(Debug, Args)]
pub struct RegexArgs {
    #[command(subcommand)]
    pub command: RegexCommand,
    /// 忽略大小写
    #[arg(long, global = true)]
    pub ignore_case: bool,
    /// 多行模式：`^` / `$` 匹配每行首尾
    #[arg(long, global = true)]
    pub multiline: bool,
    /// dotall 模式：`.` 匹配换行符
    #[arg(long, global = true)]
    pub dotall: bool,
}

#[derive(Debug, Subcommand)]
pub enum RegexCommand {
    /// 从文本开头匹配（不要求匹配到结尾）
    Match {
        /// 正则表达式
        pattern: String,
        /// 待匹配的文本；省略或传 `-` 时读标准输入
        text: Option<String>,
    },
    /// 整段文本必须完整匹配
    #[command(name = "fullmatch")]
    FullMatch {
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

#[derive(Debug, Clone, Copy, Default)]
struct CompileOptions {
    ignore_case: bool,
    multiline: bool,
    dotall: bool,
}

pub fn run(ctx: &Ctx, args: &RegexArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let options = CompileOptions {
        ignore_case: args.ignore_case,
        multiline: args.multiline,
        dotall: args.dotall,
    };

    match &args.command {
        RegexCommand::Match { pattern, text } => {
            let regex = compile(pattern, options, false)?;
            let text = common::read_text_arg(text.as_deref())?;
            emit_match(&printer, &regex, &text, "match")
        }
        RegexCommand::FullMatch { pattern, text } => {
            let regex = compile(pattern, options, true)?;
            let text = common::read_text_arg(text.as_deref())?;
            emit_match(&printer, &regex, &text, "fullmatch")
        }
        RegexCommand::Find { pattern, text } => {
            let regex = compile(pattern, options, false)?;
            let text = common::read_text_arg(text.as_deref())?;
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
            let regex = compile(pattern, options, false)?;
            let text = common::read_text_arg(text.as_deref())?;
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
            let regex = compile(pattern, options, false)?;
            let text = common::read_text_arg(text.as_deref())?;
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

fn compile(pattern: &str, options: CompileOptions, full_match: bool) -> Result<Regex, FcmdError> {
    let source = if full_match {
        format!(r"\A(?:{pattern})\z")
    } else {
        pattern.to_string()
    };
    let mut builder = RegexBuilder::new(&source);
    builder.case_insensitive(options.ignore_case);
    builder.multi_line(options.multiline);
    builder.dot_matches_new_line(options.dotall);
    builder.build().map_err(|err| {
        FcmdError::data(format!("无效的正则表达式 {pattern:?}: {err}"))
            .with_code("regex.invalid-pattern")
            .with_hint("检查括号、量词与转义是否完整")
    })
}

fn emit_no_match(printer: &Printer, action: &str) -> ToolResult {
    if printer.is_json() {
        printer.data(&json!({ "action": action, "result": null }));
    } else {
        printer.line("未匹配");
    }
    Ok(())
}

fn emit_match(printer: &Printer, regex: &Regex, text: &str, action: &str) -> ToolResult {
    let Some(captures) = regex.captures(text) else {
        return emit_no_match(printer, action);
    };
    let Some(whole) = captures.get(0) else {
        return emit_no_match(printer, action);
    };
    if whole.start() != 0 {
        return emit_no_match(printer, action);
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
            "action": action,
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
        let err = compile("[unclosed", CompileOptions::default(), false).unwrap_err();
        assert_eq!(err.kind(), "data");
        assert_eq!(err.code(), Some("regex.invalid-pattern"));
        assert!(err.hint().is_some());
    }

    #[test]
    fn fullmatch_requires_entire_text_and_preserves_groups() {
        let options = CompileOptions::default();
        let regex = compile(r"(\w+)-(\d+)", options, true).unwrap();
        let captures = regex.captures("abc-42").unwrap();
        assert_eq!(captures.get(0).unwrap().as_str(), "abc-42");
        assert_eq!(captures.get(1).unwrap().as_str(), "abc");
        assert_eq!(captures.get(2).unwrap().as_str(), "42");
        assert!(regex.captures("abc-42 rest").is_none());
        assert!(regex.captures(" abc-42").is_none());

        // 整串锚定后，分支会回溯到能满足结尾的匹配，而不是停在最短匹配。
        let alternation = compile("a|ab", options, true).unwrap();
        assert_eq!(alternation.find("ab").unwrap().as_str(), "ab");
    }

    #[test]
    fn flags_change_matching() {
        let text = "Alpha\nBeta";

        let ignore_case = compile(
            "alpha",
            CompileOptions {
                ignore_case: true,
                ..CompileOptions::default()
            },
            false,
        )
        .unwrap();
        assert!(ignore_case.is_match(text));

        let multiline = compile(
            "^Beta",
            CompileOptions {
                multiline: true,
                ..CompileOptions::default()
            },
            false,
        )
        .unwrap();
        assert!(multiline.is_match(text));
        assert!(!compile("^Beta", CompileOptions::default(), false)
            .unwrap()
            .is_match(text));

        let dotall = compile(
            "Alpha.Beta",
            CompileOptions {
                dotall: true,
                ..CompileOptions::default()
            },
            false,
        )
        .unwrap();
        assert!(dotall.is_match(text));
        assert!(!compile("Alpha.Beta", CompileOptions::default(), false)
            .unwrap()
            .is_match(text));
    }
}