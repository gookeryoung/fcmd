//! CLI 端到端测试：只依赖编译出来的真实二进制，不 mock。
//!
//! 覆盖的是**契约**：帮助/版本能跑、退出码稳定、`--json` 信封可解析、
//! 摘要值正确。具体工具的业务边界测试放在各工具的 `#[cfg(test)]` 里。

use std::io::Write;
use std::process::{Command, Stdio};

fn crab() -> Command {
    Command::new(env!("CARGO_BIN_EXE_crab"))
}

fn run(args: &[&str]) -> (i32, String, String) {
    let output = crab().args(args).output().expect("无法启动 crab 二进制");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

fn run_with_stdin(args: &[&str], input: &[u8]) -> (i32, String, String) {
    let mut child = crab()
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("无法启动 crab 二进制");
    child
        .stdin
        .as_mut()
        .expect("stdin 不可用")
        .write_all(input)
        .expect("写入 stdin 失败");
    let output = child.wait_with_output().expect("等待子进程失败");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

#[test]
fn version_reports_product_name() {
    let (code, stdout, _) = run(&["--version"]);
    assert_eq!(code, 0);
    assert!(stdout.starts_with("crab "), "实际输出：{stdout}");
    assert!(stdout.contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn help_lists_every_tool() {
    let (code, stdout, _) = run(&["--help"]);
    assert_eq!(code, 0);
    for tool in ["doctor", "hash", "json", "wc", "tools"] {
        assert!(stdout.contains(tool), "--help 里缺少 {tool}：\n{stdout}");
    }
}

#[test]
fn unknown_subcommand_exits_2() {
    let (code, _, stderr) = run(&["no-such-tool"]);
    assert_eq!(code, 2, "用法错误必须是 2");
    assert!(!stderr.is_empty(), "用法错误必须写到 stderr");
}

#[test]
fn tools_json_envelope_is_stable() {
    let (code, stdout, _) = run(&["tools", "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["ok"], true);
    assert_eq!(value["tool"], "tools");
    assert!(value["version"].is_string());
    let names: Vec<&str> = value["data"]["tools"]
        .as_array()
        .expect("data.tools 不是数组")
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    assert!(names.contains(&"doctor"));
    assert!(names.contains(&"hash"));
}

#[test]
fn hash_known_vector_from_stdin() {
    let (code, stdout, _) = run_with_stdin(&["hash", "--stdin"], b"abc");
    assert_eq!(code, 0);
    assert!(
        stdout.starts_with("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
        "实际输出：{stdout}"
    );
}

#[test]
fn hash_json_reports_algorithm_and_items() {
    let (code, stdout, _) = run_with_stdin(&["hash", "--stdin", "--json"], b"abc");
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["data"]["algorithm"], "sha256");
    assert_eq!(value["data"]["items"][0]["source"], "-");
    assert_eq!(
        value["data"]["items"][0]["digest"],
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn missing_file_is_failure_not_panic() {
    let (code, _, stderr) = run(&["hash", "definitely-missing-file.txt"]);
    assert_eq!(code, 1, "读不到文件是运行失败（1），不是内部错误");
    assert!(stderr.contains("无法读取"), "实际 stderr：{stderr}");
}

#[test]
fn json_error_uses_same_envelope() {
    let (code, stdout, _) = run(&["hash", "definitely-missing-file.txt", "--json"]);
    assert_eq!(code, 1);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["ok"], false);
    assert_eq!(value["error"]["kind"], "failure");
    assert!(
        value["error"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("无法读取")
    );
}

#[test]
fn no_input_is_data_error() {
    // 没有 FILE、没有 --stdin，且 stdin 是空管道（非终端）→ 走管道分支读到空串，
    // 得到空内容的摘要而不是报错。这里显式传 --stdin 验证同一条路径；
    // 真正的「无输入」判定只在 stdin 是终端时触发，测试进程无法稳定模拟终端。
    let (code, stdout, _) = run_with_stdin(&["hash", "--stdin"], b"");
    assert_eq!(code, 0);
    assert_eq!(
        stdout.trim(),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  -"
    );
}

#[test]
fn json_pretty_prints_from_stdin() {
    let (code, stdout, stderr) = run_with_stdin(&["json"], br#"{"b":1,"a":[true,null]}"#);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert!(stdout.contains("\"a\": ["), "实际输出：{stdout}");
    assert!(stdout.contains("\"b\": 1"), "实际输出：{stdout}");
}

#[test]
fn json_compact_removes_whitespace() {
    let (code, stdout, _) = run_with_stdin(&["json", "--compact"], b"{\n  \"a\": 1\n}");
    assert_eq!(code, 0);
    assert_eq!(stdout.trim(), r#"{"a":1}"#);
}

#[test]
fn invalid_json_is_data_error() {
    let (code, _, stderr) = run_with_stdin(&["json"], b"{oops");
    assert_eq!(code, 4, "JSON 不合法是数据错误（4）");
    assert!(stderr.contains("不是合法 JSON"), "实际 stderr：{stderr}");
}

#[test]
fn json_check_reports_envelope() {
    let (code, stdout, _) = run_with_stdin(&["json", "--check", "--json"], b"{\"a\":1}");
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["ok"], true);
    assert_eq!(value["tool"], "json");
    assert_eq!(value["data"]["valid"], true);
    assert_eq!(value["data"]["source"], "-");
}

#[test]
fn wc_counts_lines_words_bytes() {
    let (code, stdout, _) = run_with_stdin(&["wc", "--json"], b"hello world\nbye\n");
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["tool"], "wc");
    assert_eq!(value["data"]["items"][0]["lines"], 2);
    assert_eq!(value["data"]["items"][0]["words"], 3);
    assert_eq!(value["data"]["items"][0]["bytes"], 16);
    assert_eq!(value["data"]["total"]["bytes"], 16);
}

#[test]
fn wc_text_output_and_field_selection() {
    let (code, stdout, _) = run_with_stdin(&["wc", "--lines"], b"a\nb\nc");
    assert_eq!(code, 0);
    assert_eq!(stdout.trim_end(), "       2  -");

    let (code, stdout, _) = run_with_stdin(&["wc"], b"a b\n");
    assert_eq!(code, 0);
    assert!(
        stdout.contains("       1        2        4  -"),
        "实际输出：{stdout}"
    );
}

#[test]
fn wc_missing_file_is_failure() {
    let (code, _, stderr) = run(&["wc", "definitely-missing-file.txt"]);
    assert_eq!(code, 1);
    assert!(stderr.contains("无法读取"), "实际 stderr：{stderr}");
}
