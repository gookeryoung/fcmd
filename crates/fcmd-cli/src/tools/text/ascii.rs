//! `fcmd ascii`：字符与 Unicode 码点互查，以及码点表。
//!
//! 对标旧版 `asciitool`：`char` / `code` / `table`；零新增依赖，纯标准库。
//! `code` 与 `table` 接受 `0..=0x10FFFF` 且排除代理区（`char::from_u32` 的合法范围）。

use clap::{Args, Subcommand};
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::Serialize;

pub const NAME: &str = "ascii";

const MIN_CODE: u32 = 0;
const MAX_CODE: u32 = 0x10_FFFF;
const DEFAULT_TABLE_START: i64 = 0x20;
const DEFAULT_TABLE_END: i64 = 0x7E;

#[derive(Debug, Args)]
pub struct AsciiArgs {
    #[command(subcommand)]
    pub command: AsciiCommand,
}

#[derive(Debug, Subcommand)]
pub enum AsciiCommand {
    /// 查询单个字符的码点
    Char {
        /// 单个字符（按 Unicode 标量计）
        #[arg(value_name = "CHAR")]
        char: String,
    },
    /// 查询码点对应的字符（0..=0x10FFFF，排除代理区）
    Code {
        /// Unicode 码点：十进制或 0x 十六进制
        #[arg(value_name = "CODE")]
        code: String,
    },
    /// 打印码点表（默认 32..=126 可打印 ASCII）
    Table {
        /// 起始码点（默认 32）
        #[arg(
            long,
            default_value_t = DEFAULT_TABLE_START,
            allow_hyphen_values = true
        )]
        start: i64,
        /// 结束码点（含，默认 126）
        #[arg(
            long,
            default_value_t = DEFAULT_TABLE_END,
            allow_hyphen_values = true
        )]
        end: i64,
    },
}

#[derive(Debug, Serialize)]
struct CharReport {
    action: &'static str,
    r#char: String,
    code: u32,
    hex: String,
}

#[derive(Debug, Serialize)]
struct CodeReport {
    action: &'static str,
    code: u32,
    r#char: String,
    hex: String,
}

#[derive(Debug, Serialize)]
struct TableEntry {
    code: u32,
    hex: String,
    r#char: String,
}

#[derive(Debug, Serialize)]
struct TableReport {
    action: &'static str,
    entries: Vec<TableEntry>,
}

pub fn run(ctx: &Ctx, args: &AsciiArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);

    match &args.command {
        AsciiCommand::Char { char } => {
            let ch = single_char(char)?;
            let code = ch as u32;
            let report = CharReport {
                action: "char",
                r#char: ch.to_string(),
                code,
                hex: hex_code(code),
            };
            if printer.is_json() {
                printer.data(&report);
            } else {
                printer.line(format!("char: {}", report.r#char));
                printer.line(format!("code: {code}"));
                printer.line(format!("hex: {}", report.hex));
            }
        }
        AsciiCommand::Code { code } => {
            let value = parse_code(code)?;
            let ch = char_from_code(value)?;
            let report = CodeReport {
                action: "code",
                code: value,
                r#char: ch.to_string(),
                hex: hex_code(value),
            };
            if printer.is_json() {
                printer.data(&report);
            } else {
                printer.line(format!("code: {value}"));
                printer.line(format!("hex: {}", report.hex));
                printer.line(format!("char: {}", display_char(ch)));
            }
        }
        AsciiCommand::Table { start, end } => {
            let entries = build_table(*start, *end)?;
            let report = TableReport {
                action: "table",
                entries,
            };
            if printer.is_json() {
                printer.data(&report);
            } else {
                for entry in &report.entries {
                    printer.line(format!(
                        "{:>3}  {}  {}",
                        entry.code, entry.hex, entry.r#char
                    ));
                }
            }
        }
    }

    Ok(())
}

fn single_char(raw: &str) -> Result<char, FcmdError> {
    let mut chars = raw.chars();
    match (chars.next(), chars.next()) {
        (Some(ch), None) => Ok(ch),
        _ => Err(FcmdError::data(format!(
            "char 要求单个字符，当前长度: {}（{raw:?}）",
            raw.chars().count()
        ))
        .with_code("ascii.invalid-char")
        .with_hint("传入恰好一个字符，例如 A、0 或 中")),
    }
}

fn parse_code(raw: &str) -> Result<u32, FcmdError> {
    let text = raw.trim();
    let parsed = if let Some(hex) = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
    {
        u32::from_str_radix(hex, 16)
    } else {
        text.parse::<u32>()
    };
    let value = parsed.map_err(|_| invalid_code(raw))?;
    if !(MIN_CODE..=MAX_CODE).contains(&value) || char::from_u32(value).is_none() {
        return Err(invalid_code(raw));
    }
    Ok(value)
}

fn char_from_code(code: u32) -> Result<char, FcmdError> {
    char::from_u32(code).ok_or_else(|| invalid_code(&code.to_string()))
}

fn invalid_code(raw: &str) -> FcmdError {
    FcmdError::data(format!(
        "无效的码点: {raw}（要求 0..=0x10FFFF 且不在代理区 0xD800..=0xDFFF）"
    ))
    .with_code("ascii.invalid-code")
    .with_hint("传入十进制或 0x 十六进制码点，例如 65 或 0x41")
}

fn build_table(start: i64, end: i64) -> Result<Vec<TableEntry>, FcmdError> {
    let range = validate_range(start, end)?;
    let capacity = (range.end() - range.start() + 1) as usize;
    let mut entries = Vec::with_capacity(capacity);
    for code in range {
        let ch = char::from_u32(code).ok_or_else(|| invalid_range(start, end))?;
        entries.push(TableEntry {
            code,
            hex: hex_code(code),
            r#char: display_char(ch),
        });
    }
    Ok(entries)
}

fn validate_range(start: i64, end: i64) -> Result<std::ops::RangeInclusive<u32>, FcmdError> {
    if start < i64::from(MIN_CODE) || end > i64::from(MAX_CODE) || start > end {
        return Err(invalid_range(start, end));
    }
    let start = start as u32;
    let end = end as u32;
    // 代理区没有合法 char，跨越或落在其中都按无效范围处理。
    if start <= 0xDFFF && end >= 0xD800 {
        return Err(invalid_range(i64::from(start), i64::from(end)));
    }
    Ok(start..=end)
}

fn invalid_range(start: i64, end: i64) -> FcmdError {
    FcmdError::data(format!(
        "无效的码点范围: {start}..={end}（要求 0 <= start <= end <= 0x10FFFF，且不含代理区 0xD800..=0xDFFF）"
    ))
    .with_code("ascii.invalid-range")
    .with_hint("例如 --start 32 --end 126 打印可打印 ASCII 表")
}

fn hex_code(code: u32) -> String {
    format!("0x{code:02X}")
}

fn display_char(ch: char) -> String {
    if ch.is_control() {
        if (ch as u32) <= 0xFF {
            format!("\\x{:02x}", ch as u32)
        } else {
            format!("\\u{{{:X}}}", ch as u32)
        }
    } else {
        ch.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_char_accepts_one_scalar_only() {
        assert_eq!(single_char("A").unwrap(), 'A');
        assert_eq!(single_char("中").unwrap(), '中');
        assert_eq!(
            single_char("").unwrap_err().code(),
            Some("ascii.invalid-char")
        );
        assert_eq!(
            single_char("AB").unwrap_err().code(),
            Some("ascii.invalid-char")
        );
    }

    #[test]
    fn parse_code_accepts_decimal_and_hex() {
        assert_eq!(parse_code("65").unwrap(), 65);
        assert_eq!(parse_code("0x41").unwrap(), 65);
        assert_eq!(parse_code("0X1F600").unwrap(), 0x1F600);
        assert_eq!(parse_code("0").unwrap(), 0);
        for bad in ["", "abc", "-1", "0x110000", "0xD800", "1114112"] {
            assert_eq!(
                parse_code(bad).unwrap_err().code(),
                Some("ascii.invalid-code"),
                "输入 {bad:?}"
            );
        }
    }

    #[test]
    fn table_default_is_printable_ascii_and_escapes_controls() {
        let entries = build_table(32, 126).unwrap();
        assert_eq!(entries.len(), 95);
        assert_eq!(entries[0].code, 32);
        assert_eq!(entries[0].r#char, " ");

        let entries = build_table(0, 7).unwrap();
        assert_eq!(entries[0].r#char, "\\x00");
        assert_eq!(entries[7].r#char, "\\x07");
    }

    #[test]
    fn table_range_rejects_bad_bounds_and_surrogates() {
        assert_eq!(
            build_table(126, 32).unwrap_err().code(),
            Some("ascii.invalid-range")
        );
        assert_eq!(
            build_table(-1, 10).unwrap_err().code(),
            Some("ascii.invalid-range")
        );
        assert_eq!(
            build_table(0, 0x110000).unwrap_err().code(),
            Some("ascii.invalid-range")
        );
        assert_eq!(
            build_table(0xD800, 0xD800).unwrap_err().code(),
            Some("ascii.invalid-range")
        );
        assert_eq!(
            build_table(0xD7FF, 0xE000).unwrap_err().code(),
            Some("ascii.invalid-range")
        );
    }
}