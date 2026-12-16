//! `fcmd case`：snake / camel / pascal / kebab 命名风格转换。
//!
//! 分词规则与旧版 `casetool` 一致：非 ASCII 字母数字都是分隔符，并在
//! 「小写/数字 → 大写」以及「连续大写 → 大写+小写」处断词，因此
//! `HTTPServer` 会得到 `http_server`。

use clap::{Args, Subcommand};
use fcmd_core::{Ctx, Printer, ToolResult};
use serde_json::json;

pub const NAME: &str = "case";

#[derive(Debug, Args)]
pub struct CaseArgs {
    #[command(subcommand)]
    pub command: CaseCommand,
}

#[derive(Debug, Subcommand)]
pub enum CaseCommand {
    /// 转 snake_case
    Snake {
        /// 待转换的字符串
        #[arg(value_name = "TEXT")]
        text: String,
    },
    /// 转 camelCase
    Camel {
        /// 待转换的字符串
        #[arg(value_name = "TEXT")]
        text: String,
    },
    /// 转 PascalCase
    Pascal {
        /// 待转换的字符串
        #[arg(value_name = "TEXT")]
        text: String,
    },
    /// 转 kebab-case
    Kebab {
        /// 待转换的字符串
        #[arg(value_name = "TEXT")]
        text: String,
    },
}

pub fn run(ctx: &Ctx, args: &CaseArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);

    let (action, result) = match &args.command {
        CaseCommand::Snake { text } => ("snake", to_snake(text)),
        CaseCommand::Camel { text } => ("camel", to_camel(text)),
        CaseCommand::Pascal { text } => ("pascal", to_pascal(text)),
        CaseCommand::Kebab { text } => ("kebab", to_kebab(text)),
    };

    if printer.is_json() {
        printer.data(&json!({
            "action": action,
            "result": result,
        }));
    } else {
        printer.line(result);
    }

    Ok(())
}

fn split_words(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut words = Vec::new();
    let mut current = String::new();

    for (index, byte) in bytes.iter().copied().enumerate() {
        if !byte.is_ascii_alphanumeric() {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
            continue;
        }

        if !current.is_empty() && byte.is_ascii_uppercase() {
            let previous = bytes[index - 1];
            let next_is_lower = bytes
                .get(index + 1)
                .is_some_and(|next| next.is_ascii_lowercase());
            if previous.is_ascii_lowercase()
                || previous.is_ascii_digit()
                || (previous.is_ascii_uppercase() && next_is_lower)
            {
                words.push(std::mem::take(&mut current));
            }
        }

        current.push(byte.to_ascii_lowercase() as char);
    }

    if !current.is_empty() {
        words.push(current);
    }

    words
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
        None => String::new(),
    }
}

fn to_snake(text: &str) -> String {
    split_words(text).join("_")
}

fn to_camel(text: &str) -> String {
    let words = split_words(text);
    let mut result = String::new();
    for (index, word) in words.iter().enumerate() {
        if index == 0 {
            result.push_str(word);
        } else {
            result.push_str(&capitalize(word));
        }
    }
    result
}

fn to_pascal(text: &str) -> String {
    split_words(text)
        .iter()
        .map(|word| capitalize(word))
        .collect()
}

fn to_kebab(text: &str) -> String {
    split_words(text).join("-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snake_handles_acronyms_and_separators() {
        for (input, expected) in [
            ("HelloWorld", "hello_world"),
            ("hello-world", "hello_world"),
            ("hello_world", "hello_world"),
            ("HELLO", "hello"),
            ("HTTPServer", "http_server"),
            ("httpServer", "http_server"),
            ("", ""),
        ] {
            assert_eq!(to_snake(input), expected, "输入 {input:?}");
        }
    }

    #[test]
    fn camel_pascal_and_kebab_match_old_vectors() {
        assert_eq!(to_camel("hello world"), "helloWorld");
        assert_eq!(to_camel("hello-world"), "helloWorld");
        assert_eq!(to_camel("hello_world"), "helloWorld");
        assert_eq!(to_camel("HelloWorld"), "helloWorld");

        assert_eq!(to_pascal("hello world"), "HelloWorld");
        assert_eq!(to_pascal("hello-world"), "HelloWorld");
        assert_eq!(to_pascal("hello_world"), "HelloWorld");
        assert_eq!(to_pascal("helloWorld"), "HelloWorld");

        assert_eq!(to_kebab("HelloWorld"), "hello-world");
        assert_eq!(to_kebab("hello_world"), "hello-world");
        assert_eq!(to_kebab("hello world"), "hello-world");
        assert_eq!(to_kebab("hello-world"), "hello-world");
    }

    #[test]
    fn non_ascii_characters_are_separators() {
        assert_eq!(to_snake("你好 World"), "world");
        assert_eq!(to_kebab("a你b"), "a-b");
    }
}
