//! 工具之间共用的小型纯函数：数值格式化、十六进制、BOM、日期换算与标准输入。
//!
//! 只在多个工具确实用同一份实现时才放这里；工具自己的解析与错误码仍留在各自模块。
//! 每项按使用它的 `tool-*` feature 门控，裁剪构建不产生未使用代码。

/// UTF-8 BOM 会让 JSON / ADR 解析在第一个字符就失败，先剥掉；这是编辑器常见残留。
pub(crate) fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// 浮点结果的文本形态：整数值保留一位小数（`4.0`），其余用最短表示。
#[cfg(any(feature = "tool-conv", feature = "tool-math", feature = "tool-stat"))]
pub(crate) fn format_float(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{value:.1}")
    } else {
        format!("{value}")
    }
}

/// 单个十六进制字符（ASCII 字节）转数值 0..=15。
#[cfg(any(feature = "tool-code", feature = "tool-url"))]
pub(crate) fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// 读完整个标准输入；失败统一归为运行失败。
#[cfg(any(
    feature = "tool-code",
    feature = "tool-regex",
    feature = "tool-toml",
    feature = "tool-yaml",
    feature = "tool-xml",
    feature = "tool-stat",
    feature = "tool-text"
))]
pub(crate) fn read_stdin() -> Result<String, fcmd_core::FcmdError> {
    use std::io::Read;
    let mut text = String::new();
    std::io::stdin()
        .lock()
        .read_to_string(&mut text)
        .map_err(|err| fcmd_core::FcmdError::failure(format!("读取标准输入失败：{err}")))?;
    Ok(text)
}

/// 读取文件或标准输入（`-`），返回（来源, 已剥 BOM 的文本）。
#[cfg(any(feature = "tool-toml", feature = "tool-yaml", feature = "tool-xml"))]
pub(crate) fn read_source(
    path: &std::path::Path,
) -> Result<(String, String), fcmd_core::FcmdError> {
    let (source, text) = if path == std::path::Path::new("-") {
        ("-".to_string(), read_stdin()?)
    } else {
        let text = std::fs::read_to_string(path).map_err(|err| {
            fcmd_core::FcmdError::failure(format!("无法读取 {}：{err}", path.display()))
        })?;
        (path.display().to_string(), text)
    };
    Ok((source, strip_bom(&text).to_string()))
}

/// 前推格里历日期 → 1970-01-01 起的天数（Howard Hinnant `days_from_civil`）。
#[cfg(any(feature = "tool-date", feature = "tool-filetime"))]
pub(crate) fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_prime = (i64::from(month) + 9) % 12;
    let day_of_year = (153 * month_prime + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// 1970-01-01 起的天数 → 公历日期（Howard Hinnant `civil_from_days`）。
#[cfg(any(feature = "tool-date", feature = "tool-filetime", feature = "tool-id"))]
pub(crate) fn civil_from_days(days: i64) -> (i64, u32, u32) {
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

#[cfg(any(feature = "tool-date", feature = "tool-filetime"))]
fn is_leap_year(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

#[cfg(any(feature = "tool-date", feature = "tool-filetime"))]
pub(crate) fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Unix 秒 → UTC ISO 8601（秒级）。
#[cfg(any(feature = "tool-filetime", feature = "tool-id"))]
pub(crate) fn format_iso(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let seconds_of_day = seconds.rem_euclid(86_400) as u64;
    let (year, month, day) = civil_from_days(days);
    let hour = seconds_of_day / 3_600;
    let minute = (seconds_of_day % 3_600) / 60;
    let second = seconds_of_day % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}
