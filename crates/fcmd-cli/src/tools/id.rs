//! `fcmd id`：UUID、时间戳与随机字符串。
//!
//! UUID v4 与随机串使用操作系统熵源（`getrandom`），v1 的时钟序列与节点标识也用
//! 随机值填充；时间戳统一输出 UTC ISO 8601（`Z`），避免依赖本机时区数据库。

use std::fmt::Write as _;
use std::time::{SystemTime, UNIX_EPOCH};

use clap::{Args, Subcommand, ValueEnum};
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::Serialize;

pub const NAME: &str = "id";

const UUID_EPOCH_OFFSET_100NS: u64 = 122_192_928_000_000_000;
const MAX_RANDOM_LENGTH: i64 = 1_000_000;
const RANDOM_ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

#[derive(Debug, Args)]
pub struct IdArgs {
    #[command(subcommand)]
    pub command: IdCommand,
}

#[derive(Debug, Subcommand)]
pub enum IdCommand {
    /// 生成 UUID
    #[command(disable_version_flag = true)]
    Uuid(UuidArgs),
    /// 生成当前时间戳
    #[command(disable_version_flag = true)]
    Timestamp(TimestampArgs),
    /// 生成随机字母数字字符串
    #[command(disable_version_flag = true)]
    Random(RandomArgs),
}

#[derive(Debug, Args)]
pub struct UuidArgs {
    /// UUID 版本（1 或 4）
    #[arg(long, value_enum, default_value_t = UuidVersion::V4)]
    pub version: UuidVersion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum UuidVersion {
    #[value(name = "1")]
    V1,
    #[value(name = "4")]
    V4,
}

#[derive(Debug, Args)]
pub struct TimestampArgs {
    /// 时间戳格式
    #[arg(long, value_enum, default_value_t = TimestampFormat::Iso)]
    pub fmt: TimestampFormat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum TimestampFormat {
    Iso,
    Unix,
}

#[derive(Debug, Args)]
pub struct RandomArgs {
    /// 随机字符串长度
    #[arg(long, default_value_t = 16, allow_hyphen_values = true)]
    pub length: i64,
}

#[derive(Debug, Serialize)]
struct UuidReport {
    action: &'static str,
    version: u8,
    value: String,
}

#[derive(Debug, Serialize)]
struct TimestampReport {
    action: &'static str,
    format: &'static str,
    value: String,
}

#[derive(Debug, Serialize)]
struct RandomReport {
    action: &'static str,
    length: usize,
    value: String,
}

pub fn run(ctx: &Ctx, args: &IdArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    match &args.command {
        IdCommand::Uuid(args) => {
            let (version, value) = match args.version {
                UuidVersion::V1 => (1, uuid_v1()?),
                UuidVersion::V4 => (4, uuid_v4()?),
            };
            if printer.is_json() {
                printer.data(&UuidReport {
                    action: "uuid",
                    version,
                    value,
                });
            } else {
                printer.line(value);
            }
            Ok(())
        }
        IdCommand::Timestamp(args) => {
            let (format, value) = match args.fmt {
                TimestampFormat::Iso => ("iso", now_iso()?),
                TimestampFormat::Unix => ("unix", now_unix()?.to_string()),
            };
            if printer.is_json() {
                printer.data(&TimestampReport {
                    action: "timestamp",
                    format,
                    value,
                });
            } else {
                printer.line(value);
            }
            Ok(())
        }
        IdCommand::Random(args) => {
            let value = random_string(args.length)?;
            if printer.is_json() {
                printer.data(&RandomReport {
                    action: "random",
                    length: value.chars().count(),
                    value,
                });
            } else {
                printer.line(value);
            }
            Ok(())
        }
    }
}

fn uuid_v4() -> Result<String, FcmdError> {
    let mut bytes = [0_u8; 16];
    fill_random(&mut bytes)?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Ok(format_uuid(&bytes))
}

fn uuid_v1() -> Result<String, FcmdError> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|err| FcmdError::failure(format!("系统时间早于 Unix 纪元：{err}")))?;
    let timestamp =
        UUID_EPOCH_OFFSET_100NS + now.as_secs() * 10_000_000 + u64::from(now.subsec_nanos() / 100);

    let mut random = [0_u8; 8];
    fill_random(&mut random)?;
    let clock_seq = u16::from_be_bytes([random[0], random[1]]) & 0x3fff;
    let mut node = [0_u8; 6];
    node.copy_from_slice(&random[2..8]);
    // RFC 4122：随机节点应把多播位置 1，明确不是 IEEE 802 地址。
    node[0] |= 0x01;

    let time_low = (timestamp & 0xffff_ffff) as u32;
    let time_mid = ((timestamp >> 32) & 0xffff) as u16;
    let time_hi = (((timestamp >> 48) & 0x0fff) as u16) | 0x1000;
    let clock_seq_hi = ((clock_seq >> 8) as u8 & 0x3f) | 0x80;
    let clock_seq_low = clock_seq as u8;

    Ok(format!(
        "{time_low:08x}-{time_mid:04x}-{time_hi:04x}-{clock_seq_hi:02x}{clock_seq_low:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        node[0], node[1], node[2], node[3], node[4], node[5]
    ))
}

fn format_uuid(bytes: &[u8; 16]) -> String {
    let mut out = String::with_capacity(36);
    for (index, byte) in bytes.iter().enumerate() {
        if matches!(index, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn random_string(length: i64) -> Result<String, FcmdError> {
    if length <= 0 {
        return Err(FcmdError::data(format!(
            "length 必须大于 0，当前: {length}"
        )));
    }
    if length > MAX_RANDOM_LENGTH {
        return Err(FcmdError::data(format!(
            "length 不能超过 {MAX_RANDOM_LENGTH}，当前: {length}"
        )));
    }
    let length = length as usize;
    let mut out = String::with_capacity(length);
    let mut buffer = [0_u8; 64];
    while out.len() < length {
        fill_random(&mut buffer)?;
        for byte in buffer {
            // 248 = 62 * 4，拒绝采样消除取模偏差。
            if byte < 248 {
                out.push(RANDOM_ALPHABET[(byte % 62) as usize] as char);
                if out.len() == length {
                    break;
                }
            }
        }
    }
    Ok(out)
}

fn fill_random(bytes: &mut [u8]) -> Result<(), FcmdError> {
    getrandom::fill(bytes).map_err(|err| FcmdError::failure(format!("读取系统熵源失败：{err}")))
}

fn now_unix() -> Result<u64, FcmdError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .map_err(|err| FcmdError::failure(format!("系统时间早于 Unix 纪元：{err}")))
}

fn now_iso() -> Result<String, FcmdError> {
    Ok(format_iso(now_unix()?))
}

fn format_iso(seconds: u64) -> String {
    let days = (seconds / 86_400) as i64;
    let seconds_of_day = seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    let hour = seconds_of_day / 3_600;
    let minute = (seconds_of_day % 3_600) / 60;
    let second = seconds_of_day % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Howard Hinnant 的 civil_from_days：Unix 天数 → 公历日期（UTC）。
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_uuid_shape(value: &str, version: char) {
        assert_eq!(value.len(), 36);
        let parts: Vec<&str> = value.split('-').collect();
        assert_eq!(
            parts.iter().map(|part| part.len()).collect::<Vec<_>>(),
            vec![8, 4, 4, 4, 12]
        );
        assert_eq!(parts[2].chars().next(), Some(version));
        let variant = parts[3].chars().next().unwrap();
        assert!(matches!(variant, '8' | '9' | 'a' | 'b'));
    }

    #[test]
    fn v4_has_version_and_variant_bits() {
        assert_uuid_shape(&uuid_v4().unwrap(), '4');
    }

    #[test]
    fn v1_has_version_and_variant_bits() {
        assert_uuid_shape(&uuid_v1().unwrap(), '1');
    }

    #[test]
    fn iso_formats_epoch_and_leap_day() {
        assert_eq!(format_iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_iso(1_709_164_800), "2024-02-29T00:00:00Z");
    }

    #[test]
    fn random_string_has_requested_length_and_alphabet() {
        let value = random_string(64).unwrap();
        assert_eq!(value.len(), 64);
        assert!(value.chars().all(|ch| ch.is_ascii_alphanumeric()));
    }

    #[test]
    fn random_rejects_non_positive_length() {
        assert!(random_string(0).is_err());
        assert!(random_string(-1).is_err());
    }
}
