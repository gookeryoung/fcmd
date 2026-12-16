//! `fcmd taskk`：按命令名模式、监听端口或 PID 终止进程。
//!
//! 默认执行终止，`--dry-run` 只列出匹配结果（ADR 0019）。不引入第三方依赖：
//! Windows 走 `tasklist` / `netstat` / `taskkill`，Linux 读 `/proc` 并调用 `kill`；
//! 外部命令统一经 `fcmd_core::process`（ADR 0034）。

use std::collections::BTreeMap;
use std::process::Command;

use clap::{ArgGroup, Args};
use fcmd_core::process::{CommandOutputExt, ProcessOutput};
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::Serialize;

use crate::tools::fnmatch;

pub const NAME: &str = "taskk";

#[derive(Debug, Args)]
#[command(group(
    ArgGroup::new("selector")
        .required(true)
        .multiple(true)
        .args(["patterns", "port", "pid"])
))]
pub struct TaskkArgs {
    /// 命令名模式：不带通配符时按前缀匹配（如 py 匹配 py*）；可传多个
    #[arg(value_name = "PATTERN")]
    pub patterns: Vec<String>,

    /// 终止监听或绑定指定端口的进程，可重复
    #[arg(
        short = 'P',
        long = "port",
        value_name = "PORT",
        value_parser = clap::value_parser!(u16).range(1..)
    )]
    pub port: Vec<u16>,

    /// 终止指定 PID 的进程，可重复
    #[arg(
        short = 'I',
        long = "pid",
        value_name = "PID",
        value_parser = clap::value_parser!(u32).range(1..)
    )]
    pub pid: Vec<u32>,

    /// 只列出将终止的进程，不实际终止
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, Clone)]
struct Process {
    pid: u32,
    name: String,
}

#[derive(Debug, Clone, Serialize)]
struct Matched {
    pid: u32,
    name: String,
    /// 只有通过 `--port` 命中时才出现，列出命中的端口（升序去重）
    #[serde(skip_serializing_if = "Vec::is_empty")]
    ports: Vec<u16>,
}

#[derive(Debug, Clone, Serialize)]
struct Skipped {
    pid: u32,
    name: String,
    reason: &'static str,
}

#[derive(Debug, Clone, Serialize)]
struct Failed {
    pid: u32,
    name: String,
    message: String,
}

#[derive(Debug, Serialize)]
struct Report {
    dry_run: bool,
    matched: Vec<Matched>,
    killed: Vec<u32>,
    skipped: Vec<Skipped>,
    failed: Vec<Failed>,
}

pub fn run(ctx: &Ctx, args: &TaskkArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);

    if args.patterns.iter().any(|pattern| pattern.trim().is_empty()) {
        return Err(FcmdError::data("命令名模式不能为空")
            .with_code("taskk.invalid-pattern")
            .with_hint("传入非空的命令名前缀或通配模式，例如 fcmd taskk py --dry-run"));
    }

    let own_pid = std::process::id();
    if args.pid.contains(&own_pid) {
        return Err(FcmdError::data(format!(
            "不能终止当前进程自身（PID {own_pid}）"
        ))
        .with_code("taskk.self-kill")
        .with_hint("目标 PID 指向了正在运行的 fcmd；请换一个目标 PID"));
    }

    let processes = list_processes()?;
    let by_pid: BTreeMap<u32, &Process> = processes.iter().map(|item| (item.pid, item)).collect();
    let mut matched: BTreeMap<u32, Matched> = BTreeMap::new();
    let mut skipped: Vec<Skipped> = Vec::new();

    for pattern in &args.patterns {
        for process in &processes {
            if pattern_matches(pattern, &process.name) {
                record_target(&mut matched, &mut skipped, process, own_pid, None);
            }
        }
    }
    for pid in &args.pid {
        if let Some(process) = by_pid.get(pid) {
            record_target(&mut matched, &mut skipped, process, own_pid, None);
        }
    }
    if !args.port.is_empty() {
        for (pid, port) in listening_ports(&args.port)? {
            if let Some(process) = by_pid.get(&pid) {
                record_target(&mut matched, &mut skipped, process, own_pid, Some(port));
            }
        }
    }
    for target in matched.values_mut() {
        target.ports.sort_unstable();
    }
    let matched: Vec<Matched> = matched.into_values().collect();
    skipped.sort_by_key(|item| item.pid);

    if matched.is_empty() {
        let message = if skipped.is_empty() {
            format!("未找到匹配的进程（{}）", describe_selectors(args))
        } else {
            "只匹配到当前进程自身，没有可终止的目标".to_string()
        };
        return Err(FcmdError::data(message)
            .with_code("taskk.no-match")
            .with_hint("先用 --dry-run 确认匹配结果，再检查命令名、端口或 PID"));
    }

    let mut killed = Vec::new();
    let mut failed = Vec::new();
    if !args.dry_run {
        for target in &matched {
            match terminate(target.pid)? {
                Ok(()) => killed.push(target.pid),
                Err(message) => failed.push(Failed {
                    pid: target.pid,
                    name: target.name.clone(),
                    message,
                }),
            }
        }
    }

    if !failed.is_empty() {
        if !printer.is_json() {
            render(&printer, args.dry_run, &matched, &killed, &skipped);
        }
        return Err(kill_failed(&failed));
    }

    let report = Report {
        dry_run: args.dry_run,
        matched,
        killed,
        skipped,
        failed,
    };
    if printer.is_json() {
        printer.data(&report);
    } else {
        render(
            &printer,
            report.dry_run,
            &report.matched,
            &report.killed,
            &report.skipped,
        );
    }
    Ok(())
}

fn record_target(
    matched: &mut BTreeMap<u32, Matched>,
    skipped: &mut Vec<Skipped>,
    process: &Process,
    own_pid: u32,
    port: Option<u16>,
) {
    if process.pid == own_pid {
        if !skipped.iter().any(|item| item.pid == own_pid) {
            skipped.push(Skipped {
                pid: process.pid,
                name: process.name.clone(),
                reason: "self",
            });
        }
        return;
    }
    let entry = matched.entry(process.pid).or_insert_with(|| Matched {
        pid: process.pid,
        name: process.name.clone(),
        ports: Vec::new(),
    });
    if let Some(port) = port
        && !entry.ports.contains(&port)
    {
        entry.ports.push(port);
    }
}

/// 不带通配符的模式按前缀匹配（`py` 等价于 `py*`）；含 `*` / `?` / `[` 时按原样 glob。
fn pattern_matches(pattern: &str, name: &str) -> bool {
    let normalized = if pattern
        .chars()
        .any(|ch| matches!(ch, '*' | '?' | '['))
    {
        pattern.to_string()
    } else {
        format!("{pattern}*")
    };
    let case_sensitive = !cfg!(windows);
    if fnmatch::glob_match(&normalized, name, case_sensitive) {
        return true;
    }
    #[cfg(windows)]
    {
        // Windows 映像名带 .exe：通配模式同时匹配去掉扩展名的主干（如 pyth?n 匹配 python.exe）。
        let bytes = name.as_bytes();
        if bytes.len() > 4 && bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".exe") {
            let stem = &name[..name.len() - 4];
            return fnmatch::glob_match(&normalized, stem, case_sensitive);
        }
    }
    false
}

fn describe_selectors(args: &TaskkArgs) -> String {
    let mut parts = Vec::new();
    if !args.patterns.is_empty() {
        parts.push(format!("模式：{}", args.patterns.join("、")));
    }
    if !args.port.is_empty() {
        let ports: Vec<String> = args.port.iter().map(u16::to_string).collect();
        parts.push(format!("端口：{}", ports.join("、")));
    }
    if !args.pid.is_empty() {
        let pids: Vec<String> = args.pid.iter().map(u32::to_string).collect();
        parts.push(format!("PID：{}", pids.join("、")));
    }
    parts.join("；")
}

fn render(
    printer: &Printer,
    dry_run: bool,
    matched: &[Matched],
    killed: &[u32],
    skipped: &[Skipped],
) {
    for target in matched {
        let ports = if target.ports.is_empty() {
            String::new()
        } else {
            let ports: Vec<String> = target.ports.iter().map(u16::to_string).collect();
            format!("，端口 {}", ports.join("、"))
        };
        if dry_run {
            printer.line(format!(
                "将终止 PID {}（{}{ports}）",
                target.pid, target.name
            ));
        } else if killed.contains(&target.pid) {
            printer.ok(format!(
                "已终止 PID {}（{}{ports}）",
                target.pid, target.name
            ));
        }
    }
    for item in skipped {
        let label = match item.reason {
            "self" => "跳过当前进程",
            _ => "跳过",
        };
        printer.line(format!("{label} PID {}（{}）", item.pid, item.name));
    }
}

fn kill_failed(failed: &[Failed]) -> FcmdError {
    let shown: Vec<String> = failed
        .iter()
        .take(3)
        .map(|item| format!("PID {}（{}）：{}", item.pid, item.name, item.message))
        .collect();
    let mut message = format!("进程终止失败：{}", shown.join("；"));
    if failed.len() > 3 {
        message.push_str(&format!("；等共 {} 个", failed.len()));
    }
    let details = serde_json::to_value(failed).unwrap_or(serde_json::Value::Null);
    FcmdError::failure_with_details(message, details)
        .with_code("taskk.kill-failed")
        .with_hint("确认当前用户有权限终止目标进程（必要时用管理员 / root 终端重试）")
}

fn command_failure_detail(output: &ProcessOutput) -> String {
    let stderr = output.stderr_lossy();
    let stdout = output.stdout_lossy();
    let line = stderr
        .lines()
        .rev()
        .chain(stdout.lines().rev())
        .map(str::trim)
        .find(|line| !line.is_empty());
    match line {
        Some(line) => line.to_string(),
        None => match output.code {
            Some(code) => format!("退出码 {code}"),
            None => "进程被信号终止".to_string(),
        },
    }
}

fn spawn_error(program: &str, err: std::io::Error, fallback_code: &str) -> FcmdError {
    if err.kind() == std::io::ErrorKind::NotFound {
        FcmdError::precondition(format!("找不到系统命令 {program}"))
            .with_code("taskk.command-missing")
            .with_hint(format!("确认 PATH 包含 {program} 后重试"))
    } else {
        FcmdError::failure(format!("无法执行 {program}：{err}"))
            .with_code(fallback_code)
            .with_hint(format!("确认系统命令 {program} 可用后重试"))
    }
}

#[cfg(windows)]
fn list_processes() -> Result<Vec<Process>, FcmdError> {
    let mut command = Command::new("tasklist");
    command.args(["/FO", "CSV", "/NH"]);
    let output = command
        .fcmd_output()
        .map_err(|err| spawn_error("tasklist", err, "taskk.enumerate-failed"))?;
    if !output.success() {
        return Err(FcmdError::failure(format!(
            "tasklist 执行失败：{}",
            command_failure_detail(&output)
        ))
        .with_code("taskk.enumerate-failed")
        .with_hint("确认系统命令 tasklist 可用后重试"));
    }
    Ok(parse_tasklist(&output.stdout_lossy()))
}

#[cfg(windows)]
fn parse_tasklist(text: &str) -> Vec<Process> {
    let mut processes = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if !line.starts_with('"') {
            continue;
        }
        let fields = parse_csv_line(line);
        if fields.len() < 2 {
            continue;
        }
        let Ok(pid) = fields[1].trim().parse::<u32>() else {
            continue;
        };
        // 0 = System Idle Process、4 = System：系统保护进程不参与匹配。
        if pid == 0 || pid == 4 {
            continue;
        }
        let name = fields[0].trim();
        if name.is_empty() {
            continue;
        }
        processes.push(Process {
            pid,
            name: name.to_string(),
        });
    }
    processes
}

#[cfg(windows)]
fn parse_csv_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    current.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                current.push(ch);
            }
        } else if ch == '"' {
            in_quotes = true;
        } else if ch == ',' {
            fields.push(std::mem::take(&mut current));
        } else {
            current.push(ch);
        }
    }
    fields.push(current);
    fields
}

#[cfg(windows)]
fn listening_ports(ports: &[u16]) -> Result<Vec<(u32, u16)>, FcmdError> {
    if ports.is_empty() {
        return Ok(Vec::new());
    }
    let mut command = Command::new("netstat");
    command.args(["-ano"]);
    let output = command
        .fcmd_output()
        .map_err(|err| spawn_error("netstat", err, "taskk.enumerate-failed"))?;
    if !output.success() {
        return Err(FcmdError::failure(format!(
            "netstat 执行失败：{}",
            command_failure_detail(&output)
        ))
        .with_code("taskk.enumerate-failed")
        .with_hint("确认系统命令 netstat 可用后重试"));
    }
    Ok(parse_netstat(&output.stdout_lossy(), ports))
}

#[cfg(windows)]
fn parse_netstat(text: &str, ports: &[u16]) -> Vec<(u32, u16)> {
    let mut found = Vec::new();
    for line in text.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() < 4 {
            continue;
        }
        let proto = tokens[0];
        let (pid_text, local) = if proto.eq_ignore_ascii_case("TCP") {
            if tokens.len() < 5 || !tokens[3].eq_ignore_ascii_case("LISTENING") {
                continue;
            }
            (tokens[4], tokens[1])
        } else if proto.eq_ignore_ascii_case("UDP") {
            (tokens[3], tokens[1])
        } else {
            continue;
        };
        let Ok(pid) = pid_text.parse::<u32>() else {
            continue;
        };
        let Some(port) = netstat_local_port(local) else {
            continue;
        };
        if ports.contains(&port) {
            found.push((pid, port));
        }
    }
    found
}

#[cfg(windows)]
fn netstat_local_port(address: &str) -> Option<u16> {
    let (_, port) = address.rsplit_once(':')?;
    port.parse::<u16>().ok()
}

#[cfg(target_os = "linux")]
fn list_processes() -> Result<Vec<Process>, FcmdError> {
    let entries = std::fs::read_dir("/proc").map_err(|err| {
        FcmdError::failure(format!("无法读取 /proc：{err}"))
            .with_code("taskk.enumerate-failed")
            .with_hint("确认当前系统提供 /proc 文件系统后重试")
    })?;
    let mut processes = Vec::new();
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(text) = file_name.to_str() else {
            continue;
        };
        let Ok(pid) = text.parse::<u32>() else {
            continue;
        };
        // 0 与 1（init / systemd）属系统保护进程，不参与匹配。
        if pid == 0 || pid == 1 {
            continue;
        }
        let Some(name) = process_name(pid) else {
            continue;
        };
        processes.push(Process { pid, name });
    }
    processes.sort_by_key(|item| item.pid);
    Ok(processes)
}

#[cfg(target_os = "linux")]
fn process_name(pid: u32) -> Option<String> {
    if let Ok(target) = std::fs::read_link(format!("/proc/{pid}/exe")) {
        if let Some(name) = target.file_name() {
            let name = name.to_string_lossy();
            if !name.is_empty() {
                return Some(name.into_owned());
            }
        }
    }
    if let Ok(bytes) = std::fs::read(format!("/proc/{pid}/cmdline")) {
        if let Some(first) = bytes.split(|byte| *byte == 0).next() {
            if !first.is_empty() {
                let text = String::from_utf8_lossy(first);
                if let Some(name) = std::path::Path::new(text.as_ref()).file_name() {
                    let name = name.to_string_lossy();
                    if !name.is_empty() {
                        return Some(name.into_owned());
                    }
                }
            }
        }
    }
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    let trimmed = comm.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

#[cfg(target_os = "linux")]
fn listening_ports(ports: &[u16]) -> Result<Vec<(u32, u16)>, FcmdError> {
    if ports.is_empty() {
        return Ok(Vec::new());
    }
    let mut sockets: BTreeMap<u64, Vec<u16>> = BTreeMap::new();
    for path in [
        "/proc/net/tcp",
        "/proc/net/tcp6",
        "/proc/net/udp",
        "/proc/net/udp6",
    ] {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        parse_proc_net(&text, ports, &mut sockets);
    }
    if sockets.is_empty() {
        return Ok(Vec::new());
    }

    let mut found = Vec::new();
    let entries = std::fs::read_dir("/proc").map_err(|err| {
        FcmdError::failure(format!("无法读取 /proc：{err}"))
            .with_code("taskk.enumerate-failed")
            .with_hint("确认当前系统提供 /proc 文件系统后重试")
    })?;
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(text) = file_name.to_str() else {
            continue;
        };
        let Ok(pid) = text.parse::<u32>() else {
            continue;
        };
        let Ok(fds) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
            continue;
        };
        let mut seen_ports: Vec<u16> = Vec::new();
        for fd in fds.flatten() {
            let Ok(target) = std::fs::read_link(fd.path()) else {
                continue;
            };
            let target = target.to_string_lossy();
            let Some(inode_text) = target
                .strip_prefix("socket:[")
                .and_then(|rest| rest.strip_suffix(']'))
            else {
                continue;
            };
            let Ok(inode) = inode_text.parse::<u64>() else {
                continue;
            };
            if let Some(list) = sockets.get(&inode) {
                for port in list {
                    if !seen_ports.contains(port) {
                        seen_ports.push(*port);
                    }
                }
            }
        }
        for port in seen_ports {
            found.push((pid, port));
        }
    }
    Ok(found)
}

#[cfg(target_os = "linux")]
fn parse_proc_net(text: &str, ports: &[u16], sockets: &mut BTreeMap<u64, Vec<u16>>) {
    for line in text.lines().skip(1) {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() < 10 {
            continue;
        }
        // TCP LISTEN 为 0A；UDP 已绑定未连接为 07。
        let state = tokens[3];
        if state != "0A" && state != "07" {
            continue;
        }
        let Some(port) = proc_net_local_port(tokens[1]) else {
            continue;
        };
        if !ports.contains(&port) {
            continue;
        }
        let Ok(inode) = tokens[9].parse::<u64>() else {
            continue;
        };
        if inode == 0 {
            continue;
        }
        let entry = sockets.entry(inode).or_default();
        if !entry.contains(&port) {
            entry.push(port);
        }
    }
}

#[cfg(target_os = "linux")]
fn proc_net_local_port(address: &str) -> Option<u16> {
    let (_, port) = address.rsplit_once(':')?;
    u16::from_str_radix(port, 16).ok()
}

#[cfg(not(any(windows, target_os = "linux")))]
fn list_processes() -> Result<Vec<Process>, FcmdError> {
    Err(unsupported_platform())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn listening_ports(_ports: &[u16]) -> Result<Vec<(u32, u16)>, FcmdError> {
    Err(unsupported_platform())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn unsupported_platform() -> FcmdError {
    FcmdError::precondition("taskk 仅支持 Windows 与 Linux")
        .with_code("taskk.unsupported-platform")
        .with_hint("在 Windows 或 Linux 上运行 fcmd taskk")
}

/// 返回 `Ok(Ok(()))` 表示终止成功；`Ok(Err(message))` 表示目标拒绝 / 终止命令失败。
fn terminate(pid: u32) -> Result<Result<(), String>, FcmdError> {
    #[cfg(windows)]
    let (program, args) = (
        "taskkill",
        vec!["/PID".to_string(), pid.to_string(), "/F".to_string()],
    );
    #[cfg(target_os = "linux")]
    let (program, args) = ("kill", vec!["-9".to_string(), pid.to_string()]);
    #[cfg(not(any(windows, target_os = "linux")))]
    let (program, args) = ("", Vec::<String>::new());

    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (pid, args);
        return Err(unsupported_platform());
    }

    #[cfg(any(windows, target_os = "linux"))]
    {
        let mut command = Command::new(program);
        command.args(&args);
        let output = command
            .fcmd_output()
            .map_err(|err| spawn_error(program, err, "taskk.kill-failed"))?;
        if output.success() {
            Ok(Ok(()))
        } else {
            Ok(Err(command_failure_detail(&output)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_pattern_matches_prefix() {
        let python = if cfg!(windows) { "python.exe" } else { "python" };
        assert!(pattern_matches("py", python));
        assert!(pattern_matches("py", "py"));
        assert!(pattern_matches("py", "pypy3"));
        assert!(!pattern_matches("py", "node"));
    }

    #[test]
    fn wildcard_pattern_is_used_as_is() {
        let python = if cfg!(windows) { "python.exe" } else { "python3" };
        assert!(pattern_matches("py*", python));
        assert!(pattern_matches("*thon*", python));
        assert!(!pattern_matches("p?y", python));
        assert!(pattern_matches("p?thon*", python));
    }

    #[test]
    fn empty_pattern_is_rejected_by_run() {
        let ctx = fcmd_core::Ctx::without_config(
            true,
            false,
            0,
            Some(fcmd_core::ColorMode::Never),
        );
        let args = TaskkArgs {
            patterns: vec![String::new()],
            port: Vec::new(),
            pid: Vec::new(),
            dry_run: true,
        };
        let err = run(&ctx, &args).expect_err("空模式应失败");
        assert_eq!(err.kind(), "data");
        assert_eq!(err.code(), Some("taskk.invalid-pattern"));
    }

    #[test]
    fn self_pid_is_rejected() {
        let ctx = fcmd_core::Ctx::without_config(
            true,
            false,
            0,
            Some(fcmd_core::ColorMode::Never),
        );
        let args = TaskkArgs {
            patterns: Vec::new(),
            port: Vec::new(),
            pid: vec![std::process::id()],
            dry_run: true,
        };
        let err = run(&ctx, &args).expect_err("终止自身应失败");
        assert_eq!(err.kind(), "data");
        assert_eq!(err.code(), Some("taskk.self-kill"));
    }

    #[test]
    fn record_target_skips_own_process() {
        let mut matched = BTreeMap::new();
        let mut skipped = Vec::new();
        let own = Process {
            pid: 42,
            name: "fcmd".to_string(),
        };
        let other = Process {
            pid: 43,
            name: "python".to_string(),
        };
        record_target(&mut matched, &mut skipped, &own, 42, None);
        record_target(&mut matched, &mut skipped, &other, 42, Some(8080));
        record_target(&mut matched, &mut skipped, &other, 42, Some(8080));
        assert!(!matched.contains_key(&42));
        assert_eq!(skipped.len(), 1);
        assert_eq!(skipped[0].reason, "self");
        let entry = matched.get(&43).expect("43 应命中");
        assert_eq!(entry.ports, vec![8080]);
    }

    #[cfg(windows)]
    #[test]
    fn parses_tasklist_csv() {
        let text = "\"python.exe\",\"1234\",\"Console\",\"1\",\"45,678 K\"\r\n\
                    \"System\",\"4\",\"Services\",\"0\",\"12 K\"\r\n\
                    \"System Idle Process\",\"0\",\"Services\",\"0\",\"8 K\"\r\n";
        let parsed = parse_tasklist(text);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].pid, 1234);
        assert_eq!(parsed[0].name, "python.exe");
        let fields = parse_csv_line("\"a \"\"quoted\"\" name\",\"7\",\"x,y\"");
        assert_eq!(fields, vec!["a \"quoted\" name", "7", "x,y"]);
    }

    #[cfg(windows)]
    #[test]
    fn parses_netstat_listening_and_udp() {
        let text = "\
  TCP    0.0.0.0:135            0.0.0.0:0              LISTENING       2344
  TCP    127.0.0.1:8080         0.0.0.0:0              ESTABLISHED     9999
  TCP    [::]:8080              [::]:0                 LISTENING       1234
  UDP    0.0.0.0:5353           *:*                                    3456
";
        let found = parse_netstat(text, &[8080, 5353, 9999]);
        assert_eq!(found, vec![(1234, 8080), (3456, 5353)]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn parses_proc_net_entries() {
        let text = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 12345 1 0000000000000000 100 0 0 10 0
   1: 0100007F:1F91 00000000:0000 01 00000000:00000000 00:00000000 00000000  1000        0 12346 1 0000000000000000 100 0 0 10 0
   2: 00000000:14E9 00000000:0000 07 00000000:00000000 00:00000000 00000000  1000        0 12347 2 0000000000000000 0
";
        let mut sockets = BTreeMap::new();
        parse_proc_net(text, &[8080, 5353], &mut sockets);
        assert_eq!(sockets.get(&12345), Some(&vec![8080]));
        assert_eq!(sockets.get(&12347), Some(&vec![5353]));
        assert!(sockets.get(&12346).is_none());
        assert_eq!(proc_net_local_port("0100007F:1F90"), Some(8080));
    }
}