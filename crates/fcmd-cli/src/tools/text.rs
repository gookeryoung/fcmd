//! `fcmd text`：文本文件行排序、去重与大小写转换。
//!
//! 行分隔兼容 LF、CRLF 与 CR；末尾换行不产生额外空行。输入按 UTF-8 读取，
//! 写 stdout 时只输出转换结果，不修改源文件。

use std::collections::HashSet;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand, ValueEnum};
use fcmd_core::paths::machine_path;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde_json::json;

pub const NAME: &str = "text";

#[derive(Debug, Args)]
pub struct TextArgs {
    #[command(subcommand)]
    pub command: TextCommand,
}

#[derive(Debug, Subcommand)]
pub enum TextCommand {
    /// 按行排序
    Sort {
        /// 文本文件；`-` 表示标准输入
        #[arg(value_name = "FILE")]
        file: PathBuf,
        /// 逆序排序
        #[arg(long)]
        reverse: bool,
    },
    /// 按行去重，保留首次出现的顺序
    Unique {
        /// 文本文件；`-` 表示标准输入
        #[arg(value_name = "FILE")]
        file: PathBuf,
    },
    /// 转换文本大小写
    Case {
        /// 文本文件；`-` 表示标准输入
        #[arg(value_name = "FILE")]
        file: PathBuf,
        /// 转换模式
        #[arg(long, value_enum, default_value = "upper")]
        mode: CaseMode,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CaseMode {
    Upper,
    Lower,
    Title,
    Capitalize,
    Swapcase,
}

impl CaseMode {
    fn as_str(self) -> &'static str {
        match self {
            Self::Upper => "upper",
            Self::Lower => "lower",
            Self::Title => "title",
            Self::Capitalize => "capitalize",
            Self::Swapcase => "swapcase",
        }
    }
}

pub fn run(ctx: &Ctx, args: &TextArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);

    match &args.command {
        TextCommand::Sort { file, reverse } => {
            let (source, text) = read_input(file)?;
            let result = sort_lines(&text, *reverse);
            if printer.is_json() {
                printer.data(&json!({
                    "action": "sort",
                    "source": source,
                    "reverse": reverse,
                    "result": result,
                }));
            } else {
                printer.line(result);
            }
        }
        TextCommand::Unique { file } => {
            let (source, text) = read_input(file)?;
            let result = unique_lines(&text);
            if printer.is_json() {
                printer.data(&json!({
                    "action": "unique",
                    "source": source,
                    "result": result,
                }));
            } else {
                printer.line(result);
            }
        }
        TextCommand::Case { file, mode } => {
            let (source, text) = read_input(file)?;
            let result = convert_case(&text, *mode);
            if printer.is_json() {
                printer.data(&json!({
                    "action": "case",
                    "source": source,
                    "mode": mode.as_str(),
                    "result": result,
                }));
            } else {
                printer.line(result);
            }
        }
    }

    Ok(())
}

fn read_input(path: &Path) -> Result<(String, String), FcmdError> {
    if path == Path::new("-") {
        let mut text = String::new();
        io::stdin()
            .lock()
            .read_to_string(&mut text)
            .map_err(|err| FcmdError::failure(format!("读取标准输入失败：{err}")))?;
        return Ok(("-".to_string(), text));
    }

    match std::fs::read_to_string(path) {
        Ok(text) => Ok((machine_path(path), text)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            Err(FcmdError::data(format!("文件不存在: {}", path.display())))
        }
        Err(err) if err.kind() == io::ErrorKind::InvalidData => Err(FcmdError::data(format!(
            "{} 不是有效的 UTF-8 文本",
            path.display()
        ))),
        Err(err) => Err(FcmdError::failure(format!(
            "无法读取 {}：{err}",
            path.display()
        ))),
    }
}

fn split_lines(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0;
    let mut index = 0;

    while index < bytes.len() {
        match bytes[index] {
            b'\n' => {
                lines.push(&text[start..index]);
                index += 1;
                start = index;
            }
            b'\r' => {
                lines.push(&text[start..index]);
                index += 1;
                if index < bytes.len() && bytes[index] == b'\n' {
                    index += 1;
                }
                start = index;
            }
            _ => index += 1,
        }
    }

    if start < bytes.len() {
        lines.push(&text[start..]);
    }
    lines
}

fn sort_lines(text: &str, reverse: bool) -> String {
    let mut lines = split_lines(text);
    lines.sort_unstable();
    if reverse {
        lines.reverse();
    }
    lines.join("\n")
}

fn unique_lines(text: &str) -> String {
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for line in split_lines(text) {
        if seen.insert(line) {
            result.push(line);
        }
    }
    result.join("\n")
}

fn convert_case(text: &str, mode: CaseMode) -> String {
    match mode {
        CaseMode::Upper => text.to_uppercase(),
        CaseMode::Lower => text.to_lowercase(),
        CaseMode::Title => title_case(text),
        CaseMode::Capitalize => capitalize(text),
        CaseMode::Swapcase => swap_case(text),
    }
}

fn title_case(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut previous_cased = false;
    for ch in text.chars() {
        if ch.is_alphabetic() {
            if previous_cased {
                result.extend(ch.to_lowercase());
            } else {
                result.extend(ch.to_uppercase());
            }
            previous_cased = true;
        } else {
            result.push(ch);
            previous_cased = false;
        }
    }
    result
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => {
            let mut result: String = first.to_uppercase().collect();
            result.push_str(&chars.as_str().to_lowercase());
            result
        }
        None => String::new(),
    }
}

fn swap_case(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch.is_lowercase() {
            result.extend(ch.to_uppercase());
        } else if ch.is_uppercase() {
            result.extend(ch.to_lowercase());
        } else {
            result.push(ch);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_lines_handles_lf_crlf_and_cr() {
        assert_eq!(split_lines(""), Vec::<&str>::new());
        assert_eq!(split_lines("only"), vec!["only"]);
        assert_eq!(split_lines("a\nb\n"), vec!["a", "b"]);
        assert_eq!(split_lines("a\r\nb\r\n"), vec!["a", "b"]);
        assert_eq!(split_lines("a\rb"), vec!["a", "b"]);
        assert_eq!(split_lines("\n"), vec![""]);
        assert_eq!(split_lines("a\n\nb"), vec!["a", "", "b"]);
    }

    #[test]
    fn sort_lines_matches_old_vectors() {
        assert_eq!(
            sort_lines("banana\napple\ncherry", false),
            "apple\nbanana\ncherry"
        );
        assert_eq!(
            sort_lines("apple\nbanana\ncherry", true),
            "cherry\nbanana\napple"
        );
        assert_eq!(sort_lines("", false), "");
        assert_eq!(sort_lines("only", false), "only");
        assert_eq!(sort_lines("a\nb\nc", false), "a\nb\nc");
    }

    #[test]
    fn unique_lines_preserves_first_occurrence() {
        assert_eq!(unique_lines("a\nb\na\nc\nb"), "a\nb\nc");
        assert_eq!(unique_lines("x\nx\nx"), "x");
        assert_eq!(unique_lines(""), "");
        assert_eq!(unique_lines("a\nb\nc"), "a\nb\nc");
        assert_eq!(unique_lines("c\na\nb\na\nc\nb"), "c\na\nb");
    }

    #[test]
    fn case_modes_match_old_vectors() {
        assert_eq!(convert_case("hello World", CaseMode::Upper), "HELLO WORLD");
        assert_eq!(convert_case("Hello WORLD", CaseMode::Lower), "hello world");
        assert_eq!(convert_case("hello world", CaseMode::Title), "Hello World");
        assert_eq!(
            convert_case("hello world", CaseMode::Capitalize),
            "Hello world"
        );
        assert_eq!(
            convert_case("Hello World", CaseMode::Swapcase),
            "hELLO wORLD"
        );
        assert_eq!(convert_case("你好", CaseMode::Upper), "你好");
    }

    #[test]
    fn title_case_handles_boundaries() {
        assert_eq!(title_case("HELLO WORLD"), "Hello World");
        assert_eq!(title_case("don't stop"), "Don'T Stop");
        assert_eq!(title_case("hello3world"), "Hello3World");
    }

    #[test]
    fn capitalize_only_changes_first_character() {
        assert_eq!(capitalize("HELLO WORLD"), "Hello world");
        assert_eq!(capitalize(""), "");
    }
}
