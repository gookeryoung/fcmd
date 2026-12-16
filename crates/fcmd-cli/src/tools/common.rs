//! 工具之间共用的小型纯函数：数值格式化与有限性检查、十六进制、BOM、日期换算、标准输入与可执行查找。
//!
//! 只在多个工具确实用同一份实现时才放这里；工具自己的解析与错误码仍留在各自模块。
//! 模块本身始终编译（`adr` / `release` 等常驻工具也要用）；裁剪构建里暂时用不到的
//! 小助手由模块级 `allow(dead_code)` 放行，避免每加一个消费者就同步改一串 feature 清单。

#![allow(dead_code)]

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

/// UTF-8 BOM 会让 JSON / ADR 解析在第一个字符就失败，先剥掉；这是编辑器常见残留。
pub(crate) fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// 浮点结果的文本形态：整数值保留一位小数（`4.0`），其余用最短表示。
pub(crate) fn format_float(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{value:.1}")
    } else {
        format!("{value}")
    }
}

/// 缩进输出 JSON；序列化失败按内部错误处理。
pub(crate) fn pretty_json(value: &serde_json::Value) -> Result<String, fcmd_core::FcmdError> {
    serde_json::to_string_pretty(value)
        .map_err(|err| fcmd_core::FcmdError::internal(format!("序列化 JSON 失败：{err}")))
}

/// 从系统熵源填充随机字节；错误码由调用方决定是否补充。
#[cfg(any(feature = "tool-id", feature = "tool-rand"))]
pub(crate) fn fill_random(bytes: &mut [u8]) -> Result<(), fcmd_core::FcmdError> {
    getrandom::fill(bytes)
        .map_err(|err| fcmd_core::FcmdError::failure(format!("读取系统熵源失败：{err}")))
}

/// 浮点结果必须有限；NaN / 无穷按数据错误拒绝。
pub(crate) fn ensure_finite(value: f64, label: &str) -> Result<f64, fcmd_core::FcmdError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(fcmd_core::FcmdError::data(format!("{label}不是有限数值")))
    }
}

/// 单个十六进制字符（ASCII 字节）转数值 0..=15。
pub(crate) fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// 读完整个标准输入；失败统一归为运行失败。
pub(crate) fn read_stdin() -> Result<String, fcmd_core::FcmdError> {
    use std::io::Read;
    let mut text = String::new();
    std::io::stdin()
        .lock()
        .read_to_string(&mut text)
        .map_err(|err| fcmd_core::FcmdError::failure(format!("读取标准输入失败：{err}")))?;
    Ok(text)
}

/// 读取工具的可选文本参数：`Some("-")` 或管道输入读标准输入；
/// 终端下什么都没给时按数据错误拒绝。
pub(crate) fn read_text_arg(text: Option<&str>) -> Result<String, fcmd_core::FcmdError> {
    match text {
        Some("-") => read_stdin(),
        Some(value) => Ok(value.to_string()),
        None => {
            use std::io::IsTerminal;
            if std::io::stdin().is_terminal() {
                return Err(fcmd_core::FcmdError::data(
                    "没有输入：传入 TEXT，或用 `-` / 管道喂数据",
                ));
            }
            read_stdin()
        }
    }
}

/// 读取文件或标准输入（`-`），返回（来源, 已剥 BOM 的文本）。
pub(crate) fn read_source(path: &Path) -> Result<(String, String), fcmd_core::FcmdError> {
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

fn is_leap_year(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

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
pub(crate) fn format_iso(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let seconds_of_day = seconds.rem_euclid(86_400) as u64;
    let (year, month, day) = civil_from_days(days);
    let hour = seconds_of_day / 3_600;
    let minute = (seconds_of_day % 3_600) / 60;
    let second = seconds_of_day % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// 跨平台查找可执行命令路径：带路径分隔符时直接检查该路径，否则按 `PATH` 顺序查找；
/// Windows 还会按 `PATHEXT` 尝试常见扩展名。
pub(crate) fn find_command(name: &str) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }

    let names = candidate_names(name);
    let has_separator = name.chars().any(std::path::is_separator);

    if has_separator {
        for candidate in names {
            let path = PathBuf::from(candidate);
            if is_executable(&path) {
                return Some(path);
            }
        }
        return None;
    }

    let path = env::var_os("PATH")?;
    for dir in env::split_paths(&path) {
        for candidate in &names {
            let path = dir.join(candidate);
            if is_executable(&path) {
                return Some(path);
            }
        }
    }
    None
}

/// Windows 无扩展名时按 `PATHEXT` 依次尝试；其他平台只看原名。
pub(crate) fn candidate_names(name: &str) -> Vec<String> {
    // 只有 Windows 分支会追加候选名；非 Windows 下不持有可变的 `names`，
    // 否则 `-D unused-mut`（Linux CI）会报错。
    #[cfg(windows)]
    {
        if Path::new(name).extension().is_none() {
            let pathext = env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string());
            let mut names = vec![name.to_string()];
            for ext in pathext.split(';') {
                let ext = ext.trim();
                if !ext.is_empty() {
                    names.push(format!("{name}{ext}"));
                }
            }
            return names;
        }
    }

    vec![name.to_string()]
}

fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }

    #[cfg(not(unix))]
    {
        metadata.is_file()
    }
}
