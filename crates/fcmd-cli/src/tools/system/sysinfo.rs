//! `fcmd sysinfo`：收集并打印当前环境的系统信息。
//!
//! 只读、不联网、零新增依赖：Windows 经 `powershell` / `pwsh` 查询只读 CIM 信息，
//! Linux 读 `/proc`、`/etc/os-release` 并调用 `df` / `date`；外部命令统一经
//! `fcmd_core::process`（ADR 0035、ADR 0036）。单项缺失不编造，直接省略。

#[cfg(target_os = "linux")]
use std::path::Path;

use clap::Args;
#[cfg(any(windows, target_os = "linux"))]
use fcmd_core::process::output_with_timeout;
#[cfg(any(windows, target_os = "linux"))]
use std::process::Command;
#[cfg(any(windows, target_os = "linux"))]
use std::time::Duration;
use fcmd_core::paths::machine_path;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
#[cfg(any(windows, test))]
use serde::Deserialize;
use serde::Serialize;

use crate::tools::common;

pub const NAME: &str = "sysinfo";

#[derive(Debug, Args)]
pub struct SysinfoArgs {}

#[derive(Debug, Clone, Serialize)]
struct Memory {
    total: u64,
    used: u64,
    available: u64,
    percent: f64,
}

#[derive(Debug, Clone, Serialize)]
struct Swap {
    total: u64,
    used: u64,
}

#[derive(Debug, Clone, Serialize)]
struct Disk {
    total: u64,
    used: u64,
    free: u64,
}

#[derive(Debug, Clone, Serialize)]
struct Report {
    os: String,
    platform: String,
    arch: String,
    cpu: String,
    cpu_cores: Option<u64>,
    cwd: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    memory: Option<Memory>,
    #[serde(skip_serializing_if = "Option::is_none")]
    swap: Option<Swap>,
    #[serde(skip_serializing_if = "Option::is_none")]
    disk: Option<Disk>,
    #[serde(skip_serializing_if = "Option::is_none")]
    boot_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    boot_time_unix: Option<i64>,
}

pub fn run(ctx: &Ctx, _args: &SysinfoArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let report = collect_report()?;
    printer.emit(&report, |printer| render(printer, &report));
    Ok(())
}

fn collect_report() -> Result<Report, FcmdError> {
    let cwd_path = std::env::current_dir().map_err(|err| {
        collect_failed(
            format!("无法读取当前工作目录：{err}"),
            "确认当前目录存在且可访问后重试",
        )
    })?;
    let cwd = machine_path(&cwd_path);
    let cpu_cores = std::thread::available_parallelism()
        .ok()
        .map(|count| count.get() as u64);
    let arch = std::env::consts::ARCH.to_string();

    #[cfg(windows)]
    {
        let _ = &cwd_path;
        collect_windows(cwd, arch, cpu_cores)
    }
    #[cfg(target_os = "linux")]
    {
        Ok(collect_linux(&cwd_path, cwd, arch, cpu_cores))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (cwd_path, cwd, arch, cpu_cores);
        Err(FcmdError::precondition(format!(
            "sysinfo 暂不支持当前平台（{}）",
            std::env::consts::OS
        ))
        .with_code("sysinfo.unsupported-platform")
        .with_hint("sysinfo 目前只支持 Windows 与 Linux；可在目标平台运行或查看 fcmd doctor 的平台信息"))
    }
}

fn new_report(
    os: String,
    platform: String,
    arch: String,
    cpu: String,
    cpu_cores: Option<u64>,
    cwd: String,
) -> Report {
    Report {
        os,
        platform,
        arch,
        cpu,
        cpu_cores,
        cwd,
        memory: None,
        swap: None,
        disk: None,
        boot_time: None,
        boot_time_unix: None,
    }
}

fn collect_failed(message: impl Into<String>, hint: &str) -> FcmdError {
    FcmdError::failure(message)
        .with_code("sysinfo.collect-failed")
        .with_hint(hint)
}

fn memory_from_bytes(total: u64, available: u64) -> Option<Memory> {
    if total == 0 {
        return None;
    }
    let available = available.min(total);
    let used = total - available;
    Some(Memory {
        total,
        used,
        available,
        percent: percent_used(used, total),
    })
}

fn swap_from_parts(total: u64, used: u64) -> Option<Swap> {
    if total == 0 {
        return None;
    }
    Some(Swap {
        total,
        used: used.min(total),
    })
}

#[cfg(any(windows, test))]
fn disk_from_total_free(total: u64, free: u64) -> Option<Disk> {
    if total == 0 {
        return None;
    }
    let free = free.min(total);
    Some(Disk {
        total,
        used: total - free,
        free,
    })
}

fn percent_used(used: u64, total: u64) -> f64 {
    if total == 0 {
        return 0.0;
    }
    ((used as f64 / total as f64) * 1000.0).round() / 10.0
}

fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn format_boot_time(unix: i64, offset_minutes: Option<i32>) -> String {
    let Some(offset_minutes) = offset_minutes else {
        return common::format_iso(unix);
    };
    let adjusted = unix + i64::from(offset_minutes) * 60;
    let days = adjusted.div_euclid(86_400);
    let seconds_of_day = adjusted.rem_euclid(86_400);
    let (year, month, day) = common::civil_from_days(days);
    let hour = seconds_of_day / 3_600;
    let minute = (seconds_of_day % 3_600) / 60;
    let second = seconds_of_day % 60;
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}")
}

fn pad_label(label: &str, width: usize) -> String {
    let used: usize = label
        .chars()
        .map(|ch| if ch.is_ascii() { 1 } else { 2 })
        .sum();
    format!("{label}{}", " ".repeat(width.saturating_sub(used)))
}

fn render(printer: &Printer, report: &Report) {
    printer.line("系统信息");
    row(printer, "操作系统", &report.os);
    row(printer, "平台", &report.platform);
    row(printer, "架构", &report.arch);
    row(printer, "处理器", &report.cpu);
    let cores = match report.cpu_cores {
        Some(count) => count.to_string(),
        None => "未知".to_string(),
    };
    row(printer, "CPU 核心数", &cores);
    if let Some(memory) = &report.memory {
        row(printer, "内存总量", &format_bytes(memory.total));
        row(
            printer,
            "内存已用",
            &format!(
                "{} ({:.1}%)",
                format_bytes(memory.used),
                memory.percent
            ),
        );
        row(printer, "内存可用", &format_bytes(memory.available));
    }
    if let Some(swap) = &report.swap {
        row(printer, "交换区总量", &format_bytes(swap.total));
        row(printer, "交换区已用", &format_bytes(swap.used));
    }
    if let Some(disk) = &report.disk {
        row(printer, "磁盘总量", &format_bytes(disk.total));
        row(printer, "磁盘已用", &format_bytes(disk.used));
        row(printer, "磁盘可用", &format_bytes(disk.free));
    }
    if let Some(boot_time) = &report.boot_time {
        row(printer, "开机时间", boot_time);
    }
    let native_cwd = std::env::current_dir()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|_| report.cwd.clone());
    row(printer, "工作目录", &native_cwd);
}

fn row(printer: &Printer, label: &str, value: &str) {
    printer.line(format!("  {} : {value}", pad_label(label, 10)));
}

#[cfg(any(windows, test))]
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct WindowsRaw {
    os_caption: Option<String>,
    os_version: Option<String>,
    cpu: Option<String>,
    memory_total_kb: Option<u64>,
    memory_free_kb: Option<u64>,
    swap_total_mb: Option<u64>,
    swap_used_mb: Option<u64>,
    disk_total: Option<u64>,
    disk_free: Option<u64>,
    boot_time_ms: Option<i64>,
    utc_offset_minutes: Option<i64>,
}

#[cfg(any(windows, test))]
fn parse_windows_report(
    text: &str,
    cwd: &str,
    arch: &str,
    cpu_cores: Option<u64>,
) -> Result<Report, FcmdError> {
    let raw: WindowsRaw = serde_json::from_str(text.trim()).map_err(|err| {
        collect_failed(
            format!("无法解析 PowerShell 系统信息输出：{err}"),
            "确认 PowerShell 输出未被启动脚本或配置污染后重试",
        )
    })?;
    let os_caption = raw
        .os_caption
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if os_caption.is_none() && raw.memory_total_kb.is_none() {
        return Err(collect_failed(
            "PowerShell 未返回系统信息",
            "确认 WMI / CIM 服务可用后重试",
        ));
    }
    let os = os_caption.unwrap_or("Windows").to_string();
    let platform = raw
        .os_version
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|version| format!("Windows {version}"))
        .unwrap_or_else(|| "Windows".to_string());
    let cpu = raw
        .cpu
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("未知")
        .to_string();

    let mut report = new_report(os, platform, arch.to_string(), cpu, cpu_cores, cwd.to_string());

    report.memory = raw.memory_total_kb.zip(raw.memory_free_kb).and_then(
        |(total_kb, free_kb)| {
            let total = total_kb.checked_mul(1024)?;
            let available = free_kb.checked_mul(1024)?;
            memory_from_bytes(total, available)
        },
    );
    report.swap = raw.swap_total_mb.zip(raw.swap_used_mb).and_then(
        |(total_mb, used_mb)| {
            let total = total_mb.checked_mul(1024 * 1024)?;
            let used = used_mb.checked_mul(1024 * 1024)?;
            swap_from_parts(total, used)
        },
    );
    report.disk = raw
        .disk_total
        .zip(raw.disk_free)
        .and_then(|(total, free)| disk_from_total_free(total, free));
    if let Some(ms) = raw.boot_time_ms.filter(|ms| *ms > 0) {
        let unix = ms.div_euclid(1000);
        let offset = raw
            .utc_offset_minutes
            .and_then(|minutes| i32::try_from(minutes).ok());
        report.boot_time_unix = Some(unix);
        report.boot_time = Some(format_boot_time(unix, offset));
    }

    Ok(report)
}

#[cfg(windows)]
const WINDOWS_SCRIPT: &str = r#"
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$ErrorActionPreference = 'SilentlyContinue'
$os = Get-CimInstance Win32_OperatingSystem
$cpu = (Get-CimInstance Win32_Processor | Select-Object -First 1 -ExpandProperty Name)
$pf = @(Get-CimInstance Win32_PageFileUsage)
$root = [System.IO.Path]::GetPathRoot((Get-Location).Path)
$disk = $null
if ($root -match '^[A-Za-z]:') {
  $id = $root.Substring(0, 2)
  $disk = Get-CimInstance Win32_LogicalDisk -Filter "DeviceID='$id'"
}
[pscustomobject]@{
  os_caption = $os.Caption
  os_version = $os.Version
  cpu = $cpu
  memory_total_kb = $os.TotalVisibleMemorySize
  memory_free_kb = $os.FreePhysicalMemory
  swap_total_mb = if ($pf) { [int64](($pf | Measure-Object -Property AllocatedBaseSize -Sum).Sum) } else { $null }
  swap_used_mb = if ($pf) { [int64](($pf | Measure-Object -Property CurrentUsage -Sum).Sum) } else { $null }
  disk_total = $disk.Size
  disk_free = $disk.FreeSpace
  boot_time_ms = ([DateTimeOffset]$os.LastBootUpTime).ToUnixTimeMilliseconds()
  utc_offset_minutes = [int][System.TimeZoneInfo]::Local.GetUtcOffset([DateTime]::Now).TotalMinutes
} | ConvertTo-Json -Compress
"#;

#[cfg(windows)]
fn collect_windows(cwd: String, arch: String, cpu_cores: Option<u64>) -> Result<Report, FcmdError> {
    let text = run_powershell(WINDOWS_SCRIPT)?;
    parse_windows_report(&text, &cwd, &arch, cpu_cores)
}

#[cfg(windows)]
fn run_powershell(script: &str) -> Result<String, FcmdError> {
    let mut missing = Vec::new();
    for program in ["powershell", "pwsh"] {
        let mut command = Command::new(program);
        command.args(["-NoProfile", "-NonInteractive", "-Command", script]);
        match output_with_timeout(&mut command, Duration::from_secs(20)) {
            Ok(output) if output.success() => return Ok(output.stdout_lossy()),
            Ok(output) => {
                let detail = if output.timed_out {
                    "执行超时（20 秒）".to_string()
                } else {
                    let stderr = output.stderr_lossy().trim().to_string();
                    if stderr.is_empty() {
                        format!("退出码 {:?}", output.code)
                    } else {
                        stderr
                    }
                };
                return Err(collect_failed(
                    format!("PowerShell 系统信息采集失败：{detail}"),
                    "确认 WMI / CIM 服务可用且 PowerShell 可正常执行后重试",
                ));
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => missing.push(program),
            Err(err) => {
                return Err(collect_failed(
                    format!("无法执行 PowerShell：{err}"),
                    "确认系统自带 PowerShell 可用后重试",
                ));
            }
        }
    }
    Err(FcmdError::precondition(format!(
        "找不到可用的 PowerShell（{}）",
        missing.join(" / ")
    ))
    .with_code("sysinfo.command-missing")
    .with_hint("确认系统已安装 Windows PowerShell 或 PowerShell 7 后重试"))
}

#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Default, PartialEq, Eq)]
struct Meminfo {
    total: Option<u64>,
    available: Option<u64>,
    free: Option<u64>,
    swap_total: Option<u64>,
    swap_free: Option<u64>,
}

#[cfg(any(target_os = "linux", test))]
fn parse_os_release(text: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("PRETTY_NAME=") else {
            continue;
        };
        let value = unquote_os_release(rest.trim());
        if !value.is_empty() {
            return Some(value);
        }
    }
    None
}

#[cfg(any(target_os = "linux", test))]
fn unquote_os_release(raw: &str) -> String {
    let raw = raw.trim();
    let inner = if raw.len() >= 2
        && ((raw.starts_with('"') && raw.ends_with('"'))
            || (raw.starts_with('\'') && raw.ends_with('\'')))
    {
        &raw[1..raw.len() - 1]
    } else {
        raw
    };
    let mut value = String::new();
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            if let Some(next) = chars.next() {
                value.push(next);
            }
        } else {
            value.push(ch);
        }
    }
    value
}

#[cfg(any(target_os = "linux", test))]
fn parse_meminfo(text: &str) -> Meminfo {
    let mut info = Meminfo::default();
    for line in text.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let Some(value_kb) = rest
            .split_whitespace()
            .next()
            .and_then(|value| value.parse::<u64>().ok())
        else {
            continue;
        };
        let bytes = value_kb.checked_mul(1024);
        match key.trim() {
            "MemTotal" => info.total = bytes,
            "MemAvailable" => info.available = bytes,
            "MemFree" => info.free = bytes,
            "SwapTotal" => info.swap_total = bytes,
            "SwapFree" => info.swap_free = bytes,
            _ => {}
        }
    }
    info
}

#[cfg(any(target_os = "linux", test))]
fn parse_cpuinfo_model(text: &str) -> Option<String> {
    let mut fallback = None;
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        if key.eq_ignore_ascii_case("model name") {
            return Some(value.to_string());
        }
        if fallback.is_none()
            && (key.eq_ignore_ascii_case("model") || key.eq_ignore_ascii_case("hardware"))
        {
            fallback = Some(value.to_string());
        }
    }
    fallback
}

#[cfg(any(target_os = "linux", test))]
fn parse_df_output(text: &str) -> Option<Disk> {
    for line in text.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 6 {
            continue;
        }
        let (Some(total_kb), Some(used_kb), Some(free_kb)) = (
            fields[1].parse::<u64>().ok(),
            fields[2].parse::<u64>().ok(),
            fields[3].parse::<u64>().ok(),
        ) else {
            continue;
        };
        let (Some(total), Some(used), Some(free)) = (
            total_kb.checked_mul(1024),
            used_kb.checked_mul(1024),
            free_kb.checked_mul(1024),
        ) else {
            continue;
        };
        if total == 0 {
            continue;
        }
        return Some(Disk {
            total,
            used: used.min(total),
            free: free.min(total),
        });
    }
    None
}

#[cfg(any(target_os = "linux", test))]
fn parse_proc_stat_btime(text: &str) -> Option<i64> {
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix("btime ") else {
            continue;
        };
        return rest
            .split_whitespace()
            .next()
            .and_then(|value| value.parse::<i64>().ok());
    }
    None
}

#[cfg(any(target_os = "linux", test))]
fn parse_utc_offset(raw: &str) -> Option<i32> {
    let raw = raw.trim();
    let sign = match raw.as_bytes().first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let rest = &raw[1..];
    let (hours_text, minutes_text) = if let Some((hours, minutes)) = rest.split_once(':') {
        (hours, minutes)
    } else if rest.len() == 4 {
        (&rest[..2], &rest[2..])
    } else {
        return None;
    };
    let hours: i32 = hours_text.parse().ok()?;
    let minutes: i32 = minutes_text.parse().ok()?;
    if hours > 23 || minutes > 59 {
        return None;
    }
    Some(sign * (hours * 60 + minutes))
}

#[cfg(target_os = "linux")]
fn collect_linux(
    cwd_path: &Path,
    cwd: String,
    arch: String,
    cpu_cores: Option<u64>,
) -> Report {
    let os = std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|text| parse_os_release(&text))
        .unwrap_or_else(|| "Linux".to_string());
    let kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .ok()
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty());
    let platform = kernel
        .map(|version| format!("Linux {version}"))
        .unwrap_or_else(|| "Linux".to_string());
    let cpu = std::fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|text| parse_cpuinfo_model(&text))
        .unwrap_or_else(|| "未知".to_string());

    let mut report = new_report(os, platform, arch, cpu, cpu_cores, cwd);
    if let Ok(text) = std::fs::read_to_string("/proc/meminfo") {
        let info = parse_meminfo(&text);
        report.memory = info
            .total
            .zip(info.available.or(info.free))
            .and_then(|(total, available)| memory_from_bytes(total, available));
        report.swap = info.swap_total.and_then(|total| {
            let free = info.swap_free.unwrap_or(0).min(total);
            swap_from_parts(total, total - free)
        });
    }
    report.disk = linux_disk(cwd_path);
    if let Some(boot_unix) = std::fs::read_to_string("/proc/stat")
        .ok()
        .and_then(|text| parse_proc_stat_btime(&text))
    {
        report.boot_time_unix = Some(boot_unix);
        report.boot_time = Some(format_boot_time(boot_unix, linux_utc_offset_minutes()));
    }
    report
}

#[cfg(target_os = "linux")]
fn linux_disk(cwd_path: &Path) -> Option<Disk> {
    let mut command = Command::new("df");
    command.arg("-k").arg("-P").arg(cwd_path);
    let output = output_with_timeout(&mut command, Duration::from_secs(5)).ok()?;
    if !output.success() {
        return None;
    }
    parse_df_output(&output.stdout_lossy())
}

#[cfg(target_os = "linux")]
fn linux_utc_offset_minutes() -> Option<i32> {
    let mut command = Command::new("date");
    command.arg("+%z");
    let output = output_with_timeout(&mut command, Duration::from_secs(2)).ok()?;
    if !output.success() {
        return None;
    }
    parse_utc_offset(&output.stdout_lossy())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_bytes_in_binary_units() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1024), "1.0 KB");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(1024 * 1024), "1.0 MB");
        assert_eq!(format_bytes(1024 * 1024 * 1024), "1.0 GB");
        assert_eq!(format_bytes(2 * 1024 * 1024 * 1024 * 1024), "2.0 TB");
    }

    #[test]
    fn formats_boot_time_with_offset_and_utc_fallback() {
        assert_eq!(
            format_boot_time(1_700_000_000, Some(480)),
            "2023-11-15 06:13:20"
        );
        assert_eq!(format_boot_time(0, Some(0)), "1970-01-01 00:00:00");
        assert_eq!(
            format_boot_time(0, Some(-300)),
            "1969-12-31 19:00:00"
        );
        assert_eq!(format_boot_time(0, None), "1970-01-01T00:00:00Z");
    }

    #[test]
    fn rounds_percent_to_one_decimal() {
        assert_eq!(percent_used(0, 100), 0.0);
        assert_eq!(percent_used(1, 3), 33.3);
        assert_eq!(percent_used(2, 3), 66.7);
        assert_eq!(percent_used(1, 0), 0.0);
    }

    #[test]
    fn pads_labels_by_display_width() {
        assert_eq!(pad_label("平台", 10), "平台      ");
        assert_eq!(pad_label("CPU 核心数", 10), "CPU 核心数");
        assert_eq!(pad_label("操作系统", 10), "操作系统  ");
    }

    #[cfg(any(windows, test))]
    #[test]
    fn parses_windows_report() {
        let text = r#"{
            "os_caption": "Microsoft Windows 11 Home China",
            "os_version": "10.0.26300",
            "cpu": "Intel(R) Core(TM) Ultra 9 285K",
            "memory_total_kb": 16777216,
            "memory_free_kb": 8388608,
            "swap_total_mb": 4096,
            "swap_used_mb": 1024,
            "disk_total": 549755813888,
            "disk_free": 137438953472,
            "boot_time_ms": 1700000000000,
            "utc_offset_minutes": 480
        }"#;
        let report = parse_windows_report(text, "F:/Dev/fcmd", "x86_64", Some(8)).unwrap();
        assert_eq!(report.os, "Microsoft Windows 11 Home China");
        assert_eq!(report.platform, "Windows 10.0.26300");
        assert_eq!(report.cpu, "Intel(R) Core(TM) Ultra 9 285K");
        assert_eq!(report.cpu_cores, Some(8));
        assert_eq!(report.cwd, "F:/Dev/fcmd");
        let memory = report.memory.expect("memory");
        assert_eq!(memory.total, 16 * 1024 * 1024 * 1024);
        assert_eq!(memory.used, 8 * 1024 * 1024 * 1024);
        assert_eq!(memory.available, 8 * 1024 * 1024 * 1024);
        assert_eq!(memory.percent, 50.0);
        let swap = report.swap.expect("swap");
        assert_eq!(swap.total, 4 * 1024 * 1024 * 1024);
        assert_eq!(swap.used, 1024 * 1024 * 1024);
        let disk = report.disk.expect("disk");
        assert_eq!(disk.total, 512 * 1024 * 1024 * 1024);
        assert_eq!(disk.used, 384 * 1024 * 1024 * 1024);
        assert_eq!(disk.free, 128 * 1024 * 1024 * 1024);
        assert_eq!(report.boot_time_unix, Some(1_700_000_000));
        assert_eq!(report.boot_time.as_deref(), Some("2023-11-15 06:13:20"));
    }

    #[cfg(any(windows, test))]
    #[test]
    fn windows_report_omits_missing_groups_and_rejects_empty_output() {
        let text = r#"{"os_caption":"Windows","memory_total_kb":1024,"memory_free_kb":512,"swap_total_mb":null,"swap_used_mb":null,"disk_total":null,"disk_free":null,"boot_time_ms":0,"utc_offset_minutes":0}"#;
        let report = parse_windows_report(text, "C:/work", "x86_64", None).unwrap();
        assert_eq!(report.platform, "Windows");
        assert_eq!(report.cpu, "未知");
        assert!(report.memory.is_some());
        assert!(report.swap.is_none());
        assert!(report.disk.is_none());
        assert!(report.boot_time.is_none());
        assert!(report.boot_time_unix.is_none());

        let err = parse_windows_report(r#"{"os_caption":null,"memory_total_kb":null}"#, "C:/", "x86_64", None)
            .unwrap_err();
        assert_eq!(err.code(), Some("sysinfo.collect-failed"));
        let err = parse_windows_report("not json", "C:/", "x86_64", None).unwrap_err();
        assert_eq!(err.code(), Some("sysinfo.collect-failed"));
    }

    #[cfg(any(target_os = "linux", test))]
    #[test]
    fn parses_os_release_pretty_name() {
        assert_eq!(
            parse_os_release("NAME=\"Ubuntu\"\nPRETTY_NAME=\"Ubuntu 24.04.1 LTS\"\nID=ubuntu\n"),
            Some("Ubuntu 24.04.1 LTS".to_string())
        );
        assert_eq!(
            parse_os_release("PRETTY_NAME='Alpine Linux 3.20'\n"),
            Some("Alpine Linux 3.20".to_string())
        );
        assert_eq!(parse_os_release("ID=linux\n"), None);
    }

    #[cfg(any(target_os = "linux", test))]
    #[test]
    fn parses_meminfo_and_falls_back_to_memfree() {
        let text = "\
MemTotal:       16384000 kB
MemFree:         2048000 kB
MemAvailable:    8192000 kB
SwapTotal:       4096000 kB
SwapFree:        3072000 kB
";
        let info = parse_meminfo(text);
        assert_eq!(info.total, Some(16384000 * 1024));
        assert_eq!(info.available, Some(8192000 * 1024));
        assert_eq!(info.swap_total, Some(4096000 * 1024));
        assert_eq!(info.swap_free, Some(3072000 * 1024));
        let memory = memory_from_bytes(info.total.unwrap(), info.available.unwrap()).unwrap();
        assert_eq!(memory.used + memory.available, memory.total);

        let no_available = parse_meminfo("MemTotal: 2048 kB\nMemFree: 1024 kB\n");
        assert_eq!(no_available.available, None);
        let memory = memory_from_bytes(
            no_available.total.unwrap(),
            no_available.available.or(no_available.free).unwrap(),
        )
        .unwrap();
        assert_eq!(memory.used, 1024 * 1024);
    }

    #[cfg(any(target_os = "linux", test))]
    #[test]
    fn omits_swap_when_total_is_zero() {
        assert!(swap_from_parts(0, 0).is_none());
        let swap = swap_from_parts(4096, 1024).expect("swap");
        assert_eq!(swap.total, 4096);
        assert_eq!(swap.used, 1024);

        let info = parse_meminfo("MemTotal: 2048 kB\nMemAvailable: 1024 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n");
        assert!(info.swap_total.and_then(|total| {
            let free = info.swap_free.unwrap_or(0).min(total);
            swap_from_parts(total, total - free)
        }).is_none());

        let text = "\
MemTotal:       2048 kB
MemAvailable:   1024 kB
SwapTotal:      4096 kB
SwapFree:       1024 kB
";
        let info = parse_meminfo(text);
        let swap = info.swap_total.and_then(|total| {
            let free = info.swap_free.unwrap_or(0).min(total);
            swap_from_parts(total, total - free)
        }).expect("swap");
        assert_eq!(swap.total, 4096 * 1024);
        assert_eq!(swap.used, 3072 * 1024);
    }

    #[cfg(any(target_os = "linux", test))]
    #[test]
    fn parses_cpuinfo_model_and_proc_stat_and_df() {
        let cpuinfo = "\
processor\t: 0
model\t\t: 123
model name\t: Example ARM CPU
";
        assert_eq!(parse_cpuinfo_model(cpuinfo).as_deref(), Some("Example ARM CPU"));
        assert_eq!(
            parse_cpuinfo_model("processor : 0\nHardware : Pineapple\n").as_deref(),
            Some("Pineapple")
        );

        let stat = "cpu  1 2 3 4\nbtime 1700000000\nprocesses 100\n";
        assert_eq!(parse_proc_stat_btime(stat), Some(1_700_000_000));

        let df = "\
Filesystem 1024-blocks Used Available Capacity Mounted on
/dev/sda1 1000000 400000 600000 40% /
";
        let disk = parse_df_output(df).expect("disk");
        assert_eq!(disk.total, 1_000_000 * 1024);
        assert_eq!(disk.used, 400_000 * 1024);
        assert_eq!(disk.free, 600_000 * 1024);
        assert!(parse_df_output("Filesystem\n").is_none());
    }

    #[cfg(any(target_os = "linux", test))]
    #[test]
    fn parses_utc_offset_text() {
        assert_eq!(parse_utc_offset("+0800"), Some(480));
        assert_eq!(parse_utc_offset("+08:00"), Some(480));
        assert_eq!(parse_utc_offset("-0530"), Some(-330));
        assert_eq!(parse_utc_offset("-05:30\n"), Some(-330));
        assert_eq!(parse_utc_offset("UTC"), None);
        assert_eq!(parse_utc_offset("+2500"), None);
    }
}