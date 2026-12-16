//! `fcmd filetime`：读取与设置文件时间戳（modified / accessed / created）。
//!
//! 时间统一按 UTC ISO 8601（秒级）与 Unix 秒输出；无时区的 ISO 文本按 UTC 解释，
//! 不读取系统时区。`set` 默认执行，`--dry-run` 只打印计划。

use std::fs::{self, FileTimes, Metadata, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use clap::{Args, Subcommand};
use fcmd_core::paths::machine_path;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::Serialize;

pub const NAME: &str = "filetime";

#[derive(Debug, Args)]
pub struct FiletimeArgs {
    #[command(subcommand)]
    pub command: FiletimeCommand,
}

#[derive(Debug, Subcommand)]
pub enum FiletimeCommand {
    /// 读取文件时间戳（UTC ISO 8601 与 Unix 秒）
    Get {
        /// 目标文件路径（可传多个）
        #[arg(value_name = "PATH", required = true)]
        paths: Vec<PathBuf>,
    },
    /// 设置文件的修改时间与访问时间
    Set {
        /// 目标文件路径
        #[arg(value_name = "PATH")]
        path: PathBuf,
        /// 修改时间：ISO 8601（Z 或 ±HH:MM）或 @Unix 秒
        #[arg(long, value_name = "TIME")]
        mtime: String,
        /// 访问时间；省略时与 --mtime 相同
        #[arg(long, value_name = "TIME")]
        atime: Option<String>,
        /// 只打印计划，不写入文件
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Stamp {
    iso: String,
    unix: i64,
}

#[derive(Debug)]
struct Timestamps {
    modified: Stamp,
    accessed: Stamp,
    created: Option<Stamp>,
}

#[derive(Debug, Serialize)]
struct FileItem {
    path: String,
    modified: Stamp,
    accessed: Stamp,
    created: Option<Stamp>,
}

#[derive(Debug, Serialize)]
struct GetReport {
    action: &'static str,
    files: Vec<FileItem>,
}

#[derive(Debug, Serialize)]
struct SetReport {
    action: &'static str,
    path: String,
    dry_run: bool,
    mtime: Stamp,
    atime: Stamp,
}

pub fn run(ctx: &Ctx, args: &FiletimeArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);

    match &args.command {
        FiletimeCommand::Get { paths } => {
            let mut items = Vec::with_capacity(paths.len());
            for path in paths {
                let stamps = read_timestamps(path)?;
                items.push(FileItem {
                    path: machine_path(path),
                    modified: stamps.modified,
                    accessed: stamps.accessed,
                    created: stamps.created,
                });
            }
            if printer.is_json() {
                printer.data(&GetReport {
                    action: "get",
                    files: items,
                });
            } else {
                for (index, (path, item)) in paths.iter().zip(items.iter()).enumerate() {
                    if index > 0 {
                        printer.line("");
                    }
                    print_stamps(
                        &printer,
                        path,
                        &item.modified,
                        &item.accessed,
                        item.created.as_ref(),
                    );
                }
            }
        }
        FiletimeCommand::Set {
            path,
            mtime,
            atime,
            dry_run,
        } => {
            let mtime_unix = parse_timestamp(mtime)?;
            let atime_unix = match atime {
                Some(value) => parse_timestamp(value)?,
                None => mtime_unix,
            };
            checked_metadata(path)?;
            let mtime_stamp = stamp_from_unix(mtime_unix);
            let atime_stamp = stamp_from_unix(atime_unix);

            if !*dry_run {
                set_file_times(path, atime_unix, mtime_unix)?;
            }

            if printer.is_json() {
                printer.data(&SetReport {
                    action: "set",
                    path: machine_path(path),
                    dry_run: *dry_run,
                    mtime: mtime_stamp,
                    atime: atime_stamp,
                });
            } else if *dry_run {
                printer.line(format!(
                    "将设置 {}：mtime={}，atime={}",
                    path.display(),
                    mtime_stamp.iso,
                    atime_stamp.iso
                ));
            } else {
                let stamps = read_timestamps(path)?;
                print_stamps(
                    &printer,
                    path,
                    &stamps.modified,
                    &stamps.accessed,
                    stamps.created.as_ref(),
                );
            }
        }
    }

    Ok(())
}

fn print_stamps(
    printer: &Printer,
    path: &Path,
    modified: &Stamp,
    accessed: &Stamp,
    created: Option<&Stamp>,
) {
    printer.line(format!("{}", path.display()));
    printer.line(format!(
        "  modified  {}  (unix={})",
        modified.iso, modified.unix
    ));
    printer.line(format!(
        "  accessed  {}  (unix={})",
        accessed.iso, accessed.unix
    ));
    match created {
        Some(created) => printer.line(format!(
            "  created   {}  (unix={})",
            created.iso, created.unix
        )),
        None => printer.line("  created   unknown"),
    }
}

fn checked_metadata(path: &Path) -> Result<Metadata, FcmdError> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            return Err(FcmdError::data(format!("文件不存在: {}", path.display()))
                .with_code("filetime.path-not-found")
                .with_hint("确认路径拼写正确且文件存在后重试"));
        }
        Err(err) => return Err(read_failed(path, err)),
    };
    if !metadata.is_file() {
        return Err(FcmdError::data(format!("不是普通文件: {}", path.display()))
            .with_code("filetime.not-a-file")
            .with_hint("传入具体文件路径，不要传目录"));
    }
    Ok(metadata)
}

fn read_failed(path: &Path, err: io::Error) -> FcmdError {
    FcmdError::failure(format!("无法读取 {}：{err}", path.display()))
        .with_code("filetime.read-failed")
        .with_hint("确认文件存在且当前用户有读取权限后重试")
}

fn read_timestamps(path: &Path) -> Result<Timestamps, FcmdError> {
    let metadata = checked_metadata(path)?;
    let modified = metadata.modified().map_err(|err| read_failed(path, err))?;
    let accessed = metadata.accessed().map_err(|err| read_failed(path, err))?;
    let created = metadata.created().ok().map(stamp_from_system_time);
    Ok(Timestamps {
        modified: stamp_from_system_time(modified),
        accessed: stamp_from_system_time(accessed),
        created,
    })
}

fn set_file_times(path: &Path, atime_unix: i64, mtime_unix: i64) -> Result<(), FcmdError> {
    let atime = system_time_from_unix(atime_unix)?;
    let mtime = system_time_from_unix(mtime_unix)?;
    let times = FileTimes::new().set_accessed(atime).set_modified(mtime);
    let file = OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(|err| write_failed(path, err))?;
    file.set_times(times).map_err(|err| write_failed(path, err))
}

fn write_failed(path: &Path, err: io::Error) -> FcmdError {
    FcmdError::failure(format!("设置 {} 时间戳失败：{err}", path.display()))
        .with_code("filetime.write-failed")
        .with_hint("确认文件未被占用且当前用户有写权限后重试")
}

fn system_time_from_unix(seconds: i64) -> Result<SystemTime, FcmdError> {
    let duration = Duration::from_secs(seconds.unsigned_abs());
    let time = if seconds >= 0 {
        UNIX_EPOCH.checked_add(duration)
    } else {
        UNIX_EPOCH.checked_sub(duration)
    };
    time.ok_or_else(|| {
        FcmdError::data(format!("时间戳超出系统支持范围: {seconds}"))
            .with_code("filetime.invalid-time")
            .with_hint("换一个更接近当前年代的 ISO 8601 时间或 Unix 秒后重试")
    })
}

fn stamp_from_unix(unix: i64) -> Stamp {
    Stamp {
        iso: format_iso(unix),
        unix,
    }
}

fn stamp_from_system_time(time: SystemTime) -> Stamp {
    let unix = match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => duration.as_secs().min(i64::MAX as u64) as i64,
        Err(err) => {
            let duration = err.duration();
            let mut seconds = duration.as_secs().min(i64::MAX as u64) as i64;
            if duration.subsec_nanos() > 0 {
                seconds = seconds.saturating_add(1);
            }
            -seconds
        }
    };
    stamp_from_unix(unix)
}

fn format_iso(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let seconds_of_day = seconds.rem_euclid(86_400) as u64;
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

/// Howard Hinnant 的 days_from_civil：公历日期（UTC）→ Unix 天数。
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_prime = (i64::from(month) + 9) % 12;
    let day_of_year = (153 * month_prime + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn is_leap_year(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

fn invalid_time(raw: &str, detail: &str) -> FcmdError {
    FcmdError::data(format!("无效的时间戳: {raw}（{detail}）"))
        .with_code("filetime.invalid-time")
        .with_hint("支持 ISO 8601（如 2025-01-02T03:04:05Z 或带 ±08:00）与 @Unix 秒")
}

fn parse_timestamp(raw: &str) -> Result<i64, FcmdError> {
    let text = raw.trim();
    if text.is_empty() {
        return Err(invalid_time(raw, "时间戳不能为空"));
    }
    if let Some(rest) = text.strip_prefix('@') {
        let digits = rest.strip_prefix('-').unwrap_or(rest);
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(invalid_time(raw, "Unix 秒必须是十进制整数"));
        }
        return rest
            .parse::<i64>()
            .map_err(|_| invalid_time(raw, "Unix 秒超出 64 位整数范围"));
    }
    parse_iso_timestamp(raw, text)
}

fn parse_iso_timestamp(raw: &str, text: &str) -> Result<i64, FcmdError> {
    if !text.is_ascii() {
        return Err(invalid_time(raw, "只支持 ASCII 的 ISO 8601 时间"));
    }

    let (body, offset_seconds) = if text.ends_with(['Z', 'z']) {
        (&text[..text.len() - 1], 0_i64)
    } else if let Some(position) =
        (10..text.len()).find(|&index| matches!(text.as_bytes()[index], b'+' | b'-'))
    {
        let offset = parse_offset(raw, &text[position..])?;
        (&text[..position], offset)
    } else {
        (text, 0_i64)
    };

    if body.len() < 10 {
        return Err(invalid_time(raw, "ISO 8601 至少需要 YYYY-MM-DD"));
    }
    let date_part = &body[..10];
    let date_bytes = date_part.as_bytes();
    if date_bytes[4] != b'-' || date_bytes[7] != b'-' {
        return Err(invalid_time(raw, "日期必须是 YYYY-MM-DD"));
    }
    let year = parse_ascii_digits(&date_part[0..4])
        .filter(|year| (1..=9999).contains(year))
        .ok_or_else(|| invalid_time(raw, "年份必须在 0001..=9999"))?;
    let month = parse_ascii_digits(&date_part[5..7])
        .filter(|month| (1..=12).contains(month))
        .ok_or_else(|| invalid_time(raw, "月份必须在 01..=12"))?;
    let day = parse_ascii_digits(&date_part[8..10]).unwrap_or(0);
    if day == 0 || day > days_in_month(i64::from(year), month) {
        return Err(invalid_time(raw, "日期不存在"));
    }

    let seconds_of_day = if body.len() == 10 {
        0_i64
    } else {
        if !matches!(body.as_bytes()[10], b'T' | b' ') {
            return Err(invalid_time(raw, "日期与时间之间用 T 或空格分隔"));
        }
        parse_time_of_day(raw, &body[11..])?
    };

    let days = days_from_civil(i64::from(year), month, day);
    let local_seconds = days * 86_400 + seconds_of_day;
    Ok(local_seconds - offset_seconds)
}

fn parse_offset(raw: &str, suffix: &str) -> Result<i64, FcmdError> {
    let sign = if suffix.starts_with('+') {
        1_i64
    } else {
        -1_i64
    };
    let rest = &suffix[1..];
    let (hour_text, minute_text) = if rest.len() == 5 && rest.as_bytes()[2] == b':' {
        (&rest[..2], &rest[3..])
    } else if rest.len() == 4 {
        (&rest[..2], &rest[2..])
    } else {
        return Err(invalid_time(raw, "时区偏移必须是 ±HH:MM"));
    };
    let hours = parse_ascii_digits(hour_text)
        .filter(|hours| *hours <= 23)
        .ok_or_else(|| invalid_time(raw, "时区小时必须在 00..=23"))?;
    let minutes = parse_ascii_digits(minute_text)
        .filter(|minutes| *minutes <= 59)
        .ok_or_else(|| invalid_time(raw, "时区分钟必须在 00..=59"))?;
    Ok(sign * (i64::from(hours) * 3_600 + i64::from(minutes) * 60))
}

fn parse_time_of_day(raw: &str, input: &str) -> Result<i64, FcmdError> {
    let time_part = match input.find('.') {
        Some(position) => {
            let fraction = &input[position + 1..];
            if fraction.is_empty()
                || !fraction.is_ascii()
                || !fraction.bytes().all(|byte| byte.is_ascii_digit())
            {
                return Err(invalid_time(raw, "秒的小数部分必须是数字"));
            }
            &input[..position]
        }
        None => input,
    };
    let parts: Vec<&str> = time_part.split(':').collect();
    if parts.len() != 3 {
        return Err(invalid_time(raw, "时间必须是 HH:MM:SS"));
    }
    let hour = parse_ascii_digits(parts[0])
        .filter(|hour| *hour <= 23)
        .ok_or_else(|| invalid_time(raw, "小时必须在 00..=23"))?;
    let minute = parse_ascii_digits(parts[1])
        .filter(|minute| *minute <= 59)
        .ok_or_else(|| invalid_time(raw, "分钟必须在 00..=59"))?;
    let second = parse_ascii_digits(parts[2])
        .filter(|second| *second <= 59)
        .ok_or_else(|| invalid_time(raw, "秒必须在 00..=59"))?;
    Ok(i64::from(hour) * 3_600 + i64::from(minute) * 60 + i64::from(second))
}

fn parse_ascii_digits(text: &str) -> Option<u32> {
    if text.is_empty() || !text.is_ascii() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(
        text.bytes()
            .fold(0_u32, |value, byte| value * 10 + u32::from(byte - b'0')),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_unix_seconds() {
        assert_eq!(parse_timestamp("@0").unwrap(), 0);
        assert_eq!(parse_timestamp("@-1").unwrap(), -1);
        assert_eq!(format_iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_iso(-1), "1969-12-31T23:59:59Z");
    }

    #[test]
    fn parse_iso_variants() {
        let utc = parse_timestamp("2025-01-02T03:04:05Z").unwrap();
        assert_eq!(format_iso(utc), "2025-01-02T03:04:05Z");
        assert_eq!(parse_timestamp("2025-01-02 03:04:05").unwrap(), utc);
        assert_eq!(parse_timestamp("2025-01-02T11:04:05+08:00").unwrap(), utc);
        assert_eq!(parse_timestamp("2025-01-02T11:04:05+0800").unwrap(), utc);
        assert_eq!(parse_timestamp("2025-01-02T03:04:05.999Z").unwrap(), utc);
        assert_eq!(
            format_iso(parse_timestamp("2025-01-02").unwrap()),
            "2025-01-02T00:00:00Z"
        );
    }

    #[test]
    fn invalid_timestamps_are_data_errors() {
        for value in [
            "",
            "@",
            "@abc",
            "@1.5",
            "2025-02-30T00:00:00Z",
            "2025-01-02T25:00:00Z",
            "2025-01-02T03:04:05+25:00",
            "2025-01-02T03:04",
            "20250102T030405Z",
        ] {
            let err = parse_timestamp(value).unwrap_err();
            assert_eq!(err.kind(), "data", "输入：{value}");
            assert_eq!(err.code(), Some("filetime.invalid-time"), "输入：{value}");
        }
    }

    #[test]
    fn system_time_before_epoch_formats() {
        let before = UNIX_EPOCH - Duration::from_secs(1);
        let stamp = stamp_from_system_time(before);
        assert_eq!(stamp.unix, -1);
        assert_eq!(stamp.iso, "1969-12-31T23:59:59Z");
    }
}
