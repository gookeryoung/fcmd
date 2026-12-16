//! `fcmd time`：当前时间、解析、Unix 时间戳、时区转换与系统时区查询。
//!
//! 时区默认固定为 UTC+8（`+08:00`），不依赖时区数据库或外部 crate；`--tz` 接受固定偏移
//! （如 `+8`、`+05:30`、`UTC`）或 `system`（读取操作系统当前偏移）。内部计算基于前推格里历
//! 与 Unix 秒，支持年份 `0001..=9999`。

use std::time::{SystemTime, UNIX_EPOCH};

use clap::{Args, Subcommand};
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde_json::json;

use crate::tools::common;

pub const NAME: &str = "time";

const DEFAULT_TZ: &str = "+08:00";
const DEFAULT_FORMAT: &str = "%Y-%m-%d %H:%M:%S";
const SECONDS_PER_DAY: i64 = 86_400;
const MIN_OFFSET_MINUTES: i32 = -12 * 60;
const MAX_OFFSET_MINUTES: i32 = 14 * 60;

#[derive(Debug, Args)]
pub struct TimeArgs {
    #[command(subcommand)]
    pub command: TimeCommand,
}

#[derive(Debug, Subcommand)]
pub enum TimeCommand {
    /// 显示当前时间（默认 UTC+8）
    Now {
        /// 输出时区：固定偏移（如 +8、+05:30、UTC）或 system；默认 +08:00
        #[arg(
            long,
            value_name = "TZ",
            default_value = DEFAULT_TZ,
            allow_hyphen_values = true
        )]
        tz: String,
        /// 输出格式（strftime 子集：%Y %m %d %H %M %S %z %Z %F %T %%）
        #[arg(long, value_name = "FORMAT", default_value = DEFAULT_FORMAT)]
        format: String,
    },
    /// 解析时间字符串并规范化输出
    Parse {
        /// 时间字符串：YYYY-MM-DD HH:MM:SS 或 ISO 8601，可带小数秒与 Z / ±HH:MM
        #[arg(value_name = "TIME")]
        time: String,
        /// 输出时区（无显式偏移的输入按此时区解释）或 system；默认 +08:00
        #[arg(
            long,
            value_name = "TZ",
            default_value = DEFAULT_TZ,
            allow_hyphen_values = true
        )]
        tz: String,
        /// 输出格式（strftime 子集）
        #[arg(long, value_name = "FORMAT", default_value = DEFAULT_FORMAT)]
        format: String,
    },
    /// 时间字符串转 Unix 时间戳（秒）
    Unix {
        /// 时间字符串：YYYY-MM-DD HH:MM:SS 或 ISO 8601，可带 Z / ±HH:MM
        #[arg(value_name = "TIME")]
        time: String,
        /// 解释无显式偏移输入所用的时区，或 system；默认 +08:00
        #[arg(
            long,
            value_name = "TZ",
            default_value = DEFAULT_TZ,
            allow_hyphen_values = true
        )]
        tz: String,
    },
    /// Unix 时间戳（秒）转时间
    #[command(name = "fromunix")]
    Fromunix {
        /// Unix 时间戳（秒，可为负）
        #[arg(value_name = "TS", allow_hyphen_values = true)]
        ts: i64,
        /// 输出时区：固定偏移或 system；默认 +08:00
        #[arg(
            long,
            value_name = "TZ",
            default_value = DEFAULT_TZ,
            allow_hyphen_values = true
        )]
        tz: String,
        /// 输出格式（strftime 子集）
        #[arg(long, value_name = "FORMAT", default_value = DEFAULT_FORMAT)]
        format: String,
    },
    /// 时区转换
    Convert {
        /// 时间字符串：YYYY-MM-DD HH:MM:SS 或 ISO 8601，可带 Z / ±HH:MM
        #[arg(value_name = "TIME")]
        time: String,
        /// 目标时区：固定偏移或 system
        #[arg(long, value_name = "TZ", allow_hyphen_values = true)]
        target_tz: String,
        /// 源时区（输入无显式偏移时使用），默认 +08:00
        #[arg(
            long,
            value_name = "TZ",
            default_value = DEFAULT_TZ,
            allow_hyphen_values = true
        )]
        from_tz: String,
        /// 输出格式（strftime 子集）
        #[arg(long, value_name = "FORMAT", default_value = DEFAULT_FORMAT)]
        format: String,
    },
    /// 查看系统时区（名称与当前 UTC 偏移）
    Tz,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CivilTime {
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ZonedTime {
    civil: CivilTime,
    offset_minutes: i32,
    unix: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ParsedTime {
    civil: CivilTime,
    explicit_offset: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SystemZone {
    name: Option<String>,
    offset_minutes: i32,
}

pub fn run(ctx: &Ctx, args: &TimeArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);

    match &args.command {
        TimeCommand::Now { tz, format } => {
            let offset = resolve_zone(tz)?;
            let unix = now_unix()?;
            let zoned = from_unix(unix, offset)?;
            let formatted = format_civil(&zoned, format)?;
            emit_time(&printer, "now", &zoned, &formatted);
        }
        TimeCommand::Parse { time, tz, format } => {
            let parsed = parse_time_input(time)?;
            let offset = resolve_zone(tz)?;
            let source_offset = parsed.explicit_offset.unwrap_or(offset);
            let unix = civil_to_unix(parsed.civil, source_offset);
            let zoned = from_unix(unix, offset)?;
            let formatted = format_civil(&zoned, format)?;
            emit_time(&printer, "parse", &zoned, &formatted);
        }
        TimeCommand::Unix { time, tz } => {
            let parsed = parse_time_input(time)?;
            let offset = resolve_zone(tz)?;
            let source_offset = parsed.explicit_offset.unwrap_or(offset);
            let unix = civil_to_unix(parsed.civil, source_offset);
            let value = json!({
                "action": "unix",
                "result": unix,
                "timezone": format_offset(source_offset),
                "offset_minutes": source_offset,
            });
            printer.emit(&value, |printer| printer.line(unix.to_string()));
        }
        TimeCommand::Fromunix {
            ts,
            tz,
            format,
        } => {
            let offset = resolve_zone(tz)?;
            let zoned = from_unix(*ts, offset)?;
            let formatted = format_civil(&zoned, format)?;
            emit_time(&printer, "fromunix", &zoned, &formatted);
        }
        TimeCommand::Convert {
            time,
            target_tz,
            from_tz,
            format,
        } => {
            let parsed = parse_time_input(time)?;
            let from_offset = resolve_zone(from_tz)?;
            let target_offset = resolve_zone(target_tz)?;
            let source_offset = parsed.explicit_offset.unwrap_or(from_offset);
            let unix = civil_to_unix(parsed.civil, source_offset);
            let zoned = from_unix(unix, target_offset)?;
            let formatted = format_civil(&zoned, format)?;
            emit_time(&printer, "convert", &zoned, &formatted);
        }
        TimeCommand::Tz => {
            let SystemZone {
                name,
                offset_minutes,
            } = system_timezone()?;
            let offset = format_offset(offset_minutes);
            let text = match &name {
                Some(name) => format!("name: {name}\noffset: {offset}"),
                None => format!("offset: {offset}"),
            };
            let value = json!({
                "action": "tz",
                "name": name,
                "timezone": offset,
                "offset_minutes": offset_minutes,
            });
            printer.emit(&value, |printer| {
                for line in text.lines() {
                    printer.line(line);
                }
            });
        }
    }

    Ok(())
}

fn emit_time(printer: &Printer, action: &str, zoned: &ZonedTime, formatted: &str) {
    let value = json!({
        "action": action,
        "result": formatted,
        "timezone": format_offset(zoned.offset_minutes),
        "offset_minutes": zoned.offset_minutes,
        "unix": zoned.unix,
    });
    printer.emit(&value, |printer| printer.line(formatted));
}

fn resolve_zone(raw: &str) -> Result<i32, FcmdError> {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("system") {
        return Ok(system_timezone()?.offset_minutes);
    }
    parse_offset_minutes(trimmed).ok_or_else(|| invalid_timezone(raw))
}

fn parse_offset_minutes(raw: &str) -> Option<i32> {
    let text = raw.trim();
    if text.is_empty() || !text.is_ascii() {
        return None;
    }
    if text.eq_ignore_ascii_case("z")
        || text.eq_ignore_ascii_case("utc")
        || text.eq_ignore_ascii_case("gmt")
    {
        return Some(0);
    }
    let body = if text.len() >= 3
        && (text[..3].eq_ignore_ascii_case("utc") || text[..3].eq_ignore_ascii_case("gmt"))
    {
        &text[3..]
    } else {
        text
    }
    .trim();
    let (sign, digits) = if let Some(rest) = body.strip_prefix('+') {
        (1_i32, rest)
    } else {
        (-1_i32, body.strip_prefix('-')?)
    };
    let (hours, minutes) = if let Some((hour_text, minute_text)) = digits.split_once(':') {
        if minute_text.len() != 2 {
            return None;
        }
        (
            parse_short_number(hour_text)?,
            parse_short_number(minute_text)?,
        )
    } else if digits.len() == 4 {
        (
            parse_short_number(&digits[..2])?,
            parse_short_number(&digits[2..])?,
        )
    } else {
        (parse_short_number(digits)?, 0)
    };
    if minutes >= 60 {
        return None;
    }
    let total = (hours as i32) * 60 + (minutes as i32);
    let offset = sign.checked_mul(total)?;
    if !(MIN_OFFSET_MINUTES..=MAX_OFFSET_MINUTES).contains(&offset) {
        return None;
    }
    Some(offset)
}

fn parse_short_number(text: &str) -> Option<u32> {
    if text.is_empty() || text.len() > 2 || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse::<u32>().ok()
}

fn format_offset(offset_minutes: i32) -> String {
    let sign = if offset_minutes < 0 { '-' } else { '+' };
    let absolute = offset_minutes.abs();
    format!("{sign}{:02}:{:02}", absolute / 60, absolute % 60)
}

fn format_offset_compact(offset_minutes: i32) -> String {
    let sign = if offset_minutes < 0 { '-' } else { '+' };
    let absolute = offset_minutes.abs();
    format!("{sign}{:02}{:02}", absolute / 60, absolute % 60)
}

fn parse_time_input(raw: &str) -> Result<ParsedTime, FcmdError> {
    let text = raw.trim();
    if text.len() < 19 || !text.is_ascii() {
        return Err(invalid_time(raw));
    }
    let bytes = text.as_bytes();
    if bytes[4] != b'-'
        || bytes[7] != b'-'
        || !matches!(bytes[10], b' ' | b'T' | b't')
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return Err(invalid_time(raw));
    }

    let year = i64::from(parse_digits(&bytes[0..4]).ok_or_else(|| invalid_time(raw))?);
    let month = parse_digits(&bytes[5..7]).ok_or_else(|| invalid_time(raw))?;
    let day = parse_digits(&bytes[8..10]).ok_or_else(|| invalid_time(raw))?;
    let hour = parse_digits(&bytes[11..13]).ok_or_else(|| invalid_time(raw))?;
    let minute = parse_digits(&bytes[14..16]).ok_or_else(|| invalid_time(raw))?;
    let second = parse_digits(&bytes[17..19]).ok_or_else(|| invalid_time(raw))?;

    let mut rest = &text[19..];
    if let Some(after_dot) = rest.strip_prefix('.') {
        let digits_end = after_dot
            .as_bytes()
            .iter()
            .position(|byte| !byte.is_ascii_digit())
            .unwrap_or(after_dot.len());
        if digits_end == 0 {
            return Err(invalid_time(raw));
        }
        rest = &after_dot[digits_end..];
    }
    let explicit_offset = if rest.is_empty() {
        None
    } else if rest.eq_ignore_ascii_case("z") {
        Some(0)
    } else {
        Some(parse_offset_minutes(rest).ok_or_else(|| invalid_time(raw))?)
    };

    let civil = validate_civil(year, month, day, hour, minute, second)
        .ok_or_else(|| invalid_time(raw))?;
    Ok(ParsedTime {
        civil,
        explicit_offset,
    })
}

fn parse_digits(bytes: &[u8]) -> Option<u32> {
    if bytes.is_empty() {
        return None;
    }
    let mut value: u32 = 0;
    for byte in bytes {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value
            .checked_mul(10)?
            .checked_add(u32::from(byte - b'0'))?;
    }
    Some(value)
}

fn validate_civil(
    year: i64,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> Option<CivilTime> {
    if !(1..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    let max_day = common::days_in_month(year, month);
    if day == 0 || day > max_day {
        return None;
    }
    Some(CivilTime {
        year: year as i32,
        month,
        day,
        hour,
        minute,
        second,
    })
}

fn format_civil(zoned: &ZonedTime, format: &str) -> Result<String, FcmdError> {
    let civil = zoned.civil;
    let mut output = String::new();
    let mut chars = format.chars();
    while let Some(ch) = chars.next() {
        if ch != '%' {
            output.push(ch);
            continue;
        }
        let Some(spec) = chars.next() else {
            return Err(invalid_format(format));
        };
        match spec {
            '%' => output.push('%'),
            'Y' => output.push_str(&format!("{:04}", civil.year)),
            'm' => output.push_str(&format!("{:02}", civil.month)),
            'd' => output.push_str(&format!("{:02}", civil.day)),
            'H' => output.push_str(&format!("{:02}", civil.hour)),
            'M' => output.push_str(&format!("{:02}", civil.minute)),
            'S' => output.push_str(&format!("{:02}", civil.second)),
            'z' => output.push_str(&format_offset_compact(zoned.offset_minutes)),
            'Z' => output.push_str(&format_offset(zoned.offset_minutes)),
            'F' => output.push_str(&format!(
                "{:04}-{:02}-{:02}",
                civil.year, civil.month, civil.day
            )),
            'T' => output.push_str(&format!(
                "{:02}:{:02}:{:02}",
                civil.hour, civil.minute, civil.second
            )),
            _ => return Err(invalid_format(format)),
        }
    }
    Ok(output)
}

fn now_unix() -> Result<i64, FcmdError> {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(duration) => i64::try_from(duration.as_secs())
            .map_err(|_| FcmdError::failure("系统时间超出 Unix 时间戳范围")),
        Err(error) => {
            let duration = error.duration();
            let seconds = i64::try_from(duration.as_secs())
                .map_err(|_| FcmdError::failure("系统时间超出 Unix 时间戳范围"))?;
            if duration.subsec_nanos() == 0 {
                Ok(-seconds)
            } else {
                Ok(-seconds - 1)
            }
        }
    }
}

fn civil_to_unix(civil: CivilTime, offset_minutes: i32) -> i64 {
    let days = days_from_civil(i64::from(civil.year), civil.month, civil.day);
    let seconds_of_day = i64::from(civil.hour) * 3600
        + i64::from(civil.minute) * 60
        + i64::from(civil.second);
    days * SECONDS_PER_DAY + seconds_of_day - i64::from(offset_minutes) * 60
}

fn from_unix(unix: i64, offset_minutes: i32) -> Result<ZonedTime, FcmdError> {
    let offset_seconds = i64::from(offset_minutes) * 60;
    let local_seconds = unix
        .checked_add(offset_seconds)
        .ok_or_else(out_of_range)?;
    let days = local_seconds.div_euclid(SECONDS_PER_DAY);
    let seconds_of_day = local_seconds.rem_euclid(SECONDS_PER_DAY);
    let (year, month, day) = civil_from_days(days);
    if !(1..=9999).contains(&year) {
        return Err(out_of_range());
    }
    Ok(ZonedTime {
        civil: CivilTime {
            year: year as i32,
            month,
            day,
            hour: (seconds_of_day / 3600) as u32,
            minute: ((seconds_of_day % 3600) / 60) as u32,
            second: (seconds_of_day % 60) as u32,
        },
        offset_minutes,
        unix,
    })
}

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let adjusted_year = if month <= 2 { year - 1 } else { year };
    let era = if adjusted_year >= 0 {
        adjusted_year
    } else {
        adjusted_year - 399
    } / 400;
    let year_of_era = adjusted_year - era * 400;
    let month_prime = if month > 2 {
        i64::from(month - 3)
    } else {
        i64::from(month) + 9
    };
    let day_of_year = (153 * month_prime + 2) / 5 + i64::from(day) - 1;
    let day_of_era =
        year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let shifted = days + 719_468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    } / 146_097;
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month as u32, day as u32)
}

fn invalid_time(raw: &str) -> FcmdError {
    FcmdError::data(format!(
        "无法解析时间 {raw:?}（期望 YYYY-MM-DD HH:MM:SS 或 ISO 8601，可带小数秒与 Z / ±HH:MM 偏移）"
    ))
    .with_code("time.invalid-time")
    .with_hint("例如 2024-01-01 08:00:00 或 2024-01-01T00:00:00+08:00")
}

fn invalid_timezone(raw: &str) -> FcmdError {
    FcmdError::data(format!("无效的时区: {raw}"))
        .with_code("time.invalid-timezone")
        .with_hint("使用固定偏移（如 +8、+05:30、UTC）或 system 表示系统时区")
}

fn invalid_format(format: &str) -> FcmdError {
    FcmdError::data(format!(
        "无效的时间格式: {format:?}（含不支持的 % 指令或末尾 %）"
    ))
    .with_code("time.invalid-format")
    .with_hint("支持 %Y %m %d %H %M %S %z %Z %F %T %%")
}

fn out_of_range() -> FcmdError {
    FcmdError::data("时间超出支持范围（年份 0001..=9999）")
        .with_code("time.out-of-range")
        .with_hint("Unix 时间戳需能换算到 0001-01-01 到 9999-12-31 之间")
}

fn system_timezone_unavailable() -> FcmdError {
    FcmdError::failure("无法读取系统时区")
        .with_code("time.system-timezone-unavailable")
        .with_hint("用 --tz +8 等固定偏移显式指定时区")
}

fn system_timezone() -> Result<SystemZone, FcmdError> {
    #[cfg(windows)]
    {
        let output = std::process::Command::new("reg")
            .args([
                "query",
                r"HKLM\SYSTEM\CurrentControlSet\Control\TimeZoneInformation",
            ])
            .output()
            .map_err(|_| system_timezone_unavailable())?;
        if !output.status.success() {
            return Err(system_timezone_unavailable());
        }
        let text = String::from_utf8_lossy(&output.stdout);
        parse_windows_timezone_output(&text).ok_or_else(system_timezone_unavailable)
    }
    #[cfg(not(windows))]
    {
        let output = std::process::Command::new("date")
            .arg("+%z")
            .output()
            .map_err(|_| system_timezone_unavailable())?;
        if !output.status.success() {
            return Err(system_timezone_unavailable());
        }
        let raw = String::from_utf8_lossy(&output.stdout);
        let offset_minutes =
            parse_offset_minutes(raw.trim()).ok_or_else(system_timezone_unavailable)?;
        Ok(SystemZone {
            name: unix_timezone_name(),
            offset_minutes,
        })
    }
}

#[cfg(windows)]
fn parse_windows_timezone_output(text: &str) -> Option<SystemZone> {
    let mut bias = None;
    let mut name = None;
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(key) = parts.next() else {
            continue;
        };
        let Some(kind) = parts.next() else {
            continue;
        };
        if key.eq_ignore_ascii_case("ActiveTimeBias") && kind.eq_ignore_ascii_case("REG_DWORD") {
            let value = parts.next()?;
            let hex = value
                .strip_prefix("0x")
                .or_else(|| value.strip_prefix("0X"))?;
            bias = Some(u32::from_str_radix(hex, 16).ok()? as i32);
        } else if key.eq_ignore_ascii_case("TimeZoneKeyName")
            && kind.eq_ignore_ascii_case("REG_SZ")
        {
            let value = parts.collect::<Vec<_>>().join(" ");
            if !value.is_empty() {
                name = Some(value);
            }
        }
    }
    let bias = bias?;
    Some(SystemZone {
        name,
        offset_minutes: bias.checked_neg()?,
    })
}

#[cfg(not(windows))]
fn unix_timezone_name() -> Option<String> {
    if let Ok(tz) = std::env::var("TZ") {
        let trimmed = tz.trim().trim_start_matches(':');
        if !trimmed.is_empty() && !trimmed.starts_with('/') {
            return Some(trimmed.to_string());
        }
        if let Some(name) = extract_zone_name(trimmed) {
            return Some(name);
        }
    }
    if let Ok(text) = std::fs::read_to_string("/etc/timezone") {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    if let Some(name) = std::fs::read_link("/etc/localtime")
        .ok()
        .and_then(|target| extract_zone_name(&target.to_string_lossy()))
    {
        return Some(name);
    }
    None
}

#[cfg(not(windows))]
fn extract_zone_name(path: &str) -> Option<String> {
    let normalized = path.replace('\\', "/");
    let marker = "zoneinfo/";
    let index = normalized.find(marker)?;
    let name = normalized[index + marker.len()..].trim_matches('/');
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_legacy_and_iso_times() {
        let parsed = parse_time_input("2024-01-01 08:00:00").unwrap();
        assert_eq!(
            parsed.civil,
            CivilTime {
                year: 2024,
                month: 1,
                day: 1,
                hour: 8,
                minute: 0,
                second: 0,
            }
        );
        assert_eq!(parsed.explicit_offset, None);

        let parsed = parse_time_input("2024-01-01T00:00:00Z").unwrap();
        assert_eq!(parsed.explicit_offset, Some(0));

        let parsed = parse_time_input("2024-01-01T08:30:00.123456+05:30").unwrap();
        assert_eq!(parsed.civil.hour, 8);
        assert_eq!(parsed.civil.minute, 30);
        assert_eq!(parsed.explicit_offset, Some(330));
        assert!(parse_time_input("2024-02-29 00:00:00").is_ok());

        for bad in [
            "2024-02-30 00:00:00",
            "2023-02-29 00:00:00",
            "2024-01-01",
            "2024-01-01 24:00:00",
            "2024-01-01 00:00:00+15:00",
            "2024-01-01T00:00:00.abcZ",
            "not a time",
        ] {
            assert_eq!(
                parse_time_input(bad).unwrap_err().code(),
                Some("time.invalid-time"),
                "输入 {bad:?}"
            );
        }
    }

    #[test]
    fn parses_fixed_offset_timezones() {
        for (raw, minutes) in [
            ("+8", 480),
            ("+08:00", 480),
            ("+0800", 480),
            ("-5", -300),
            ("-05:30", -330),
            ("UTC", 0),
            ("Z", 0),
            ("UTC+8", 480),
            ("GMT-05:00", -300),
            ("+14:00", 840),
            ("-12:00", -720),
        ] {
            assert_eq!(parse_offset_minutes(raw), Some(minutes), "输入 {raw:?}");
        }
        for bad in [
            "",
            "Asia/Shanghai",
            "+15:00",
            "-12:30",
            "+8:60",
            "+830",
            "8",
            "UTC+",
        ] {
            assert_eq!(parse_offset_minutes(bad), None, "应拒绝 {bad:?}");
        }
        assert_eq!(format_offset(480), "+08:00");
        assert_eq!(format_offset(-330), "-05:30");
        assert_eq!(format_offset_compact(480), "+0800");
        assert_eq!(format_offset_compact(-330), "-0530");
    }

    #[test]
    fn formats_and_converts_fixed_times() {
        let zoned = from_unix(1_704_067_200, 480).unwrap();
        assert_eq!(
            zoned.civil,
            CivilTime {
                year: 2024,
                month: 1,
                day: 1,
                hour: 8,
                minute: 0,
                second: 0,
            }
        );
        assert_eq!(
            format_civil(&zoned, DEFAULT_FORMAT).unwrap(),
            "2024-01-01 08:00:00"
        );
        assert_eq!(
            format_civil(&zoned, "%F %T %z %Z %%").unwrap(),
            "2024-01-01 08:00:00 +0800 +08:00 %"
        );

        let utc = from_unix(1_704_067_200, 0).unwrap();
        assert_eq!(
            format_civil(&utc, "%F %T").unwrap(),
            "2024-01-01 00:00:00"
        );

        let negative = from_unix(-1, 0).unwrap();
        assert_eq!(
            format_civil(&negative, "%F %T").unwrap(),
            "1969-12-31 23:59:59"
        );

        assert_eq!(
            civil_to_unix(
                CivilTime {
                    year: 2024,
                    month: 1,
                    day: 1,
                    hour: 8,
                    minute: 0,
                    second: 0,
                },
                480
            ),
            1_704_067_200
        );
        assert_eq!(
            civil_to_unix(
                CivilTime {
                    year: 2000,
                    month: 1,
                    day: 1,
                    hour: 0,
                    minute: 0,
                    second: 0,
                },
                0
            ),
            946_684_800
        );

        let leap = CivilTime {
            year: 2024,
            month: 2,
            day: 29,
            hour: 12,
            minute: 34,
            second: 56,
        };
        let leap_unix = civil_to_unix(leap, 480);
        let roundtrip = from_unix(leap_unix, 480).unwrap();
        assert_eq!(roundtrip.civil, leap);
        assert_eq!(roundtrip.unix, leap_unix);

        assert_eq!(
            from_unix(i64::MAX, 0).unwrap_err().code(),
            Some("time.out-of-range")
        );
        assert_eq!(
            format_civil(&zoned, "%Q").unwrap_err().code(),
            Some("time.invalid-format")
        );
        assert_eq!(
            format_civil(&zoned, "bad %").unwrap_err().code(),
            Some("time.invalid-format")
        );
    }

    #[cfg(windows)]
    #[test]
    fn parses_windows_timezone_registry_output() {
        let sample = "\r\nHKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Control\\TimeZoneInformation\r\n    ActiveTimeBias    REG_DWORD    0xfffffe20\r\n    TimeZoneKeyName    REG_SZ    China Standard Time\r\n";
        let zone = parse_windows_timezone_output(sample).unwrap();
        assert_eq!(zone.name.as_deref(), Some("China Standard Time"));
        assert_eq!(zone.offset_minutes, 480);
    }
}