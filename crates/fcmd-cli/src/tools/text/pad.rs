//! `fcmd pad`：按宽度对文本做左 / 右 / 居中 / 两端对齐。
//!
//! 宽度按 Unicode 标量个数计（与旧版 `padtool` 的 `str.ljust` 语义一致），
//! 不处理东亚全角显示宽度（CJK 字符按 1 列计）。

use clap::{Args, Subcommand};
use fcmd_core::{Ctx, Printer, ToolResult};
use serde_json::json;

pub const NAME: &str = "pad";
const DEFAULT_WIDTH: usize = 20;

#[derive(Debug, Args)]
pub struct PadArgs {
    #[command(subcommand)]
    pub command: PadCommand,
}

#[derive(Debug, Subcommand)]
pub enum PadCommand {
    /// 左对齐（右侧补空格）
    Left {
        /// 待对齐的文本
        #[arg(value_name = "TEXT")]
        text: String,
        /// 对齐宽度（默认 20，按 Unicode 字符数计）
        #[arg(long, default_value_t = DEFAULT_WIDTH)]
        width: usize,
    },
    /// 右对齐（左侧补空格）
    Right {
        /// 待对齐的文本
        #[arg(value_name = "TEXT")]
        text: String,
        /// 对齐宽度（默认 20，按 Unicode 字符数计）
        #[arg(long, default_value_t = DEFAULT_WIDTH)]
        width: usize,
    },
    /// 居中对齐（两侧补空格，奇数补在右侧）
    Center {
        /// 待对齐的文本
        #[arg(value_name = "TEXT")]
        text: String,
        /// 对齐宽度（默认 20，按 Unicode 字符数计）
        #[arg(long, default_value_t = DEFAULT_WIDTH)]
        width: usize,
    },
    /// 两端对齐（多行时末行左对齐，词间均分空格）
    Justify {
        /// 待对齐的文本（可含换行）
        #[arg(value_name = "TEXT")]
        text: String,
        /// 对齐宽度（默认 20，按 Unicode 字符数计）
        #[arg(long, default_value_t = DEFAULT_WIDTH)]
        width: usize,
    },
}

pub fn run(ctx: &Ctx, args: &PadArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);

    let (action, text, width) = match &args.command {
        PadCommand::Left { text, width } => ("left", text, *width),
        PadCommand::Right { text, width } => ("right", text, *width),
        PadCommand::Center { text, width } => ("center", text, *width),
        PadCommand::Justify { text, width } => ("justify", text, *width),
    };
    let result = match action {
        "left" => align_left(text, width),
        "right" => align_right(text, width),
        "center" => align_center(text, width),
        _ => align_justify(text, width),
    };

    if printer.is_json() {
        printer.data(&json!({
            "action": action,
            "width": width,
            "result": result,
        }));
    } else {
        printer.line(result);
    }

    Ok(())
}

fn char_len(text: &str) -> usize {
    text.chars().count()
}

fn pad_left_to(text: &str, width: usize) -> String {
    let length = char_len(text);
    if length >= width {
        return text.to_string();
    }
    format!("{text}{}", " ".repeat(width - length))
}

fn pad_right_to(text: &str, width: usize) -> String {
    let length = char_len(text);
    if length >= width {
        return text.to_string();
    }
    format!("{}{text}", " ".repeat(width - length))
}

fn align_left(text: &str, width: usize) -> String {
    pad_left_to(text, width)
}

fn align_right(text: &str, width: usize) -> String {
    pad_right_to(text, width)
}

fn align_center(text: &str, width: usize) -> String {
    let length = char_len(text);
    if length >= width {
        return text.to_string();
    }
    let padding = width - length;
    let left = padding / 2;
    let right = padding - left;
    format!("{}{text}{}", " ".repeat(left), " ".repeat(right))
}

fn align_justify(text: &str, width: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() {
        return " ".repeat(width);
    }
    let multi_line = lines.len() > 1;
    let last_index = lines.len() - 1;
    lines
        .iter()
        .enumerate()
        .map(|(index, line)| justify_line(line, width, multi_line && index == last_index))
        .collect::<Vec<_>>()
        .join("\n")
}

fn justify_line(line: &str, width: usize, is_last: bool) -> String {
    if line.trim().is_empty() || is_last {
        return pad_left_to(line, width);
    }
    let words: Vec<&str> = line.split_whitespace().collect();
    if words.len() <= 1 {
        return pad_left_to(line, width);
    }
    let total_chars: usize = words.iter().map(|word| char_len(word)).sum();
    if width < total_chars {
        return pad_left_to(line, width);
    }
    let gaps = words.len() - 1;
    let total_spaces = width - total_chars;
    if total_spaces < gaps {
        return pad_left_to(line, width);
    }
    let base = total_spaces / gaps;
    let extra = total_spaces % gaps;
    let mut result = String::new();
    for (index, word) in words.iter().enumerate() {
        result.push_str(word);
        if index < gaps {
            let spaces = base + usize::from(index < extra);
            result.push_str(&" ".repeat(spaces));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_alignment_pads_to_char_width() {
        assert_eq!(align_left("hi", 5), "hi   ");
        assert_eq!(align_right("hi", 5), "   hi");
        assert_eq!(align_center("hi", 5), " hi  ");
        assert_eq!(align_center("hi", 4), " hi ");
        assert_eq!(align_left("hello", 3), "hello");
        assert_eq!(align_center("", 4), "    ");
        assert_eq!(align_left("中", 3), "中  ");
    }

    #[test]
    fn justify_distributes_spaces_and_left_aligns_last_line() {
        assert_eq!(align_justify("a b", 5), "a   b");
        assert_eq!(align_justify("a b c", 8), "a   b  c");
        assert_eq!(align_justify("a b\nc d e", 7), "a     b\nc d e  ");
        assert_eq!(align_justify("a b\nc", 7), "a     b\nc      ");
        assert_eq!(align_justify("a b\nc d", 2), "a b\nc d");
        assert_eq!(align_justify("", 3), "   ");
        assert_eq!(align_justify("hello world\n", 12), "hello  world");
        assert_eq!(align_justify("  solo  ", 8), "  solo  ");
    }
}