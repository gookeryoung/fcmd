//! `fcmd rand`：强密码、随机整数、自定义字符集字符串与随机字节。
//!
//! 沿旧版 `randtool` 的字符集与边界规则实现；所有随机选择都走操作系统熵源
//! （`getrandom`），并用拒绝采样消除取模偏差。

use clap::{Args, Subcommand, ValueEnum};
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::Serialize;

pub const NAME: &str = "rand";

const MAX_LENGTH: i64 = 1_000_000;
const LOWERCASE: &str = "abcdefghijklmnopqrstuvwxyz";
const UPPERCASE: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const DIGITS: &str = "0123456789";
const SYMBOLS: &str = "!@#$%^&*()-_=+[]{}<>?";
const DEFAULT_STRING_CHARS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

#[derive(Debug, Args)]
pub struct RandArgs {
    #[command(subcommand)]
    pub command: RandCommand,
}

#[derive(Debug, Subcommand)]
pub enum RandCommand {
    /// 生成强密码（至少含大小写字母与数字）
    Password(PasswordArgs),
    /// 生成闭区间内的随机整数
    Number(NumberArgs),
    /// 生成自定义字符集的随机字符串
    String(StringArgs),
    /// 生成随机字节并编码输出
    Bytes(BytesArgs),
}

#[derive(Debug, Args)]
pub struct PasswordArgs {
    /// 密码长度（默认 16，>= 4）
    #[arg(long, default_value_t = 16, allow_hyphen_values = true)]
    pub length: i64,
    /// 不包含符号字符
    #[arg(long)]
    pub no_symbols: bool,
}

#[derive(Debug, Args)]
pub struct NumberArgs {
    /// 最小值（含）
    #[arg(value_name = "MIN", allow_hyphen_values = true)]
    pub min: i64,
    /// 最大值（含）
    #[arg(value_name = "MAX", allow_hyphen_values = true)]
    pub max: i64,
}

#[derive(Debug, Args)]
pub struct StringArgs {
    /// 字符串长度（默认 16，> 0）
    #[arg(long, default_value_t = 16, allow_hyphen_values = true)]
    pub length: i64,
    /// 自定义字符集（空串使用字母 + 数字）
    #[arg(long, default_value = "", allow_hyphen_values = true)]
    pub chars: String,
}

#[derive(Debug, Args)]
pub struct BytesArgs {
    /// 字节数（> 0）
    #[arg(allow_hyphen_values = true)]
    pub length: i64,
    /// 输出编码
    #[arg(long, value_enum, default_value_t = ByteEncoding::Hex)]
    pub encoding: ByteEncoding,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ByteEncoding {
    Hex,
    Base64,
}

impl ByteEncoding {
    fn as_str(self) -> &'static str {
        match self {
            Self::Hex => "hex",
            Self::Base64 => "base64",
        }
    }
}

#[derive(Debug, Serialize)]
struct PasswordReport {
    action: &'static str,
    length: usize,
    symbols: bool,
    value: String,
}

#[derive(Debug, Serialize)]
struct NumberReport {
    action: &'static str,
    min: i64,
    max: i64,
    value: i64,
}

#[derive(Debug, Serialize)]
struct StringReport {
    action: &'static str,
    length: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    chars: Option<String>,
    value: String,
}

#[derive(Debug, Serialize)]
struct BytesReport {
    action: &'static str,
    length: usize,
    encoding: &'static str,
    value: String,
}

pub fn run(ctx: &Ctx, args: &RandArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    match &args.command {
        RandCommand::Password(args) => {
            let symbols = !args.no_symbols;
            let value = generate_password(args.length, symbols)?;
            if printer.is_json() {
                printer.data(&PasswordReport {
                    action: "password",
                    length: value.chars().count(),
                    symbols,
                    value,
                });
            } else {
                printer.line(value);
            }
        }
        RandCommand::Number(args) => {
            let value = generate_number(args.min, args.max)?;
            if printer.is_json() {
                printer.data(&NumberReport {
                    action: "number",
                    min: args.min,
                    max: args.max,
                    value,
                });
            } else {
                printer.line(value.to_string());
            }
        }
        RandCommand::String(args) => {
            let value = generate_string(args.length, &args.chars)?;
            if printer.is_json() {
                printer.data(&StringReport {
                    action: "string",
                    length: value.chars().count(),
                    chars: (!args.chars.is_empty()).then(|| args.chars.clone()),
                    value,
                });
            } else {
                printer.line(value);
            }
        }
        RandCommand::Bytes(args) => {
            let value = generate_bytes(args.length, args.encoding)?;
            if printer.is_json() {
                printer.data(&BytesReport {
                    action: "bytes",
                    length: args.length as usize,
                    encoding: args.encoding.as_str(),
                    value,
                });
            } else {
                printer.line(value);
            }
        }
    }
    Ok(())
}

fn invalid_length(label: &str, length: i64, min: i64) -> FcmdError {
    FcmdError::data(format!(
        "{label}长度必须在 {min}..={MAX_LENGTH} 内，当前：{length}"
    ))
    .with_code("rand.invalid-length")
    .with_hint(format!("提供 {min} 到 {MAX_LENGTH} 之间的整数长度"))
}

fn generate_password(length: i64, symbols: bool) -> Result<String, FcmdError> {
    if !(4..=MAX_LENGTH).contains(&length) {
        return Err(invalid_length("密码", length, 4));
    }
    let mut pools: Vec<Vec<char>> = [LOWERCASE, UPPERCASE, DIGITS]
        .into_iter()
        .map(|pool| pool.chars().collect())
        .collect();
    if symbols {
        pools.push(SYMBOLS.chars().collect());
    }
    let full: Vec<char> = pools.iter().flatten().copied().collect();
    let mut chars = Vec::with_capacity(length as usize);
    // 每个字符类先各取一个，保证强密码的成分要求。
    for pool in &pools {
        let index = random_below(pool.len() as u128)? as usize;
        chars.push(pool[index]);
    }
    while chars.len() < length as usize {
        let index = random_below(full.len() as u128)? as usize;
        chars.push(full[index]);
    }
    // Fisher-Yates 洗牌，避免固定位置泄漏字符类。
    for index in (1..chars.len()).rev() {
        let swap = random_below((index + 1) as u128)? as usize;
        chars.swap(index, swap);
    }
    Ok(chars.into_iter().collect())
}

fn generate_number(min: i64, max: i64) -> Result<i64, FcmdError> {
    if min > max {
        return Err(
            FcmdError::data(format!("min 不能大于 max：min={min}，max={max}"))
                .with_code("rand.invalid-range")
                .with_hint("交换两个参数或检查闭区间上下界"),
        );
    }
    let span = (i128::from(max) - i128::from(min) + 1) as u128;
    let offset = random_below(span)? as i128;
    Ok((i128::from(min) + offset) as i64)
}

fn generate_string(length: i64, chars: &str) -> Result<String, FcmdError> {
    if length <= 0 || length > MAX_LENGTH {
        return Err(invalid_length("字符串", length, 1));
    }
    let alphabet: Vec<char> = if chars.is_empty() {
        DEFAULT_STRING_CHARS.chars().collect()
    } else {
        chars.chars().collect()
    };
    let mut out = String::with_capacity(length as usize);
    for _ in 0..length {
        let index = random_below(alphabet.len() as u128)? as usize;
        out.push(alphabet[index]);
    }
    Ok(out)
}

fn generate_bytes(length: i64, encoding: ByteEncoding) -> Result<String, FcmdError> {
    if length <= 0 || length > MAX_LENGTH {
        return Err(invalid_length("字节", length, 1));
    }
    let mut raw = vec![0_u8; length as usize];
    fill_random(&mut raw)?;
    match encoding {
        ByteEncoding::Hex => {
            let mut out = String::with_capacity(raw.len() * 2);
            for byte in raw {
                use std::fmt::Write as _;
                let _ = write!(out, "{byte:02x}");
            }
            Ok(out)
        }
        ByteEncoding::Base64 => {
            use base64::Engine as _;
            Ok(base64::engine::general_purpose::STANDARD.encode(&raw))
        }
    }
}

/// 返回 [0, span) 的均匀随机数；拒绝采样消除取模偏差。
fn random_below(span: u128) -> Result<u128, FcmdError> {
    if span == 0 {
        return Err(FcmdError::internal("随机数上界为 0"));
    }
    // 2^128 mod span；用 (u128::MAX % span + 1) % span 避免 2^128 溢出。
    let remainder = (u128::MAX % span + 1) % span;
    let limit = if remainder == 0 {
        None
    } else {
        Some(u128::MAX - remainder + 1)
    };
    loop {
        let mut bytes = [0_u8; 16];
        fill_random(&mut bytes)?;
        let sample = u128::from_le_bytes(bytes);
        if let Some(limit) = limit
            && sample >= limit
        {
            continue;
        }
        return Ok(sample % span);
    }
}

fn fill_random(bytes: &mut [u8]) -> Result<(), FcmdError> {
    getrandom::fill(bytes).map_err(|err| {
        FcmdError::failure(format!("读取系统熵源失败：{err}")).with_code("rand.entropy-failed")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_length_and_character_classes() {
        for length in [4, 8, 16, 32] {
            let password = generate_password(length, true).expect("生成密码");
            assert_eq!(password.chars().count() as i64, length);
            assert!(password.chars().any(|ch| ch.is_ascii_lowercase()));
            assert!(password.chars().any(|ch| ch.is_ascii_uppercase()));
            assert!(password.chars().any(|ch| ch.is_ascii_digit()));
            assert!(password.chars().any(|ch| SYMBOLS.contains(ch)));
            assert!(
                password
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || SYMBOLS.contains(ch))
            );
        }
        let plain = generate_password(16, false).expect("无符号密码");
        assert!(plain.chars().all(|ch| ch.is_ascii_alphanumeric()));
        assert!(plain.chars().any(|ch| ch.is_ascii_lowercase()));
        assert!(plain.chars().any(|ch| ch.is_ascii_uppercase()));
        assert!(plain.chars().any(|ch| ch.is_ascii_digit()));
    }

    #[test]
    fn password_rejects_short_and_huge_lengths() {
        for bad in [0, 3, -1, MAX_LENGTH + 1] {
            let err = generate_password(bad, true).expect_err("非法长度");
            assert_eq!(err.exit_code().as_i32(), 4);
            assert_eq!(err.code(), Some("rand.invalid-length"));
        }
    }

    #[test]
    fn number_covers_closed_range_and_full_i64_span() {
        for _ in 0..64 {
            let value = generate_number(10, 12).expect("区间随机数");
            assert!((10..=12).contains(&value));
        }
        assert_eq!(generate_number(7, 7).expect("单点区间"), 7);
        for _ in 0..8 {
            let _ = generate_number(i64::MIN, i64::MAX).expect("完整 i64 区间");
        }
        let err = generate_number(2, 1).expect_err("倒置区间");
        assert_eq!(err.exit_code().as_i32(), 4);
        assert_eq!(err.code(), Some("rand.invalid-range"));
    }

    #[test]
    fn string_uses_default_or_custom_charset() {
        let default = generate_string(32, "").expect("默认字符集");
        assert_eq!(default.chars().count(), 32);
        assert!(default.chars().all(|ch| ch.is_ascii_alphanumeric()));

        let custom = generate_string(24, "ab").expect("自定义字符集");
        assert_eq!(custom.chars().count(), 24);
        assert!(custom.chars().all(|ch| ch == 'a' || ch == 'b'));

        let unicode = generate_string(12, "甲乙丙").expect("Unicode 字符集");
        assert_eq!(unicode.chars().count(), 12);
        assert!(unicode.chars().all(|ch| "甲乙丙".contains(ch)));

        for bad in [0, -2, MAX_LENGTH + 1] {
            let err = generate_string(bad, "").expect_err("非法长度");
            assert_eq!(err.exit_code().as_i32(), 4);
            assert_eq!(err.code(), Some("rand.invalid-length"));
        }
    }

    #[test]
    fn bytes_encodes_hex_and_base64() {
        let hex = generate_bytes(16, ByteEncoding::Hex).expect("hex 随机字节");
        assert_eq!(hex.len(), 32);
        assert!(hex.bytes().all(|byte| byte.is_ascii_hexdigit()));

        let base64 = generate_bytes(16, ByteEncoding::Base64).expect("base64 随机字节");
        use base64::Engine as _;
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(base64)
            .expect("base64 可解码");
        assert_eq!(decoded.len(), 16);

        for bad in [0, -1, MAX_LENGTH + 1] {
            let err = generate_bytes(bad, ByteEncoding::Hex).expect_err("非法长度");
            assert_eq!(err.exit_code().as_i32(), 4);
            assert_eq!(err.code(), Some("rand.invalid-length"));
        }
    }

    #[test]
    fn random_below_respects_small_spans() {
        for span in [1_u128, 2, 3, 62, 95, 1_000_000] {
            for _ in 0..32 {
                assert!(random_below(span).expect("随机数") < span);
            }
        }
        assert_eq!(
            random_below(0).expect_err("上界 0").exit_code().as_i32(),
            70
        );
    }
}
