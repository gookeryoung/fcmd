//! `fcmd url`：URL 拆分、查询参数与基础 URL 提取。
//!
//! 零依赖的严格子集实现：按 RFC 3986 的组分切分并保留原始拼写（不做 WHATWG 规范化、
//! 不解析点段）；查询参数按 `application/x-www-form-urlencoded` 解码 / 编码，
//! `+` 视为空格，非法百分号编码或非 UTF-8 按数据错误拒绝。

use clap::{Args, Subcommand};
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde_json::json;

pub const NAME: &str = "url";

#[derive(Debug, Args)]
pub struct UrlArgs {
    #[command(subcommand)]
    pub command: UrlCommand,
}

#[derive(Debug, Subcommand)]
pub enum UrlCommand {
    /// 拆分 URL 为 scheme / netloc / path / query / fragment
    Parse {
        /// 待解析的 URL
        #[arg(value_name = "URL")]
        url: String,
    },
    /// 读取查询参数的第一个值（参数不存在时成功返回 null）
    Query {
        /// URL 字符串
        #[arg(value_name = "URL")]
        url: String,
        /// 查询参数名
        #[arg(value_name = "KEY", allow_hyphen_values = true)]
        key: String,
    },
    /// 向 URL 追加查询参数（保留原查询串，重复键追加）
    #[command(name = "addquery")]
    AddQuery {
        /// 原 URL 字符串
        #[arg(value_name = "URL")]
        url: String,
        /// 参数名
        #[arg(value_name = "KEY", allow_hyphen_values = true)]
        key: String,
        /// 参数值
        #[arg(value_name = "VALUE", allow_hyphen_values = true)]
        value: String,
    },
    /// 提取基础 URL（scheme://netloc）
    #[command(name = "baseurl")]
    BaseUrl {
        /// 完整 URL 字符串
        #[arg(value_name = "URL")]
        url: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct UrlParts {
    scheme: String,
    has_authority: bool,
    netloc: String,
    path: String,
    query: String,
    fragment: String,
}

pub fn run(ctx: &Ctx, args: &UrlArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    match &args.command {
        UrlCommand::Parse { url } => {
            let parts = split_url(url)?;
            if printer.is_json() {
                printer.data(&json!({
                    "action": "parse",
                    "scheme": parts.scheme,
                    "netloc": parts.netloc,
                    "path": parts.path,
                    "query": parts.query,
                    "fragment": parts.fragment,
                }));
            } else {
                printer.line(format!("scheme: {}", parts.scheme));
                printer.line(format!("netloc: {}", parts.netloc));
                printer.line(format!("path: {}", parts.path));
                printer.line(format!("query: {}", parts.query));
                printer.line(format!("fragment: {}", parts.fragment));
            }
        }
        UrlCommand::Query { url, key } => {
            let value = query_value(url, key)?;
            if printer.is_json() {
                printer.data(&json!({
                    "action": "query",
                    "key": key,
                    "result": value,
                }));
            } else if let Some(value) = value {
                printer.line(value);
            } else {
                printer.line(format!("参数不存在: {key}"));
            }
        }
        UrlCommand::AddQuery { url, key, value } => {
            let result = add_query(url, key, value)?;
            if printer.is_json() {
                printer.data(&json!({
                    "action": "addquery",
                    "key": key,
                    "value": value,
                    "result": result,
                }));
            } else {
                printer.line(result);
            }
        }
        UrlCommand::BaseUrl { url } => {
            let result = base_url(url)?;
            if printer.is_json() {
                printer.data(&json!({
                    "action": "baseurl",
                    "result": result,
                }));
            } else {
                printer.line(result);
            }
        }
    }
    Ok(())
}

fn invalid_url(message: impl Into<String>) -> FcmdError {
    FcmdError::data(message)
        .with_code("url.invalid-url")
        .with_hint("提供非空 URL；URL 不能包含换行、制表符或 NUL")
}

fn invalid_encoding(message: impl Into<String>) -> FcmdError {
    FcmdError::data(message)
        .with_code("url.invalid-encoding")
        .with_hint("百分号编码须为 %XX，且解码结果须为合法 UTF-8")
}

fn is_valid_scheme(candidate: &str) -> bool {
    let mut bytes = candidate.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !first.is_ascii_alphabetic() {
        return false;
    }
    bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
}

fn split_once_or_empty(text: &str, delimiter: char) -> (&str, &str) {
    match text.find(delimiter) {
        Some(index) => (&text[..index], &text[index + delimiter.len_utf8()..]),
        None => (text, ""),
    }
}

fn extract_scheme(text: &str) -> (&str, &str) {
    if let Some(colon) = text.find(':') {
        let candidate = &text[..colon];
        if is_valid_scheme(candidate) {
            return (candidate, &text[colon + 1..]);
        }
    }
    ("", text)
}

fn split_url(input: &str) -> Result<UrlParts, FcmdError> {
    if input
        .chars()
        .any(|ch| matches!(ch, '\r' | '\n' | '\t' | '\0'))
    {
        return Err(invalid_url("URL 不能包含换行、制表符或 NUL"));
    }
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(invalid_url("URL 不能为空"));
    }

    let (before_fragment, fragment) = split_once_or_empty(trimmed, '#');
    let (before_query, query) = split_once_or_empty(before_fragment, '?');
    let (scheme, rest) = extract_scheme(before_query);
    let scheme = scheme.to_ascii_lowercase();

    let (has_authority, netloc, path) = if let Some(after) = rest.strip_prefix("//") {
        let (netloc, path) = match after.find('/') {
            Some(index) => (&after[..index], &after[index..]),
            None => (after, ""),
        };
        (true, netloc, path)
    } else {
        (false, "", rest)
    };

    Ok(UrlParts {
        scheme,
        has_authority,
        netloc: netloc.to_string(),
        path: path.to_string(),
        query: query.to_string(),
        fragment: fragment.to_string(),
    })
}

fn unsplit(parts: &UrlParts, query: &str) -> String {
    let mut out = String::new();
    if !parts.scheme.is_empty() {
        out.push_str(&parts.scheme);
        out.push(':');
    }
    if parts.has_authority {
        out.push_str("//");
        out.push_str(&parts.netloc);
    }
    out.push_str(&parts.path);
    if !query.is_empty() {
        out.push('?');
        out.push_str(query);
    }
    if !parts.fragment.is_empty() {
        out.push('#');
        out.push_str(&parts.fragment);
    }
    out
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn decode_component(raw: &str) -> Result<String, FcmdError> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' => {
                if index + 2 >= bytes.len() {
                    return Err(invalid_encoding("查询参数中的百分号编码不完整"));
                }
                let Some(high) = hex_value(bytes[index + 1]) else {
                    return Err(invalid_encoding("查询参数中的百分号编码不是十六进制"));
                };
                let Some(low) = hex_value(bytes[index + 2]) else {
                    return Err(invalid_encoding("查询参数中的百分号编码不是十六进制"));
                };
                out.push(high * 16 + low);
                index += 3;
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| invalid_encoding("查询参数解码后不是合法 UTF-8"))
}

fn encode_component(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(input.len());
    for &byte in input.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            _ => {
                out.push('%');
                out.push(HEX[(byte >> 4) as usize] as char);
                out.push(HEX[(byte & 0x0f) as usize] as char);
            }
        }
    }
    out
}

fn query_pairs(query: &str) -> Result<Vec<(String, String)>, FcmdError> {
    let mut pairs = Vec::new();
    for segment in query.split('&') {
        if segment.is_empty() {
            continue;
        }
        let (raw_key, raw_value) = segment.split_once('=').unwrap_or((segment, ""));
        pairs.push((decode_component(raw_key)?, decode_component(raw_value)?));
    }
    Ok(pairs)
}

fn query_value(url: &str, key: &str) -> Result<Option<String>, FcmdError> {
    let parts = split_url(url)?;
    let pairs = query_pairs(&parts.query)?;
    Ok(pairs
        .into_iter()
        .find(|(candidate, _)| candidate == key)
        .map(|(_, value)| value))
}

fn add_query(url: &str, key: &str, value: &str) -> Result<String, FcmdError> {
    let parts = split_url(url)?;
    let pair = format!("{}={}", encode_component(key), encode_component(value));
    let query = if parts.query.is_empty() {
        pair
    } else {
        format!("{}&{}", parts.query, pair)
    };
    Ok(unsplit(&parts, &query))
}

fn base_url(url: &str) -> Result<String, FcmdError> {
    let parts = split_url(url)?;
    if parts.scheme.is_empty() {
        return Err(FcmdError::data(format!("URL 缺少 scheme：{url:?}"))
            .with_code("url.missing-scheme")
            .with_hint("使用含 scheme 的绝对 URL，例如 https://example.com/path"));
    }
    if parts.netloc.is_empty() {
        return Err(FcmdError::data(format!("URL 缺少 netloc：{url:?}"))
            .with_code("url.missing-netloc")
            .with_hint("使用含主机名的绝对 URL，例如 https://example.com/path"));
    }
    Ok(format!("{}://{}", parts.scheme, parts.netloc))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_absolute_url_without_normalizing() {
        let parts =
            split_url("HTTPS://User:Pass@Example.COM:8443/a/../b?x=1&y=two#top").expect("解析");
        assert_eq!(parts.scheme, "https");
        assert!(parts.has_authority);
        assert_eq!(parts.netloc, "User:Pass@Example.COM:8443");
        assert_eq!(parts.path, "/a/../b");
        assert_eq!(parts.query, "x=1&y=two");
        assert_eq!(parts.fragment, "top");
    }

    #[test]
    fn parses_relative_scheme_without_authority_and_empty_netloc() {
        let relative = split_url("docs/page.html?x=1#f").expect("相对 URL");
        assert_eq!(relative.scheme, "");
        assert!(!relative.has_authority);
        assert_eq!(relative.netloc, "");
        assert_eq!(relative.path, "docs/page.html");
        assert_eq!(relative.query, "x=1");
        assert_eq!(relative.fragment, "f");

        let mailto = split_url("mailto:user@example.com").expect("mailto");
        assert_eq!(mailto.scheme, "mailto");
        assert!(!mailto.has_authority);
        assert_eq!(mailto.netloc, "");
        assert_eq!(mailto.path, "user@example.com");

        let file = split_url("file:///tmp/a.xml").expect("空 authority");
        assert_eq!(file.scheme, "file");
        assert!(file.has_authority);
        assert_eq!(file.netloc, "");
        assert_eq!(file.path, "/tmp/a.xml");

        let invalid_scheme = split_url("1http://example.com").expect("无效 scheme 当路径");
        assert_eq!(invalid_scheme.scheme, "");
        assert_eq!(invalid_scheme.path, "1http://example.com");
    }

    #[test]
    fn rejects_empty_or_control_character_urls() {
        for bad in ["", "   ", "http://example.com/a\nb", "http://x/\t"] {
            let err = split_url(bad).expect_err("非法 URL");
            assert_eq!(err.exit_code().as_i32(), 4, "{bad:?}");
            assert_eq!(err.code(), Some("url.invalid-url"), "{bad:?}");
        }
    }

    #[test]
    fn decodes_and_encodes_form_query_components() {
        assert_eq!(
            decode_component("hello+world").expect("加号"),
            "hello world"
        );
        assert_eq!(decode_component("a%2Fb%3Dc").expect("百分号"), "a/b=c");
        assert_eq!(
            decode_component("%E4%B8%AD%E6%96%87").expect("UTF-8"),
            "中文"
        );
        assert_eq!(encode_component("hello world"), "hello+world");
        assert_eq!(encode_component("a/b=c&中"), "a%2Fb%3Dc%26%E4%B8%AD");
        assert_eq!(encode_component("A_z-9.~"), "A_z-9.~");
    }

    #[test]
    fn rejects_malformed_percent_encoding_and_non_utf8() {
        for bad in ["%", "%2", "%ZZ", "%2G"] {
            let err = decode_component(bad).expect_err("坏编码");
            assert_eq!(err.exit_code().as_i32(), 4, "{bad}");
            assert_eq!(err.code(), Some("url.invalid-encoding"), "{bad}");
        }
        let err = decode_component("%FF").expect_err("非 UTF-8");
        assert_eq!(err.code(), Some("url.invalid-encoding"));
    }

    #[test]
    fn parses_query_pairs_and_returns_first_match() {
        let pairs = query_pairs("a=1&b=hello+world&b=second&empty=&flag").expect("查询串");
        assert_eq!(
            pairs,
            vec![
                ("a".to_string(), "1".to_string()),
                ("b".to_string(), "hello world".to_string()),
                ("b".to_string(), "second".to_string()),
                ("empty".to_string(), String::new()),
                ("flag".to_string(), String::new()),
            ]
        );
        assert_eq!(
            query_value("https://example.com/p?b=hello+world&b=second", "b").expect("query"),
            Some("hello world".to_string())
        );
        assert_eq!(
            query_value("https://example.com/p?empty=", "empty").expect("空值"),
            Some(String::new())
        );
        assert_eq!(
            query_value("https://example.com/p?na%20me=v", "na me").expect("解码键名"),
            Some("v".to_string())
        );
        assert_eq!(
            query_value("https://example.com/p?a=1", "missing").expect("缺失键"),
            None
        );
        let err = query_value("https://example.com/p?a=%ZZ", "a").expect_err("坏查询串");
        assert_eq!(err.code(), Some("url.invalid-encoding"));
    }

    #[test]
    fn add_query_preserves_existing_raw_query_and_fragment() {
        assert_eq!(
            add_query("https://example.com/path?a=1#frag", "b", "hello world").expect("追加"),
            "https://example.com/path?a=1&b=hello+world#frag"
        );
        assert_eq!(
            add_query("https://example.com/path", "k", "中").expect("无查询串"),
            "https://example.com/path?k=%E4%B8%AD"
        );
        assert_eq!(
            add_query("https://example.com/path?", "k", "v").expect("空查询串"),
            "https://example.com/path?k=v"
        );
        assert_eq!(
            add_query("https://example.com/path?k=1#f", "k", "2").expect("重复键追加"),
            "https://example.com/path?k=1&k=2#f"
        );
        assert_eq!(
            add_query("file:///tmp/a.xml", "k", "v").expect("空 authority 保留"),
            "file:///tmp/a.xml?k=v"
        );
    }

    #[test]
    fn base_url_requires_scheme_and_netloc() {
        assert_eq!(
            base_url("https://example.com:8443/a?x=1#f").expect("基础 URL"),
            "https://example.com:8443"
        );
        assert_eq!(
            base_url("HTTP://Example.COM/a").expect("scheme 小写"),
            "http://Example.COM"
        );
        let err = base_url("example.com/a").expect_err("缺 scheme");
        assert_eq!(err.exit_code().as_i32(), 4);
        assert_eq!(err.code(), Some("url.missing-scheme"));
        let err = base_url("https:/path").expect_err("缺 netloc");
        assert_eq!(err.exit_code().as_i32(), 4);
        assert_eq!(err.code(), Some("url.missing-netloc"));
    }
}
