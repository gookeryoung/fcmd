//! `fcmd code`：Base64 / Hex / URL / HTML / ROT13 编解码。
//!
//! 默认编码，`--decode` 解码；文本可以放在参数里，也可以从标准输入读。
//! 解码结果按 UTF-8 解释，二进制内容请先落到文件再处理。

use std::io::{self, IsTerminal, Read};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use clap::{Args, Subcommand};
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde_json::json;

pub const NAME: &str = "code";

#[derive(Debug, Args)]
pub struct CodeArgs {
    #[command(subcommand)]
    pub command: CodeCommand,
}

#[derive(Debug, Subcommand)]
pub enum CodeCommand {
    /// Base64 编解码
    Base64(CodeInput),
    /// 十六进制编解码
    Hex(CodeInput),
    /// HTML 转义与反转义
    Html(CodeInput),
    /// URL 百分号编解码
    Url(CodeInput),
    /// ROT13 转换（自逆）
    Rot13(TextInput),
}

#[derive(Debug, Args)]
pub struct CodeInput {
    /// 待处理的文本；省略或传 `-` 时读标准输入
    #[arg(value_name = "TEXT")]
    pub text: Option<String>,

    /// 解码（默认编码）
    #[arg(short, long)]
    pub decode: bool,
}

#[derive(Debug, Args)]
pub struct TextInput {
    /// 待处理的文本；省略或传 `-` 时读标准输入
    #[arg(value_name = "TEXT")]
    pub text: Option<String>,
}

pub fn run(ctx: &Ctx, args: &CodeArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);

    match &args.command {
        CodeCommand::Base64(input) => {
            let text = read_input(input.text.as_deref())?;
            let result = if input.decode {
                decode_base64(&text)?
            } else {
                encode_base64(&text)
            };
            emit(&printer, "base64", input.decode, result)
        }
        CodeCommand::Hex(input) => {
            let text = read_input(input.text.as_deref())?;
            let result = if input.decode {
                decode_hex(&text)?
            } else {
                encode_hex(&text)
            };
            emit(&printer, "hex", input.decode, result)
        }
        CodeCommand::Html(input) => {
            let text = read_input(input.text.as_deref())?;
            let result = if input.decode {
                unescape_html(trim_trailing_newline(&text))
            } else {
                escape_html(&text)
            };
            emit(&printer, "html", input.decode, result)
        }
        CodeCommand::Url(input) => {
            let text = read_input(input.text.as_deref())?;
            let result = if input.decode {
                decode_url(trim_trailing_newline(&text))?
            } else {
                encode_url(&text)
            };
            emit(&printer, "url", input.decode, result)
        }
        CodeCommand::Rot13(input) => {
            let text = read_input(input.text.as_deref())?;
            emit(&printer, "rot13", false, rot13(&text))
        }
    }
}

fn emit(printer: &Printer, action: &str, decode: bool, result: String) -> ToolResult {
    if printer.is_json() {
        printer.data(&json!({
            "action": action,
            "decode": decode,
            "result": result,
        }));
    } else {
        printer.line(result);
    }
    Ok(())
}

fn read_input(text: Option<&str>) -> Result<String, FcmdError> {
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

fn trim_trailing_newline(text: &str) -> &str {
    text.trim_end_matches(['\r', '\n'])
}

fn encode_base64(text: &str) -> String {
    STANDARD.encode(text.as_bytes())
}

fn decode_base64(text: &str) -> Result<String, FcmdError> {
    let trimmed = text.trim_end_matches(|c: char| c.is_ascii_whitespace());
    let bytes = STANDARD
        .decode(trimmed)
        .map_err(|err| FcmdError::data(format!("Base64 解码失败: {err}")))?;
    String::from_utf8(bytes)
        .map_err(|err| FcmdError::data(format!("Base64 解码结果不是 UTF-8: {err}")))
}

fn encode_hex(text: &str) -> String {
    let mut result = String::with_capacity(text.len() * 2);
    for byte in text.as_bytes() {
        result.push_str(&format!("{byte:02x}"));
    }
    result
}

fn decode_hex(text: &str) -> Result<String, FcmdError> {
    let cleaned: String = text.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    if !cleaned.len().is_multiple_of(2) {
        return Err(FcmdError::data(
            "Hex 解码失败：字符数必须是偶数（每两个字符一个字节）",
        ));
    }

    let mut bytes = Vec::with_capacity(cleaned.len() / 2);
    let raw = cleaned.as_bytes();
    for pair in raw.chunks(2) {
        let pair = std::str::from_utf8(pair)
            .map_err(|_| FcmdError::data("Hex 解码失败：输入必须是 ASCII 十六进制字符"))?;
        let byte = u8::from_str_radix(pair, 16)
            .map_err(|_| FcmdError::data(format!("Hex 解码失败：{pair:?} 不是合法的十六进制")))?;
        bytes.push(byte);
    }
    String::from_utf8(bytes)
        .map_err(|err| FcmdError::data(format!("Hex 解码结果不是 UTF-8: {err}")))
}

fn encode_url(text: &str) -> String {
    let mut result = String::new();
    for byte in text.as_bytes() {
        let ch = *byte as char;
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '~') {
            result.push(ch);
        } else {
            result.push_str(&format!("%{byte:02X}"));
        }
    }
    result
}

fn decode_url(text: &str) -> Result<String, FcmdError> {
    let bytes = text.as_bytes();
    let mut result = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(high), Some(low)) =
                (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
        {
            result.push(high * 16 + low);
            index += 3;
            continue;
        }
        result.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(result)
        .map_err(|err| FcmdError::data(format!("URL 解码结果不是 UTF-8: {err}")))
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}

fn unescape_html(text: &str) -> String {
    let mut result = String::new();
    let mut rest = text;

    while let Some(index) = rest.find('&') {
        result.push_str(&rest[..index]);
        let after = &rest[index + 1..];
        if let Some(end) = after.find(';') {
            let entity = &after[..end];
            if let Some(value) = decode_entity(entity) {
                result.push_str(&value);
                rest = &after[end + 1..];
                continue;
            }
        }
        result.push('&');
        rest = after;
    }

    result.push_str(rest);
    result
}

fn decode_entity(entity: &str) -> Option<String> {
    match entity {
        "amp" => Some("&".to_string()),
        "lt" => Some("<".to_string()),
        "gt" => Some(">".to_string()),
        "quot" => Some("\"".to_string()),
        "apos" => Some("'".to_string()),
        "nbsp" => Some("\u{a0}".to_string()),
        _ => {
            let code = if let Some(hex) = entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
            {
                u32::from_str_radix(hex, 16).ok()?
            } else {
                let decimal = entity.strip_prefix('#')?;
                decimal.parse::<u32>().ok()?
            };
            char::from_u32(code).map(|ch| ch.to_string())
        }
    }
}

fn rot13(text: &str) -> String {
    text.chars()
        .map(|ch| match ch {
            'a'..='m' | 'A'..='M' => char::from_u32(ch as u32 + 13).unwrap_or(ch),
            'n'..='z' | 'N'..='Z' => char::from_u32(ch as u32 - 13).unwrap_or(ch),
            _ => ch,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trips_utf8() {
        let encoded = encode_base64("你好 fcmd");
        assert_eq!(decode_base64(&encoded).unwrap(), "你好 fcmd");
    }

    #[test]
    fn base64_rejects_invalid_input() {
        let err = decode_base64("not base64!").unwrap_err();
        assert_eq!(err.kind(), "data");
    }

    #[test]
    fn hex_round_trips() {
        let encoded = encode_hex("abc");
        assert_eq!(encoded, "616263");
        assert_eq!(decode_hex("61 62 63").unwrap(), "abc");
    }

    #[test]
    fn url_encodes_everything_but_unreserved() {
        assert_eq!(encode_url("a b/中"), "a%20b%2F%E4%B8%AD");
        assert_eq!(decode_url("a%20b%2F%E4%B8%AD").unwrap(), "a b/中");
    }

    #[test]
    fn html_escapes_and_unescapes() {
        let escaped = escape_html("<a>&\"'");
        assert_eq!(escaped, "&lt;a&gt;&amp;&quot;&#x27;");
        assert_eq!(unescape_html(&escaped), "<a>&\"'");
        assert_eq!(unescape_html("&#x4f60;&#22909;"), "你好");
    }

    #[test]
    fn rot13_is_self_inverse() {
        assert_eq!(rot13("Hello, 世界!"), "Uryyb, 世界!");
        assert_eq!(rot13(&rot13("Hello")), "Hello");
    }
}
