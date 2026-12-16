//! 系统工具：taskk 的名称 / 端口 / PID 匹配与终止契约。

use crate::common::*;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

struct Sleeper {
    child: Child,
    name: String,
    dir: PathBuf,
}

impl Drop for Sleeper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[cfg(windows)]
fn spawn_sleeper(prefix: &str) -> Sleeper {
    let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
    let source = Path::new(&system_root).join("System32").join("ping.exe");
    spawn_copied(&source, prefix, &["-n", "30", "127.0.0.1"])
}

#[cfg(not(windows))]
fn spawn_sleeper(prefix: &str) -> Sleeper {
    let source = ["/bin/sleep", "/usr/bin/sleep"]
        .iter()
        .map(Path::new)
        .find(|path| path.exists())
        .expect("找不到 sleep 可执行文件");
    spawn_copied(source, prefix, &["30"])
}

#[cfg(windows)]
fn copied_name(prefix: &str) -> String {
    format!("{prefix}.exe")
}

#[cfg(not(windows))]
fn copied_name(prefix: &str) -> String {
    prefix.to_string()
}

fn spawn_copied(source: &Path, prefix: &str, args: &[&str]) -> Sleeper {
    let dir = temp_work(&format!("{prefix}-{}", fixture_suffix()));
    let name = copied_name(prefix);
    let target = dir.join(&name);
    std::fs::copy(source, &target).expect("复制测试用可执行文件");
    let child = Command::new(&target)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("启动测试用休眠进程");
    Sleeper { child, name, dir }
}

#[test]
fn taskk_requires_at_least_one_selector() {
    let (code, _, stderr) = run(&["taskk"]);
    assert_eq!(code, 2, "缺选择器应是 clap 用法错误：{stderr}");
    assert!(!stderr.is_empty());
}

#[test]
fn taskk_rejects_invalid_port_and_pid() {
    let (code, _, _) = run(&["taskk", "--port", "0"]);
    assert_eq!(code, 2, "端口 0 应由 clap 拒绝");
    let (code, _, _) = run(&["taskk", "--pid", "0"]);
    assert_eq!(code, 2, "PID 0 应由 clap 拒绝");
}

#[test]
fn taskk_dry_run_matches_prefix_without_killing() {
    let prefix = format!("fcmd-taskk-{}", fixture_suffix());
    let mut sleeper = spawn_sleeper(&prefix);

    let (code, stdout, stderr) = run(&["taskk", &prefix, "--dry-run", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["ok"], true);
    assert_eq!(value["tool"], "taskk");
    assert_eq!(value["data"]["dry_run"], true);
    let matched = value["data"]["matched"]
        .as_array()
        .expect("matched 不是数组");
    let pid = u64::from(sleeper.child.id());
    let entry = matched
        .iter()
        .find(|item| item["pid"].as_u64() == Some(pid))
        .unwrap_or_else(|| panic!("dry-run 未匹配到 PID {pid}：{stdout}"));
    assert_eq!(entry["name"], sleeper.name.as_str());
    assert_eq!(value["data"]["killed"], serde_json::json!([]));
    assert!(
        sleeper.child.try_wait().expect("try_wait").is_none(),
        "--dry-run 不得终止进程"
    );

    let (code, text, stderr) = run(&["taskk", &prefix, "--dry-run", "--color", "never"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert!(
        text.contains(&format!("将终止 PID {pid}")),
        "实际输出：{text}"
    );
    assert!(text.contains(&prefix), "实际输出：{text}");
    assert!(
        sleeper.child.try_wait().expect("try_wait").is_none(),
        "--dry-run 文本模式也不得终止进程"
    );
}

#[test]
fn taskk_kills_process_by_name_pattern() {
    let prefix = format!("fcmd-taskk-{}", fixture_suffix());
    let mut sleeper = spawn_sleeper(&prefix);

    let (code, stdout, stderr) = run(&["taskk", &prefix, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}；stdout：{stdout}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    let pid = u64::from(sleeper.child.id());
    assert_eq!(value["data"]["killed"], serde_json::json!([pid]));
    assert_eq!(value["data"]["failed"], serde_json::json!([]));

    let status = sleeper.child.wait().expect("等待被终止的子进程");
    assert!(!status.success(), "子进程应被强制终止");
}

#[test]
fn taskk_kills_process_by_pid() {
    let prefix = format!("fcmd-taskk-{}", fixture_suffix());
    let mut sleeper = spawn_sleeper(&prefix);
    let pid = sleeper.child.id();

    let (code, stdout, stderr) = run(&["taskk", "-I", &pid.to_string(), "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}；stdout：{stdout}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["killed"], serde_json::json!([pid]));
    let status = sleeper.child.wait().expect("等待被终止的子进程");
    assert!(!status.success(), "子进程应被强制终止");
}

#[test]
fn taskk_dry_run_matches_listening_port() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("绑定临时端口");
    let port = listener.local_addr().expect("端口地址").port();
    let port_text = port.to_string();
    let own_pid = u64::from(std::process::id());

    let (code, stdout, stderr) = run(&["taskk", "-P", &port_text, "--dry-run", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}；stdout：{stdout}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    let matched = value["data"]["matched"]
        .as_array()
        .expect("matched 不是数组");
    let entry = matched
        .iter()
        .find(|item| item["pid"].as_u64() == Some(own_pid))
        .unwrap_or_else(|| panic!("未按端口匹配到当前进程：{stdout}"));
    assert_eq!(entry["ports"], serde_json::json!([port]));
    drop(listener);
}

#[test]
fn taskk_missing_pid_is_data_error() {
    let (code, stdout, stderr) = run(&["taskk", "-I", "4294967294", "--json"]);
    assert_eq!(code, 4, "未匹配应是数据错误：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["ok"], false);
    assert_eq!(value["error"]["kind"], "data");
    assert_eq!(value["error"]["code"], "taskk.no-match");
    assert!(value["error"]["hint"].is_string());
}

#[test]
fn taskk_help_shows_short_flags() {
    let (code, stdout, _) = run(&["taskk", "--help"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("-P, --port"), "帮助缺少 --port：\n{stdout}");
    assert!(stdout.contains("-I, --pid"), "帮助缺少 --pid：\n{stdout}");
    assert!(
        stdout.contains("--dry-run"),
        "帮助缺少 --dry-run：\n{stdout}"
    );
}

#[test]
fn sysinfo_json_and_text_report_system_facts() {
    let (code, stdout, stderr) = run(&["sysinfo", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}；stdout：{stdout}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["ok"], true);
    assert_eq!(value["tool"], "sysinfo");
    let data = &value["data"];
    for key in ["os", "platform", "arch", "cpu", "cwd"] {
        assert!(
            data[key]
                .as_str()
                .map(|text| !text.trim().is_empty())
                .unwrap_or(false),
            "缺少 {key}：{stdout}"
        );
    }
    assert_eq!(data["arch"], std::env::consts::ARCH);
    if let Some(cores) = data["cpu_cores"].as_u64() {
        assert!(cores >= 1);
    } else {
        assert!(
            data["cpu_cores"].is_null(),
            "cpu_cores 应为数字或 null：{stdout}"
        );
    }
    let cwd = data["cwd"].as_str().expect("cwd 不是字符串");
    assert!(!cwd.contains('\\'), "JSON 路径应使用 /：{cwd}");

    let memory = data.get("memory").expect("缺少 memory 分组");
    let total = memory["total"].as_u64().expect("memory.total");
    let used = memory["used"].as_u64().expect("memory.used");
    let available = memory["available"].as_u64().expect("memory.available");
    let percent = memory["percent"].as_f64().expect("memory.percent");
    assert!(total > 0, "内存总量应大于 0");
    assert_eq!(used + available, total, "used + available 应等于 total");
    assert!(
        (0.0..=100.0).contains(&percent),
        "内存百分比越界：{percent}"
    );

    if let Some(swap) = data.get("swap") {
        let total = swap["total"].as_u64().expect("swap.total");
        let used = swap["used"].as_u64().expect("swap.used");
        assert!(total > 0);
        assert!(used <= total);
    }
    if let Some(disk) = data.get("disk") {
        let total = disk["total"].as_u64().expect("disk.total");
        let used = disk["used"].as_u64().expect("disk.used");
        let free = disk["free"].as_u64().expect("disk.free");
        assert!(total > 0);
        assert!(used <= total);
        assert!(free <= total);
    }
    let boot_unix = data["boot_time_unix"]
        .as_i64()
        .expect("缺少 boot_time_unix");
    assert!(boot_unix > 0);
    assert!(
        data["boot_time"]
            .as_str()
            .map(|text| !text.trim().is_empty())
            .unwrap_or(false),
        "缺少 boot_time：{stdout}"
    );

    let (code, text, stderr) = run(&["sysinfo", "--color", "never"]);
    assert_eq!(code, 0, "stderr：{stderr}；stdout：{text}");
    for label in [
        "系统信息",
        "操作系统",
        "平台",
        "架构",
        "处理器",
        "CPU 核心数",
        "工作目录",
    ] {
        assert!(text.contains(label), "文本缺少 {label}：\n{text}");
    }
    assert!(
        !text.contains("\"schema\""),
        "默认文本不应输出 JSON 信封：\n{text}"
    );
}
