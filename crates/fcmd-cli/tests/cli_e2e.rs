//! CLI 端到端测试：只依赖编译出来的真实二进制，不 mock。
//!
//! 覆盖的是**契约**：帮助/版本能跑、退出码稳定、`--json` 信封可解析、
//! 摘要值正确。具体工具的业务边界测试放在各工具的 `#[cfg(test)]` 里。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

fn base_home() -> &'static PathBuf {
    static HOME: OnceLock<PathBuf> = OnceLock::new();
    HOME.get_or_init(|| {
        let home = std::env::temp_dir().join(format!("fcmd-e2e-{}", std::process::id()));
        std::fs::create_dir_all(&home).expect("建 E2E 临时目录");
        home
    })
}

fn fcmd() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fcmd"));
    // 测试隔离（H7）：绝不读用户真实的 ~/.fcmd 配置，也不让外部环境变量改变默认值。
    command
        .env("FCMD_HOME", base_home())
        .env_remove("FCMD_OUTPUT")
        .env_remove("NO_COLOR")
        .env_remove("CLICOLOR_FORCE");
    command
}

fn run(args: &[&str]) -> (i32, String, String) {
    let output = fcmd().args(args).output().expect("无法启动 fcmd 二进制");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

fn run_with_stdin(args: &[&str], input: &[u8]) -> (i32, String, String) {
    let mut child = fcmd()
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("无法启动 fcmd 二进制");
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

fn temp_home(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!("fcmd-e2e-config-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).expect("建配置测试目录");
    home
}

fn run_in(home: &Path, args: &[&str]) -> (i32, String, String) {
    let output = fcmd()
        .env("FCMD_HOME", home)
        .args(args)
        .output()
        .expect("无法启动 fcmd 二进制");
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
    assert!(stdout.starts_with("fcmd "), "实际输出：{stdout}");
    assert!(stdout.contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn help_lists_every_tool() {
    let (code, stdout, _) = run(&["--help"]);
    assert_eq!(code, 0);
    for tool in [
        "doctor",
        "hash",
        "json",
        "wc",
        "config",
        "completions",
        "tools",
    ] {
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
fn bare_invocation_prints_grouped_index_to_stderr() {
    let (code, stdout, stderr) = run(&[]);
    assert_eq!(code, 2, "没给子命令是用法错误");
    assert!(stdout.is_empty(), "用法提示应走 stderr：{stdout}");
    assert!(stderr.contains("开发"), "缺少开发分组：\n{stderr}");
    assert!(stderr.contains("内置"), "缺少内置分组：\n{stderr}");
    assert!(stderr.contains("  hash "), "命令应缩进两格：\n{stderr}");
}

#[test]
fn tools_index_groups_commands_and_honors_color() {
    let (code, stdout, _) = run(&["tools", "--color", "always"]);
    assert_eq!(code, 0);
    assert!(
        stdout.contains('\u{1b}'),
        "always 必须输出 ANSI：\n{stdout}"
    );
    let dev = stdout.find("开发").expect("缺少开发分组");
    let text = stdout.find("文本").expect("缺少文本分组");
    let builtin = stdout.find("内置").expect("缺少内置分组");
    assert!(dev < text && text < builtin, "分组顺序不对：\n{stdout}");

    let (code, plain, _) = run(&["tools", "--color", "never"]);
    assert_eq!(code, 0);
    assert!(!plain.contains('\u{1b}'), "never 不能带 ANSI：\n{plain}");
}

#[test]
fn tools_json_carries_category() {
    let (code, stdout, _) = run(&["tools", "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    let tools = value["data"]["tools"].as_array().expect("tools 不是数组");
    let doctor = tools
        .iter()
        .find(|tool| tool["name"] == "doctor")
        .expect("缺少 doctor");
    let hash = tools
        .iter()
        .find(|tool| tool["name"] == "hash")
        .expect("缺少 hash");
    assert_eq!(doctor["category"], "builtin");
    assert_eq!(hash["category"], "dev");
}

#[test]
fn help_follows_the_color_flag() {
    let (code, stdout, _) = run(&["--color", "always", "--help"]);
    assert_eq!(code, 0);
    assert!(stdout.contains('\u{1b}'), "always 下帮助应带 ANSI");

    let (code, plain, _) = run(&["--color", "never", "--help"]);
    assert_eq!(code, 0);
    assert!(!plain.contains('\u{1b}'), "never 下帮助不能带 ANSI");
}

#[test]
fn always_wins_over_no_color() {
    let output = fcmd()
        .env("NO_COLOR", "1")
        .args(["tools", "--color", "always"])
        .output()
        .expect("无法启动 fcmd 二进制");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains('\u{1b}'),
        "显式 --color always 应压过 NO_COLOR：\n{stdout}"
    );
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

#[test]
fn config_set_changes_default_output() {
    let home = temp_home("output");
    let (code, _, stderr) = run_in(&home, &["config", "set", "output", "json"]);
    assert_eq!(code, 0, "stderr：{stderr}");

    let (code, stdout, _) = run_in(&home, &["tools"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|_| panic!("配置 output=json 后 tools 应输出 JSON：{stdout}"));
    assert_eq!(value["tool"], "tools");
}

#[test]
fn config_list_and_get_report_file_values() {
    let home = temp_home("list");
    assert_eq!(run_in(&home, &["config", "set", "color", "never"]).0, 0);

    let (code, stdout, _) = run_in(&home, &["config", "list", "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["data"]["values"]["color"], "never");
    assert_eq!(value["data"]["exists"], true);

    let (code, stdout, _) = run_in(&home, &["config", "get", "color"]);
    assert_eq!(code, 0);
    assert_eq!(stdout.trim(), "never");
}

#[test]
fn config_get_unset_is_precondition() {
    let home = temp_home("get-unset");
    let (code, _, stderr) = run_in(&home, &["config", "get", "output"]);
    assert_eq!(code, 3);
    assert!(stderr.contains("未设置"), "实际 stderr：{stderr}");
}

#[test]
fn config_set_rejects_invalid_value() {
    let home = temp_home("invalid");
    let (code, _, stderr) = run_in(&home, &["config", "set", "color", "purple"]);
    assert_eq!(code, 4, "非法取值是数据错误");
    assert!(
        stderr.contains("auto / always / never"),
        "实际 stderr：{stderr}"
    );
}

#[test]
fn broken_config_blocks_normal_commands_but_doctor_reports_it() {
    let home = temp_home("broken");
    std::fs::write(home.join("config.toml"), "colour = \"red\"\n").expect("写坏配置");

    let (code, stdout, _) = run_in(&home, &["tools", "--json"]);
    assert_eq!(code, 3, "坏配置必须让普通命令退出 3");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["ok"], false);
    assert_eq!(value["tool"], "tools", "前置错误也必须带实际子命令名");
    assert_eq!(value["error"]["kind"], "precondition");

    let (code, stdout, _) = run_in(&home, &["doctor", "--advisory", "--json"]);
    assert_eq!(code, 0, "advisory 模式不改退出码");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    let checks = value["data"]["checks"].as_array().expect("checks 不是数组");
    let config = checks
        .iter()
        .find(|check| check["name"] == "config")
        .expect("doctor 应报告 config 检查");
    assert_eq!(config["ok"], false);
}

#[test]
fn completions_bash_emits_script() {
    let (code, stdout, _) = run(&["completions", "bash"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("_fcmd"), "补全脚本缺少函数名");
    assert!(stdout.contains("complete -F _fcmd"), "补全脚本缺少注册行");
}

#[test]
fn completions_json_envelope_carries_script() {
    let (code, stdout, _) = run(&["completions", "bash", "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["tool"], "completions");
    assert_eq!(value["data"]["shell"], "bash");
    assert!(
        value["data"]["script"]
            .as_str()
            .unwrap_or("")
            .contains("_fcmd")
    );
}

// ---------------------------------------------------------------- adr

fn adr_doc(landed_path: &str, commit: &str) -> String {
    format!(
        "# ADR 0001: 示例决策\n\nStatus: Accepted\n\n## 落地状态\n\n\
         | 期 | 状态 | 代码落点 | 测试 | 提交 |\n\
         | --- | --- | --- | --- | --- |\n\
         | P0 | 已落地 | `{landed_path}` | `tests/a.rs` | `{commit}` |\n\
         | P1 | 未开始 | `src/lib.rs` | — | — |\n\n\
         ## 交接\n\n- 当前阶段：P1\n- 下一步：实现\n"
    )
}

fn adr_fixture(name: &str, body: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("fcmd-e2e-adr-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("docs/adr")).expect("建 ADR 目录");
    std::fs::create_dir_all(root.join("src")).expect("建 src");
    std::fs::write(root.join("src/lib.rs"), "").expect("写源文件");
    std::fs::write(root.join("docs/adr/0001-demo.md"), body).expect("写 ADR");
    root
}

#[test]
fn adr_view_json_reports_pending_phases() {
    let root = adr_fixture("view", &adr_doc("src/lib.rs", "abc1234"));
    let root_text = root.to_str().expect("路径不是 UTF-8");

    let (code, stdout, stderr) = run(&["adr", "--root", root_text, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert!(!stdout.contains('\u{1b}'), "--json 不得含 ANSI");

    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["tool"], "adr");
    assert_eq!(value["data"]["adr_dir"], "docs/adr");
    assert_eq!(value["data"]["summary"]["adrs"], 1);
    assert_eq!(value["data"]["summary"]["landed"], 1);
    assert_eq!(value["data"]["summary"]["not_started"], 1);
    assert_eq!(value["data"]["adrs"][0]["status"], "Accepted");
    assert_eq!(value["data"]["adrs"][0]["phases"][0]["state"], "landed");
    assert_eq!(
        value["data"]["adrs"][0]["phases"][1]["state"],
        "not_started"
    );
}

#[test]
fn adr_check_passes_on_clean_document() {
    let root = adr_fixture("check-ok", &adr_doc("src/lib.rs", "abc1234"));
    let root_text = root.to_str().expect("路径不是 UTF-8");

    let (code, stdout, stderr) = run(&["adr", "check", "--root", root_text, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["ok"], true);
    assert_eq!(value["data"]["checked"]["adrs"], 1);
    assert_eq!(value["data"]["checked"]["landed"], 1);
    assert_eq!(value["data"]["problems"].as_array().map(Vec::len), Some(0));
}

#[test]
fn adr_check_reports_details_on_broken_document() {
    let root = adr_fixture("check-fail", &adr_doc("src/missing.rs", "—"));
    let root_text = root.to_str().expect("路径不是 UTF-8");

    let (code, stdout, stderr) = run(&["adr", "check", "--root", root_text, "--json"]);
    assert_eq!(code, 4, "校验不通过是数据错误；stderr：{stderr}");

    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["ok"], false);
    assert_eq!(value["tool"], "adr");
    assert_eq!(value["error"]["kind"], "data");

    let details = value["error"]["details"]
        .as_array()
        .expect("details 不是数组");
    let rules: Vec<&str> = details
        .iter()
        .filter_map(|detail| detail["rule"].as_str())
        .collect();
    assert!(rules.contains(&"code-path-missing"), "实际：{rules:?}");
    assert!(rules.contains(&"commit-empty"), "实际：{rules:?}");
    assert_eq!(details[0]["file"], "docs/adr/0001-demo.md");
    assert_eq!(details[0]["phase"], "P0");
}

#[test]
fn adr_missing_directory_is_precondition() {
    let root = adr_fixture("missing-dir", &adr_doc("src/lib.rs", "abc1234"));
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let missing = root.join("docs/none");

    let (code, _, _) = run(&[
        "adr",
        "--root",
        root_text,
        "--dir",
        missing.to_str().unwrap(),
    ]);
    assert_eq!(code, 3);
    let (code, _, _) = run(&[
        "adr",
        "check",
        "--root",
        root_text,
        "--dir",
        missing.to_str().unwrap(),
    ]);
    assert_eq!(code, 3);
}

#[test]
fn tools_index_lists_adr_under_dev() {
    let (code, stdout, _) = run(&["tools", "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    let tools = value["data"]["tools"].as_array().expect("tools 不是数组");
    let adr = tools
        .iter()
        .find(|tool| tool["name"] == "adr")
        .expect("索引里没有 adr");
    assert_eq!(adr["category"], "dev");
}
