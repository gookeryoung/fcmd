//! `fcmd date`：ISO 日期加减、工作日、差值与比较。
//!
//! 只接受严格的 `YYYY-MM-DD`，日期算法是纯整数的前推格里历，不依赖系统时区。
//! 工作日只排除周六、周日，不读取节假日表。

use clap::{Args, Subcommand};
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde_json::json;

pub const NAME: &str = "date";

#[derive(Debug, Args)]
pub struct DateArgs {
    #[command(subcommand)]
    pub command: DateCommand,
}

#[derive(Debug, Subcommand)]
pub enum DateCommand {
    /// 日期加减天数
    Add {
        /// 起始日期（YYYY-MM-DD）
        #[arg(value_name = "DATE")]
        date: String,
        /// 偏移天数：正数向后，负数向前
        #[arg(value_name = "DAYS", allow_hyphen_values = true)]
        days: i64,
    },
    /// 计算闭区间内的工作日数（只排除周六、周日）
    Workdays {
        /// 起始日期（YYYY-MM-DD）
        #[arg(value_name = "START")]
        start: String,
        /// 结束日期（YYYY-MM-DD）
        #[arg(value_name = "END")]
        end: String,
    },
    /// 计算 date2 - date1 的天数
    Diff {
        /// 第一个日期（YYYY-MM-DD）
        #[arg(value_name = "DATE1")]
        date1: String,
        /// 第二个日期（YYYY-MM-DD）
        #[arg(value_name = "DATE2")]
        date2: String,
    },
    /// 比较两个日期的先后
    Compare {
        /// 第一个日期（YYYY-MM-DD）
        #[arg(value_name = "DATE1")]
        date1: String,
        /// 第二个日期（YYYY-MM-DD）
        #[arg(value_name = "DATE2")]
        date2: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Date {
    year: i32,
    month: u32,
    day: u32,
}

pub fn run(ctx: &Ctx, args: &DateArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);

    match &args.command {
        DateCommand::Add { date, days } => {
            let start = parse_date(date)?;
            let result = add_days(start, *days)?;
            let value = format_date(result);
            emit(
                &printer,
                json!({
                    "action": "add",
                    "date": date,
                    "days": days,
                    "result": value,
                }),
                &value,
            );
        }
        DateCommand::Workdays { start, end } => {
            let start = parse_date(start)?;
            let end = parse_date(end)?;
            let result = count_workdays(start, end);
            emit(
                &printer,
                json!({
                    "action": "workdays",
                    "start": format_date(start),
                    "end": format_date(end),
                    "result": result,
                }),
                &result.to_string(),
            );
        }
        DateCommand::Diff { date1, date2 } => {
            let left = parse_date(date1)?;
            let right = parse_date(date2)?;
            let result = days_from_civil(right) - days_from_civil(left);
            emit(
                &printer,
                json!({
                    "action": "diff",
                    "date1": format_date(left),
                    "date2": format_date(right),
                    "result": result,
                }),
                &result.to_string(),
            );
        }
        DateCommand::Compare { date1, date2 } => {
            let left = parse_date(date1)?;
            let right = parse_date(date2)?;
            let result = match left.cmp(&right) {
                std::cmp::Ordering::Less => "before",
                std::cmp::Ordering::Equal => "equal",
                std::cmp::Ordering::Greater => "after",
            };
            emit(
                &printer,
                json!({
                    "action": "compare",
                    "date1": format_date(left),
                    "date2": format_date(right),
                    "result": result,
                }),
                result,
            );
        }
    }

    Ok(())
}

fn emit(printer: &Printer, data: serde_json::Value, text: &str) {
    if printer.is_json() {
        printer.data(&data);
    } else {
        printer.line(text);
    }
}

fn parse_date(input: &str) -> Result<Date, FcmdError> {
    if !input.is_ascii() || input.len() != 10 {
        return Err(invalid_date(input));
    }
    let bytes = input.as_bytes();
    if bytes[4] != b'-' || bytes[7] != b'-' {
        return Err(invalid_date(input));
    }

    let year = parse_digits(&bytes[0..4]).ok_or_else(|| invalid_date(input))? as i32;
    let month = parse_digits(&bytes[5..7]).ok_or_else(|| invalid_date(input))?;
    let day = parse_digits(&bytes[8..10]).ok_or_else(|| invalid_date(input))?;

    if !(1..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || day == 0
        || day > days_in_month(year, month)
    {
        return Err(invalid_date(input));
    }

    Ok(Date { year, month, day })
}

fn parse_digits(bytes: &[u8]) -> Option<u32> {
    if bytes.is_empty() || !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some(
        bytes
            .iter()
            .fold(0_u32, |value, byte| value * 10 + u32::from(byte - b'0')),
    )
}

fn invalid_date(input: &str) -> FcmdError {
    FcmdError::data(format!(
        "无法解析日期 {input:?}：要求 YYYY-MM-DD，且必须是真实存在的日期"
    ))
}

fn is_leap_year(year: i32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

fn format_date(date: Date) -> String {
    format!("{:04}-{:02}-{:02}", date.year, date.month, date.day)
}

/// 前推格里历日期到「1970-01-01 起的天数」，Howard Hinnant 的 `days_from_civil`。
fn days_from_civil(date: Date) -> i64 {
    let year = i64::from(date.year) - i64::from(date.month <= 2);
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_prime = (i64::from(date.month) + 9) % 12;
    let day_of_year = (153 * month_prime + 2) / 5 + i64::from(date.day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> Date {
    let shifted = days + 719_468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    } / 146_097;
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    Date {
        year: (year + i64::from(month <= 2)) as i32,
        month: month as u32,
        day: day as u32,
    }
}

fn add_days(date: Date, days: i64) -> Result<Date, FcmdError> {
    let result = civil_from_days(days_from_civil(date) + days);
    if !(1..=9999).contains(&result.year) {
        return Err(FcmdError::data(format!(
            "日期加减结果超出支持范围 0001-01-01..=9999-12-31：{}",
            format_date(result)
        )));
    }
    Ok(result)
}

fn weekday_from_days(days: i64) -> i64 {
    // 1970-01-01 是周四；返回 0=周一 .. 6=周日。
    (days + 3).rem_euclid(7)
}

fn count_workdays(start: Date, end: Date) -> i64 {
    let (start, end) = if start <= end {
        (start, end)
    } else {
        (end, start)
    };
    let start_days = days_from_civil(start);
    let end_days = days_from_civil(end);
    let total = end_days - start_days + 1;
    let full_weeks = total / 7;
    let mut count = full_weeks * 5;
    for offset in 0..total % 7 {
        if weekday_from_days(start_days + offset) < 5 {
            count += 1;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_accepts_valid_iso_dates() {
        assert_eq!(
            parse_date("2026-01-15").unwrap(),
            Date {
                year: 2026,
                month: 1,
                day: 15
            }
        );
        assert!(parse_date("2000-02-29").is_ok());
        assert!(parse_date("2024-02-29").is_ok());
    }

    #[test]
    fn parse_rejects_bad_format_and_values() {
        for input in [
            "2026/01/15",
            "2026-1-5",
            "2026-02-30",
            "2026-13-01",
            "2023-02-29",
            "0000-01-01",
            "2026-00-10",
            "2026-01-00",
            "not-a-date",
        ] {
            assert!(parse_date(input).is_err(), "{input} 不该被接受");
        }
    }

    #[test]
    fn weekday_anchor_is_correct() {
        assert_eq!(
            weekday_from_days(days_from_civil(Date {
                year: 1970,
                month: 1,
                day: 1
            })),
            3
        );
    }

    #[test]
    fn add_days_handles_positive_negative_and_leap_years() {
        let add = |input: &str, days: i64| {
            format_date(add_days(parse_date(input).unwrap(), days).unwrap())
        };
        assert_eq!(add("2026-01-15", 30), "2026-02-14");
        assert_eq!(add("2026-12-31", 1), "2027-01-01");
        assert_eq!(add("2026-01-15", -7), "2026-01-08");
        assert_eq!(add("2026-01-01", -1), "2025-12-31");
        assert_eq!(add("2026-01-15", 0), "2026-01-15");
        assert_eq!(add("2024-02-28", 1), "2024-02-29");
        assert_eq!(add("2024-02-29", 1), "2024-03-01");
        assert_eq!(add("2026-02-28", 1), "2026-03-01");
    }

    #[test]
    fn add_days_rejects_out_of_range() {
        assert!(add_days(parse_date("0001-01-01").unwrap(), -1).is_err());
        assert!(add_days(parse_date("9999-12-31").unwrap(), 1).is_err());
    }

    #[test]
    fn count_workdays_matches_old_vectors() {
        let workdays = |start: &str, end: &str| {
            count_workdays(parse_date(start).unwrap(), parse_date(end).unwrap())
        };
        assert_eq!(workdays("2026-01-01", "2026-01-05"), 3);
        assert_eq!(workdays("2026-01-05", "2026-01-11"), 5);
        assert_eq!(workdays("2026-01-05", "2026-01-05"), 1);
        assert_eq!(workdays("2026-01-03", "2026-01-03"), 0);
        assert_eq!(workdays("2026-01-05", "2026-01-01"), 3);
        assert_eq!(workdays("2026-01-03", "2026-01-04"), 0);
    }

    #[test]
    fn date_diff_uses_second_minus_first() {
        let diff = |left: &str, right: &str| {
            days_from_civil(parse_date(right).unwrap()) - days_from_civil(parse_date(left).unwrap())
        };
        assert_eq!(diff("2026-01-01", "2026-02-01"), 31);
        assert_eq!(diff("2026-01-01", "2026-12-31"), 364);
        assert_eq!(diff("2026-02-01", "2026-01-01"), -31);
        assert_eq!(diff("2026-01-15", "2026-01-15"), 0);
    }

    #[test]
    fn civil_round_trip_covers_century_boundaries() {
        for input in [
            "0001-01-01",
            "1900-02-28",
            "2000-02-29",
            "1970-01-01",
            "2026-12-15",
            "9999-12-31",
        ] {
            let date = parse_date(input).unwrap();
            assert_eq!(format_date(civil_from_days(days_from_civil(date))), input);
        }
    }
}
