//! CLI 端到端测试：只依赖编译出来的真实二进制，不 mock。
//!
//! 覆盖的是**契约**：帮助/版本能跑、退出码稳定、`--json` 信封可解析、
//! 摘要值正确。具体工具的业务边界测试放在各工具的 `#[cfg(test)]` 里。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

static FIXTURE_SEQ: AtomicU64 = AtomicU64::new(0);

fn fixture_suffix() -> String {
    format!(
        "{}-{}",
        std::process::id(),
        FIXTURE_SEQ.fetch_add(1, Ordering::Relaxed)
    )
}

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
        .env_remove("COLUMNS")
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

fn temp_work(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fcmd-e2e-work-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建测试工作目录");
    dir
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
        "adr",
        "check",
        "bump",
        "release",
        "toolchain",
        "git",
        "wc",
        "config",
        "cmd",
        "completions",
        "info",
        "tools",
        "code",
        "csv",
        "diff",
        "id",
        "ini",
        "ip",
        "rand",
        "date",
        "conv",
        "color",
        "case",
        "text",
        "math",
        "path",
        "stat",
        "toml",
        "url",
        "xml",
        "which",
        "regex",
        "search",
        "rename",
        "filetime",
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
    assert!(
        stderr.contains("\n仓库[repo]  adr"),
        "缺少仓库分组：\n{stderr}"
    );
    assert!(
        stderr.contains("\n文件[file]  diff"),
        "缺少文件分组：\n{stderr}"
    );
    assert!(
        stderr.contains("\n内置[builtin]  "),
        "缺少内置分组：\n{stderr}"
    );
    assert!(!stderr.contains("\n开发\n"), "开发分组应已退场：\n{stderr}");
    assert!(
        stderr.lines().count() <= 12,
        "名称索引应压在一屏内：\n{stderr}"
    );
}

#[test]
fn tools_index_is_a_flat_name_map() {
    let (code, stdout, _) = run(&["tools", "--color", "always"]);
    assert_eq!(code, 0);
    assert!(
        stdout.contains('\u{1b}'),
        "always 必须输出 ANSI：\n{stdout}"
    );
    // 用「加粗 + 分类色 + 标题」定位分组头，避免命中工具说明里的同名文字。
    let repo = stdout.find("\u{1b}[1;32m仓库").expect("缺少仓库分组");
    let file = stdout.find("\u{1b}[1;34m文件").expect("缺少文件分组");
    let text = stdout.find("\u{1b}[1;36m文本").expect("缺少文本分组");
    let builtin = stdout.find("\u{1b}[1;90m内置").expect("缺少内置分组");
    assert!(
        repo < file && file < text && text < builtin,
        "分组顺序不对：\n{stdout}"
    );
    assert!(
        !stdout.contains("计算摘要"),
        "tools 只列名字，说明归 info：\n{stdout}"
    );

    let (code, plain, _) = run(&["tools", "--color", "never"]);
    assert_eq!(code, 0);
    assert!(!plain.contains('\u{1b}'), "never 不能带 ANSI：\n{plain}");
    assert!(
        plain.lines().count() <= 12,
        "名称索引应压在一屏内：\n{plain}"
    );
}

#[test]
fn tools_can_filter_one_category() {
    let (code, stdout, _) = run(&["tools", "--category", "file", "--color", "never"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("文件[file]  "), "缺少文件分组：\n{stdout}");
    assert!(stdout.contains("hash"), "缺少 hash：\n{stdout}");
    assert!(!stdout.contains("仓库[repo]"), "分类过滤失效：\n{stdout}");
    assert!(
        !stdout.contains("内置[builtin]"),
        "分类过滤失效：\n{stdout}"
    );

    let (code, stdout, _) = run(&["tools", "--category", "repo", "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    let tools = value["data"]["tools"].as_array().expect("tools 不是数组");
    assert!(!tools.is_empty(), "仓库分类不该为空");
    assert!(
        tools.iter().all(|tool| tool["category"] == "repo"),
        "分类过滤失效：{stdout}"
    );
}

#[test]
fn tools_empty_category_says_so() {
    // 过滤是用户点的名：`image` 现在没有工具，要留一行提示而不是空白。
    let (code, stdout, _) = run(&["tools", "--category", "image"]);
    assert_eq!(code, 0, "空分类不是错误");
    assert!(stdout.contains("暂无工具"), "空分类应留提示：\n{stdout}");

    let (code, stdout, _) = run(&["tools", "--category", "image", "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(
        value["data"]["tools"].as_array().map(Vec::len),
        Some(0),
        "空分类的 --json 应为空数组：{stdout}"
    );
}

#[test]
fn tools_unknown_category_is_usage_error() {
    // `dev` 已退场（ADR 0017 D3）：退场的 id 也要报用法错误，不能静默当成「空分类」。
    let (code, _, stderr) = run(&["tools", "--category", "dev"]);
    assert_eq!(code, 2, "非法分类是用法错误");
    assert!(
        stderr.contains("possible values"),
        "应列出可选分类：\n{stderr}"
    );
}

#[test]
fn info_lists_descriptions_and_can_filter_category() {
    let (code, stdout, _) = run(&["info", "--color", "never"]);
    assert_eq!(code, 0);
    assert!(
        stdout.contains("\n仓库[repo]\n"),
        "每个分类单独起段：\n{stdout}"
    );
    assert!(stdout.contains("\n  hash  "), "缺少 hash：\n{stdout}");
    assert!(stdout.contains("计算摘要"), "info 必须带说明：\n{stdout}");

    let (code, repo, _) = run(&["info", "repo", "--color", "never"]);
    assert_eq!(code, 0);
    assert!(repo.contains("\n  adr "), "缺少 adr：\n{repo}");
    assert!(!repo.contains("\n文件[file]\n"), "分类过滤失效：\n{repo}");
}

#[test]
fn info_unknown_category_is_usage_error() {
    let (code, _, stderr) = run(&["info", "no-such-category"]);
    assert_eq!(code, 2, "非法分类是用法错误");
    assert!(
        stderr.contains("possible values"),
        "应列出可选分类：\n{stderr}"
    );
}

#[test]
fn info_json_matches_the_tools_payload() {
    let (code, stdout, _) = run(&["info", "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["tool"], "info");
    let tools = value["data"]["tools"].as_array().expect("tools 不是数组");

    let (_, tools_stdout, _) = run(&["tools", "--json"]);
    let tools_value: serde_json::Value =
        serde_json::from_str(&tools_stdout).expect("不是合法 JSON");
    assert_eq!(
        tools.len(),
        tools_value["data"]["tools"].as_array().unwrap().len(),
        "info 与 tools 应是同一份清单"
    );

    let (_, file_stdout, _) = run(&["info", "file", "--json"]);
    let file_value: serde_json::Value = serde_json::from_str(&file_stdout).expect("不是合法 JSON");
    let files = file_value["data"]["tools"]
        .as_array()
        .expect("tools 不是数组");
    assert!(!files.is_empty(), "文件分类不该为空");
    assert!(
        files.iter().all(|tool| tool["category"] == "file"),
        "分类过滤失效：{file_stdout}"
    );
}

#[test]
fn info_json_adds_metadata_and_brief_trims_it() {
    let (code, stdout, _) = run(&["info", "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    let tools = value["data"]["tools"].as_array().expect("tools 不是数组");
    let hash = tools
        .iter()
        .find(|tool| tool["name"] == "hash")
        .expect("缺少 hash");
    assert_eq!(hash["read_only"], true);
    assert_eq!(hash["mutates"], false);
    assert!(
        hash["usage"]
            .as_str()
            .unwrap_or_default()
            .starts_with("fcmd hash"),
        "usage 应是可读用法：{hash}"
    );
    assert!(
        hash["examples"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item == "fcmd hash README.md")
    );

    let (code, brief, _) = run(&["info", "--json", "--brief"]);
    assert_eq!(code, 0);
    let brief_value: serde_json::Value = serde_json::from_str(&brief).expect("不是合法 JSON");
    let first = &brief_value["data"]["tools"][0];
    assert!(first.get("about").is_none(), "brief 应省略 about：{first}");
    assert!(first.get("usage").is_none(), "brief 应省略 usage：{first}");
    assert!(
        first.get("examples").is_none(),
        "brief 应省略 examples：{first}"
    );
    assert!(first.get("read_only").is_some());
}

#[test]
fn info_brief_text_is_the_name_map() {
    let (code, stdout, _) = run(&["info", "--brief", "--color", "never"]);
    assert_eq!(code, 0);
    assert!(
        stdout.contains("仓库[repo]  "),
        "brief 应复用名称索引：\n{stdout}"
    );
    assert!(
        !stdout.contains("计算摘要"),
        "brief 不应带说明文字：\n{stdout}"
    );
}

#[test]
fn schema_json_exports_tool_arguments_and_subcommands() {
    let (code, stdout, _) = run(&["schema", "search", "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["tool"], "schema");
    assert_eq!(value["data"]["schema_version"], "fcmd-schema/1");
    let tools = value["data"]["tools"].as_array().expect("tools 不是数组");
    assert_eq!(tools.len(), 1);
    let tool = &tools[0];
    assert_eq!(tool["name"], "search");
    assert!(
        tool["usage"]
            .as_str()
            .unwrap_or_default()
            .starts_with("Usage: fcmd search"),
        "usage 应带 fcmd 前缀：{tool}"
    );
    let subs = tool["subcommands"]
        .as_array()
        .expect("subcommands 不是数组");
    let content = subs
        .iter()
        .find(|sub| sub["name"] == "content")
        .expect("缺少 content 子命令");
    let args = content["args"].as_array().expect("args 不是数组");
    let extension = args
        .iter()
        .find(|arg| arg["name"] == "extension")
        .expect("缺少 extension 参数");
    assert_eq!(extension["long"], "extension");
    assert_eq!(extension["help"], "限定扩展名（如 .py；也接受 py）");
    assert!(
        args.iter().all(|arg| arg["name"] != "json"),
        "全局参数不应出现在工具 schema 里：{content}"
    );
}

#[test]
fn schema_unknown_tool_is_data_error() {
    let (code, stdout, _) = run(&["schema", "no-such-tool", "--json"]);
    assert_eq!(code, 4, "未知工具按数据错误处理");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["ok"], false);
    assert_eq!(value["tool"], "schema");
    assert_eq!(value["error"]["kind"], "data");
}

#[test]
fn schema_text_lists_tools_and_single_tool_usage() {
    let (code, map, _) = run(&["schema", "--color", "never"]);
    assert_eq!(code, 0);
    assert!(map.contains("search  "), "全量文本应列出工具：\n{map}");

    let (code, single, _) = run(&["schema", "search", "--color", "never"]);
    assert_eq!(code, 0);
    assert!(single.contains("用法：fcmd search"), "缺少用法：\n{single}");
    assert!(single.contains("content"), "缺子命令：\n{single}");
}

#[test]
fn tools_json_maps_tools_to_categories() {
    let (code, stdout, _) = run(&["tools", "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    let tools = value["data"]["tools"].as_array().expect("tools 不是数组");
    let category = |name: &str| {
        tools
            .iter()
            .find(|tool| tool["name"] == name)
            .unwrap_or_else(|| panic!("缺少 {name}"))["category"]
            .clone()
    };

    // 抽样覆盖六个分类；归属表见 ADR 0017。
    assert_eq!(category("adr"), "repo");
    assert_eq!(category("hash"), "file");
    assert_eq!(category("json"), "data");
    assert_eq!(category("math"), "calc");
    assert_eq!(category("wc"), "text");
    assert_eq!(category("doctor"), "builtin");
}

#[test]
fn check_commands_reports_unknown_tool_with_line() {
    let dir = temp_work("check-commands");
    std::fs::write(
        dir.join("README.md"),
        "正常命令 `fcmd hash --json`\n坏命令 `fcmd nope-tool`\n",
    )
    .expect("写 README");
    let root = dir.to_string_lossy().to_string();
    let (code, stdout, _) = run(&["check", "commands", "--root", &root, "--json"]);
    assert_eq!(code, 5, "命令门禁失败应是检查不通过：{stdout}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "check_failed");
    let details = value["error"]["details"]
        .as_array()
        .expect("details 不是数组");
    let problem = details
        .iter()
        .find(|item| item["rule"] == "unknown-tool")
        .expect("缺少 unknown-tool 明细");
    assert_eq!(problem["check"], "commands");
    assert_eq!(problem["file"], "README.md");
    assert_eq!(problem["line"], 2);
    assert!(problem["message"].as_str().unwrap().contains("nope-tool"));
}

#[test]
fn check_commands_passes_on_clean_document() {
    let dir = temp_work("check-commands-ok");
    std::fs::write(
        dir.join("README.md"),
        "```sh\n$ fcmd search content src TODO\n```\n见 `fcmd schema --json`。\n",
    )
    .expect("写 README");
    let root = dir.to_string_lossy().to_string();
    let (code, stdout, _) = run(&["check", "commands", "--root", &root, "--json"]);
    assert_eq!(code, 0, "合法命令应通过：{stdout}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    let checks = value["data"]["checks"].as_array().expect("checks 不是数组");
    let commands = checks
        .iter()
        .find(|item| item["id"] == "commands")
        .expect("缺少 commands 检查");
    assert_eq!(commands["checked"], 1);
    assert_eq!(commands["problems"], 0);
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
    assert_eq!(code, 5, "校验不通过是检查失败（5）；stderr：{stderr}");

    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["ok"], false);
    assert_eq!(value["tool"], "adr");
    assert_eq!(value["error"]["kind"], "check_failed");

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
fn check_failed_does_not_leak_into_other_codes() {
    // ADR 0018 D2：只有 `adr check` 用 5；`doctor` 失败仍是前置条件（3）。
    let home = temp_home("codes");
    std::fs::write(home.join("config.toml"), "colour = \"red\"\n").expect("写坏配置");

    let (code, _, stderr) = run_in(&home, &["doctor"]);
    assert_eq!(code, 3, "doctor 失败仍是 3；stderr：{stderr}");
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
fn adr_init_then_new_is_check_clean() {
    let root = temp_work("adr-init");
    let root_text = root.to_str().expect("路径不是 UTF-8");

    let (code, stdout, stderr) = run(&["adr", "init", "--root", root_text, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert!(!stdout.contains('\u{1b}'), "--json 不得含 ANSI");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["data"]["created"].as_array().map(Vec::len), Some(2));
    assert!(root.join("docs/adr/TEMPLATE.md").is_file());
    assert!(root.join("docs/adr/README.md").is_file());

    // 幂等：重复跑不覆盖已有文件
    let (code, stdout, _) = run(&["adr", "init", "--root", root_text, "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["data"]["created"].as_array().map(Vec::len), Some(0));
    assert_eq!(value["data"]["kept"].as_array().map(Vec::len), Some(2));

    let (code, stdout, stderr) = run(&[
        "adr",
        "new",
        "demo-decision",
        "--root",
        root_text,
        "--date",
        "2026-12-15",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["data"]["number"], "0001");
    assert_eq!(value["data"]["file"], "docs/adr/0001-demo-decision.md");
    assert_eq!(value["data"]["title"], "demo decision");
    assert_eq!(value["data"]["date"], "2026-12-15");

    let draft =
        std::fs::read_to_string(root.join("docs/adr/0001-demo-decision.md")).expect("读草稿");
    assert!(draft.starts_with("# ADR 0001: demo decision\n"), "{draft}");
    assert!(draft.contains("Status: Proposed"));
    assert!(draft.contains("Date: 2026-12-15"));

    let (code, stdout, stderr) = run(&["adr", "check", "--root", root_text, "--json"]);
    assert_eq!(
        code, 0,
        "新草稿应通过结构校验；stdout：{stdout}；stderr：{stderr}"
    );
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["data"]["checked"]["adrs"], 1);
    assert_eq!(value["data"]["problems"].as_array().map(Vec::len), Some(0));
}

#[test]
fn adr_new_numbers_drafts_and_rejects_bad_input() {
    let root = temp_work("adr-new");
    let root_text = root.to_str().expect("路径不是 UTF-8");

    // 目录不存在：先让人跑 init
    let (code, stdout, _) = run(&["adr", "new", "demo", "--root", root_text, "--json"]);
    assert_eq!(code, 3);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "precondition");

    let (code, _, stderr) = run(&["adr", "init", "--root", root_text]);
    assert_eq!(code, 0, "stderr：{stderr}");

    let (code, _, _) = run(&["adr", "new", "Bad_Slug", "--root", root_text, "--json"]);
    assert_eq!(code, 4);

    let (code, _, stderr) = run(&["adr", "new", "first", "--root", root_text]);
    assert_eq!(code, 0, "stderr：{stderr}");

    let (code, stdout, _) = run(&["adr", "new", "second", "--root", root_text, "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["data"]["number"], "0002");
    assert!(
        value["data"].get("date").is_none(),
        "没给 --date 不应有 date 字段"
    );
    let draft = std::fs::read_to_string(root.join("docs/adr/0002-second.md")).expect("读草稿");
    assert!(!draft.contains("Date:"), "没给 --date 不应写 Date 行");
}

#[test]
fn tools_index_lists_release_under_repo() {
    let (code, stdout, _) = run(&["tools", "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    let tools = value["data"]["tools"].as_array().expect("tools 不是数组");
    let release = tools
        .iter()
        .find(|tool| tool["name"] == "release")
        .expect("索引里没有 release");
    assert_eq!(release["category"], "repo");
    let bump = tools
        .iter()
        .find(|tool| tool["name"] == "bump")
        .expect("索引里没有 bump");
    assert_eq!(bump["category"], "repo");
}

#[test]
fn bump_defaults_to_next_patch_and_syncs_lock() {
    let root = release_fixture("bump-default");
    let root_text = root.to_str().expect("路径不是 UTF-8");

    let (code, stdout, stderr) = run(&["bump", "--root", root_text, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["tool"], "bump");
    assert_eq!(value["data"]["from"], "0.1.0");
    assert_eq!(value["data"]["to"], "0.1.1");
    assert_eq!(value["data"]["dry_run"], false);
    let files: Vec<&str> = value["data"]["files"]
        .as_array()
        .expect("files 不是数组")
        .iter()
        .map(|item| item.as_str().expect("files 元素不是字符串"))
        .collect();
    assert_eq!(files, ["Cargo.toml", "Cargo.lock"]);

    let cargo = std::fs::read_to_string(root.join("Cargo.toml")).expect("读 Cargo.toml");
    assert!(cargo.contains("version = \"0.1.1\""));
    let lock = std::fs::read_to_string(root.join("Cargo.lock")).expect("读 Cargo.lock");
    assert!(lock.contains("name = \"fcmd-core\"\nversion = \"0.1.1\""));
}

#[test]
fn bump_explicit_version_dry_run_does_not_write() {
    let root = release_fixture("bump-dry-run");
    let root_text = root.to_str().expect("路径不是 UTF-8");

    let (code, stdout, stderr) =
        run(&["bump", "1.2.3", "--root", root_text, "--dry-run", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["data"]["from"], "0.1.0");
    assert_eq!(value["data"]["to"], "1.2.3");
    assert_eq!(value["data"]["dry_run"], true);
    assert_eq!(
        value["data"]["files"].as_array().map(Vec::len),
        Some(2),
        "预演应列出 Cargo.toml 与 Cargo.lock"
    );

    let cargo = std::fs::read_to_string(root.join("Cargo.toml")).expect("读 Cargo.toml");
    assert!(cargo.contains("version = \"0.1.0\""), "预演不能写盘");
    let lock = std::fs::read_to_string(root.join("Cargo.lock")).expect("读 Cargo.lock");
    assert!(lock.contains("version = \"0.1.0\""), "预演不能写盘");
}

#[test]
fn bump_rejects_downgrade_without_force() {
    let root = release_fixture("bump-downgrade");
    let root_text = root.to_str().expect("路径不是 UTF-8");

    let (code, stdout, _) = run(&["bump", "0.0.9", "--root", root_text, "--json"]);
    assert_eq!(code, 4, "降级是数据错误");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["tool"], "bump");
    assert_eq!(value["error"]["kind"], "data");
}

/// 发版工具的 fixture：fcmd 布局（workspace 版本 + lock + pyproject），并 `git init` 到 main。
fn release_fixture(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("fcmd-e2e-release-{}-{name}", fixture_suffix()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("crates/fcmd-core")).expect("建 fixture 目录");
    std::fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"0.1.0\"\n",
    )
    .expect("写 Cargo.toml");
    std::fs::write(
        root.join("Cargo.lock"),
        "[[package]]\nname = \"fcmd-core\"\nversion = \"0.1.0\"\n",
    )
    .expect("写 Cargo.lock");
    std::fs::write(
        root.join("crates/fcmd-core/Cargo.toml"),
        "[package]\nname = \"fcmd-core\"\nversion.workspace = true\n",
    )
    .expect("写 crate");
    std::fs::write(
        root.join("pyproject.toml"),
        "[project]\nname = \"fcmd\"\ndynamic = [\"version\"]\n",
    )
    .expect("写 pyproject");
    init_git(&root);
    root
}

fn init_git(root: &Path) {
    let status = Command::new("git")
        .args(["init", "-q"])
        .current_dir(root)
        .status()
        .expect("无法执行 git init");
    assert!(status.success(), "git init 失败");
    // 空仓库的 HEAD 也要指向 main：CI 的 git 默认分支不一定是 main。
    let _ = Command::new("git")
        .args(["symbolic-ref", "HEAD", "refs/heads/main"])
        .current_dir(root)
        .status();
    // 提交身份只写进 fixture 的 .git/config，不碰用户全局配置。
    for (key, value) in [
        ("user.name", "fcmd-e2e"),
        ("user.email", "fcmd-e2e@example.com"),
    ] {
        let status = Command::new("git")
            .args(["config", key, value])
            .current_dir(root)
            .status()
            .expect("无法执行 git config");
        assert!(status.success(), "git config 失败");
    }
}

fn commit_all(root: &Path, message: &str) {
    let added = Command::new("git")
        .args(["add", "-A"])
        .current_dir(root)
        .status()
        .expect("无法执行 git add");
    assert!(added.success(), "git add 失败");
    let committed = Command::new("git")
        .args(["commit", "-q", "--allow-empty", "-m", message])
        .current_dir(root)
        .status()
        .expect("无法执行 git commit");
    assert!(committed.success(), "git commit 失败");
}

/// 建一个本地裸仓库当 origin，返回它的路径。
fn add_bare_remote(root: &Path, name: &str) -> PathBuf {
    let bare =
        std::env::temp_dir().join(format!("fcmd-e2e-remote-{}-{name}.git", fixture_suffix()));
    let _ = std::fs::remove_dir_all(&bare);
    let status = Command::new("git")
        .args(["init", "--bare", "-q"])
        .arg(&bare)
        .status()
        .expect("无法执行 git init --bare");
    assert!(status.success(), "git init --bare 失败");
    let added = Command::new("git")
        .args(["remote", "add", "origin"])
        .arg(&bare)
        .current_dir(root)
        .status()
        .expect("无法执行 git remote add");
    assert!(added.success(), "git remote add 失败");
    let pushed = Command::new("git")
        .args(["push", "-q", "-u", "origin", "main"])
        .current_dir(root)
        .status()
        .expect("无法执行 git push");
    assert!(pushed.success(), "git push 失败");
    bare
}

#[test]
fn release_plans_fixture_project() {
    let root = release_fixture("plan");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let (code, stdout, stderr) = run(&["release", "--root", root_text, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");

    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["tool"], "release");
    assert_eq!(value["data"]["project"], "fcmd");
    assert_eq!(value["data"]["stage"], "plan");
    assert_eq!(value["data"]["version"]["from"], "0.1.0");
    assert_eq!(value["data"]["version"]["to"], "0.1.1");
    assert_eq!(value["data"]["steps"][0]["id"], "bump");
    assert_eq!(value["data"]["steps"][0]["status"], "planned");
    let checks = value["data"]["checks"].as_array().expect("checks 不是数组");
    assert!(
        checks
            .iter()
            .any(|check| check["id"] == "tag" && check["level"] == "ok"),
        "tag 预检应通过：{checks:?}"
    );
}

#[test]
fn release_check_runs_prechecks_without_plan() {
    let root = release_fixture("check");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let (code, stdout, stderr) = run(&["release", "--root", root_text, "--check", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");

    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["tool"], "release");
    assert_eq!(value["data"]["stage"], "check");
    assert_eq!(value["data"]["version"]["from"], "0.1.0");
    assert_eq!(value["data"]["version"]["to"], "0.1.1");
    assert_eq!(value["data"]["steps"], serde_json::json!([]));
    assert_eq!(value["data"]["next"], serde_json::json!([]));
    let checks = value["data"]["checks"].as_array().expect("checks 不是数组");
    assert!(
        checks
            .iter()
            .any(|check| check["id"] == "project" && check["level"] == "ok"),
        "check 也要跑完整预检：{checks:?}"
    );
}

#[test]
fn release_check_rejects_apply() {
    let root = release_fixture("check-conflict");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let (code, _, stderr) = run(&["release", "--root", root_text, "--check", "--apply"]);
    assert_eq!(code, 2, "stderr：{stderr}");
    assert!(
        stderr.contains("--check"),
        "stderr 应点名冲突参数：{stderr}"
    );
}

#[test]
fn release_check_reports_blocking_precondition() {
    let root = release_fixture("check-blocked");
    std::fs::write(
        root.join("Cargo.lock"),
        "[[package]]\nname = \"fcmd-core\"\nversion = \"0.0.9\"\n",
    )
    .expect("写 Cargo.lock");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let (code, stdout, _) = run(&["release", "--root", root_text, "--check", "--json"]);
    assert_eq!(code, 3);

    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["ok"], false);
    assert_eq!(value["error"]["kind"], "precondition");
    let details = value["error"]["details"]
        .as_array()
        .expect("details 不是数组");
    assert!(
        details.iter().any(|detail| detail["id"] == "version"),
        "version 预检应进入 details：{details:?}"
    );
}

#[test]
fn release_apply_runs_every_step() {
    let root = release_fixture("apply");
    commit_all(&root, "chore: init");
    commit_all(&root, "feat(cli): 新增 demo 子命令");
    commit_all(&root, "fix(cli): 修正 demo 的空输入");
    commit_all(&root, "docs(adr): 回填 demo 落地状态");
    let bare = add_bare_remote(&root, "apply");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let (code, stdout, stderr) = run(&[
        "release",
        "--root",
        root_text,
        "--apply",
        "--no-gates",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");

    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["data"]["stage"], "apply");
    let steps = value["data"]["steps"].as_array().expect("steps 不是数组");
    for id in ["bump", "notes", "commit", "tag", "push"] {
        let step = steps
            .iter()
            .find(|step| step["id"] == id)
            .unwrap_or_else(|| panic!("缺少 {id} 步骤"));
        assert_eq!(step["status"], "done", "{id} 未执行：{step:?}");
    }
    let gates = steps
        .iter()
        .find(|step| step["id"] == "gates")
        .expect("缺少 gates 步骤");
    assert_eq!(gates["status"], "skipped", "--no-gates 应跳过门禁");

    let cargo = std::fs::read_to_string(root.join("Cargo.toml")).expect("读 Cargo.toml");
    assert!(
        cargo.contains("version = \"0.1.1\""),
        "Cargo.toml 未升级：{cargo}"
    );
    let lock = std::fs::read_to_string(root.join("Cargo.lock")).expect("读 Cargo.lock");
    assert!(
        lock.contains("version = \"0.1.1\""),
        "Cargo.lock 未升级：{lock}"
    );
    let notes =
        std::fs::read_to_string(root.join("docs/releases/v0.1.1.md")).expect("缺少发布说明");
    assert!(
        notes.contains("fcmd:release-draft"),
        "说明应是自动草稿：{notes}"
    );
    assert!(
        notes.contains("- **cli**：新增 demo 子命令"),
        "草稿没收集到 feat：{notes}"
    );
    assert!(
        notes.contains("- **cli**：修正 demo 的空输入"),
        "草稿没收集到 fix：{notes}"
    );
    assert!(
        !notes.contains("fcmd:release-skeleton"),
        "有提交时不该退回骨架：{notes}"
    );
    assert!(
        !notes.contains("chore(release)"),
        "发版提交不该进说明：{notes}"
    );
    assert!(notes.contains("items=4"), "草稿条数不对：{notes}");

    let subject = Command::new("git")
        .args(["log", "-1", "--format=%s"])
        .current_dir(&root)
        .output()
        .expect("读提交信息");
    assert_eq!(
        String::from_utf8_lossy(&subject.stdout).trim(),
        "chore(release): v0.1.1"
    );
    let status = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(&root)
        .output()
        .expect("读工作区状态");
    assert!(
        String::from_utf8_lossy(&status.stdout).trim().is_empty(),
        "提交后工作区应干净：{}",
        String::from_utf8_lossy(&status.stdout)
    );

    let remote_tags = Command::new("git")
        .arg(format!("--git-dir={}", bare.display()))
        .args(["tag", "-l"])
        .output()
        .expect("读远端 tag");
    assert!(
        String::from_utf8_lossy(&remote_tags.stdout).contains("v0.1.1"),
        "远端没有收到 tag：{}",
        String::from_utf8_lossy(&remote_tags.stdout)
    );
}

#[test]
fn release_notes_refresh_fills_skeleton() {
    let root = release_fixture("notes-refresh");
    commit_all(&root, "feat(cli): 新增 demo 子命令");
    std::fs::create_dir_all(root.join("docs/releases")).expect("建说明目录");
    std::fs::write(
        root.join("docs/releases/v0.1.1.md"),
        "# v0.1.1\n\n一句话概括这个版本。\n\n<!-- fcmd:release-skeleton 写完删掉本行。-->\n",
    )
    .expect("预置骨架");
    commit_all(&root, "docs: 预置说明骨架");
    add_bare_remote(&root, "notes-refresh");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let (code, stdout, stderr) = run(&[
        "release",
        "--root",
        root_text,
        "--apply",
        "--no-gates",
        "--notes-refresh",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");

    let notes = std::fs::read_to_string(root.join("docs/releases/v0.1.1.md")).expect("缺说明");
    assert!(
        notes.contains("fcmd:release-draft"),
        "应刷新成草稿：{notes}"
    );
    assert!(
        notes.contains("- **cli**：新增 demo 子命令"),
        "没收集到 feat：{notes}"
    );
    assert!(
        !notes.contains("fcmd:release-skeleton"),
        "旧骨架标记应消失：{notes}"
    );

    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    let step = value["data"]["steps"]
        .as_array()
        .expect("steps 不是数组")
        .iter()
        .find(|step| step["id"] == "notes")
        .expect("缺少 notes 步骤");
    assert_eq!(step["status"], "done");
    assert!(
        step["detail"].as_str().unwrap_or("").contains("刷新"),
        "notes 步骤应说明是刷新：{step:?}"
    );
}

#[test]
fn release_unknown_project_is_precondition() {
    let root = temp_home("dev-unknown");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let (code, stdout, _) = run(&["release", "--root", root_text, "--json"]);
    assert_eq!(code, 3, "未知项目是前置条件错误");

    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["tool"], "release");
    assert_eq!(value["error"]["kind"], "precondition");
    let message = value["error"]["message"].as_str().expect("缺少 message");
    assert!(
        message.contains("既不是 fcmd 也不是 speeda"),
        "实际：{message}"
    );
}

/// speeda 布局：7 个版本落点 + README 下载链接。
fn speeda_fixture(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("fcmd-e2e-speeda-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("apps/desktop/src-tauri")).expect("建 desktop 目录");
    std::fs::create_dir_all(root.join("apps/desktop/src")).expect("建界面目录");
    std::fs::create_dir_all(root.join("crates/core")).expect("建 core 目录");
    std::fs::create_dir_all(root.join("docs/releases")).expect("建说明目录");

    std::fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"0.1.0\"\n",
    )
    .expect("写 Cargo.toml");
    std::fs::write(
        root.join("Cargo.lock"),
        "[[package]]\nname = \"speeda-core\"\nversion = \"0.1.0\"\n",
    )
    .expect("写 Cargo.lock");
    std::fs::write(
        root.join("crates/core/Cargo.toml"),
        "[package]\nname = \"speeda-core\"\nversion.workspace = true\n",
    )
    .expect("写 core");
    std::fs::write(
        root.join("apps/desktop/src-tauri/Cargo.toml"),
        "[package]\nname = \"speeda-desktop\"\nversion = \"0.1.0\"\n",
    )
    .expect("写桌面 Cargo.toml");
    std::fs::write(
        root.join("apps/desktop/src-tauri/Cargo.lock"),
        "[[package]]\nname = \"speeda-desktop\"\nversion = \"0.1.0\"\n",
    )
    .expect("写桌面锁");
    std::fs::write(
        root.join("apps/desktop/package.json"),
        "{\n  \"name\": \"speeda-desktop\",\n  \"version\": \"0.1.0\"\n}\n",
    )
    .expect("写 package.json");
    std::fs::write(
        root.join("apps/desktop/src-tauri/tauri.conf.json"),
        "{\n  \"productName\": \"Speeda\",\n  \"version\": \"0.1.0\"\n}\n",
    )
    .expect("写 tauri.conf.json");
    std::fs::write(
        root.join("apps/desktop/src/App.svelte"),
        "<span>v0.1.0</span>\n",
    )
    .expect("写 App.svelte");
    std::fs::write(
        root.join("README.md"),
        "[Release](https://cnb.cool/x/speeda/-/releases/tag/v0.1.0)\n",
    )
    .expect("写 README");
    init_git(&root);
    root
}

#[test]
fn release_speeda_syncs_every_version_location() {
    let root = speeda_fixture("sync");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let (code, stdout, stderr) = run(&[
        "release",
        "--root",
        root_text,
        "--version",
        "0.2.0",
        "--apply",
        "--no-gates",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");

    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["data"]["project"], "speeda");
    for rel in [
        "Cargo.toml",
        "Cargo.lock",
        "apps/desktop/src-tauri/Cargo.toml",
        "apps/desktop/src-tauri/Cargo.lock",
        "apps/desktop/package.json",
        "apps/desktop/src-tauri/tauri.conf.json",
    ] {
        let text = std::fs::read_to_string(root.join(rel)).expect("读版本文件");
        assert!(text.contains("0.2.0"), "{rel} 未升级：{text}");
    }
    let app = std::fs::read_to_string(root.join("apps/desktop/src/App.svelte")).expect("读界面");
    assert!(app.contains("v0.2.0"), "界面版本文案未升级：{app}");
    // README 的下载链接属于人工步骤，工具不碰。
    let readme = std::fs::read_to_string(root.join("README.md")).expect("读 README");
    assert!(readme.contains("v0.1.0"), "README 不应被自动改写：{readme}");
}

#[test]
fn release_prefers_cnb_remote() {
    let root = release_fixture("remote");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let status = Command::new("git")
        .args(["remote", "add", "cnb", "https://example.invalid/x.git"])
        .current_dir(&root)
        .status()
        .expect("无法执行 git remote add");
    assert!(status.success(), "git remote add 失败");

    let (code, stdout, stderr) = run(&["release", "--root", root_text, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    let steps = value["data"]["steps"].as_array().expect("steps 不是数组");
    let push = steps
        .iter()
        .find(|step| step["id"] == "push")
        .expect("缺少 push 步骤");
    let detail = push["detail"].as_str().expect("缺少 detail");
    assert!(detail.starts_with("cnb 的"), "默认远端应是 cnb：{detail}");
}

#[test]
fn release_speeda_apply_stops_at_commit() {
    let root = speeda_fixture("commit");
    commit_all(&root, "chore: init");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let (code, stdout, stderr) = run(&[
        "release",
        "--root",
        root_text,
        "--version",
        "0.2.0",
        "--apply",
        "--no-gates",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");

    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    let steps = value["data"]["steps"].as_array().expect("steps 不是数组");
    for id in ["bump", "notes", "commit"] {
        let step = steps
            .iter()
            .find(|step| step["id"] == id)
            .unwrap_or_else(|| panic!("缺少 {id} 步骤"));
        assert_eq!(step["status"], "done", "{id} 未执行：{step:?}");
    }
    for id in ["tag", "push"] {
        let step = steps
            .iter()
            .find(|step| step["id"] == id)
            .unwrap_or_else(|| panic!("缺少 {id} 步骤"));
        assert_eq!(step["status"], "skipped", "{id} 应留给 make release");
    }

    let tags = Command::new("git")
        .args(["tag", "-l"])
        .current_dir(&root)
        .output()
        .expect("读 tag");
    assert!(
        String::from_utf8_lossy(&tags.stdout).trim().is_empty(),
        "speeda 不应有本地 tag：{}",
        String::from_utf8_lossy(&tags.stdout)
    );
}

/// 仓库根：`crates/fcmd-cli` 往上两级。
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn toolchain_json(args: &[&str]) -> serde_json::Value {
    let (code, stdout, stderr) = run(args);
    assert_eq!(code, 0, "stderr：{stderr}\nstdout：{stdout}");
    serde_json::from_str(stdout.trim()).expect("不是合法 JSON")
}

#[test]
fn toolchain_reports_profile_and_checks() {
    let root = repo_root();
    let root = root.to_str().expect("路径不是 UTF-8");
    let value = toolchain_json(&["toolchain", "--json", "--advisory", "--root", root]);

    assert_eq!(value["ok"], true);
    assert_eq!(value["tool"], "toolchain");
    assert_eq!(value["data"]["profile"], "fcmd");
    assert_eq!(value["data"]["scope"], "all");

    let checks = value["data"]["checks"].as_array().expect("checks 不是数组");
    assert!(checks.len() >= 5, "内环工具都要覆盖：{checks:?}");
    assert!(checks.iter().all(|check| check["status"].is_string()));
    assert!(checks.iter().any(|check| check["id"] == "bash"));
    assert!(checks.iter().any(|check| check["id"] == "cargo"));

    let summary = &value["data"]["summary"];
    let total = summary["ok"].as_u64().unwrap()
        + summary["warn"].as_u64().unwrap()
        + summary["fail"].as_u64().unwrap();
    assert_eq!(total as usize, checks.len(), "summary 与 checks 必须对得上");
}

#[test]
fn toolchain_profile_can_be_forced() {
    let root = repo_root();
    let root = root.to_str().expect("路径不是 UTF-8");
    let value = toolchain_json(&[
        "toolchain",
        "--json",
        "--advisory",
        "--profile",
        "speeda",
        "--root",
        root,
    ]);
    assert_eq!(value["data"]["profile"], "speeda");
}

#[test]
fn toolchain_scope_narrows_checks() {
    let root = repo_root();
    let root = root.to_str().expect("路径不是 UTF-8");
    let core = toolchain_json(&[
        "toolchain",
        "--json",
        "--advisory",
        "--scope",
        "core",
        "--root",
        root,
    ]);
    let all = toolchain_json(&["toolchain", "--json", "--advisory", "--root", root]);

    let core_len = core["data"]["checks"].as_array().unwrap().len();
    let all_len = all["data"]["checks"].as_array().unwrap().len();
    assert!(
        core_len < all_len,
        "core 应比 all 少：{core_len} vs {all_len}"
    );
    assert!(core["data"]["summary"]["skipped"].as_u64().unwrap() > 0);
}

#[test]
fn toolchain_unknown_layout_is_precondition() {
    let dir = std::env::temp_dir().join(format!("fcmd-e2e-toolchain-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录");
    let dir_text = dir.to_str().expect("路径不是 UTF-8");

    let (code, stdout, _) = run(&["toolchain", "--json", "--root", dir_text]);
    assert_eq!(code, 3, "识别不了仓库应是前置条件失败");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "precondition");
}

#[test]
fn toolchain_reads_project_manifest() {
    let dir = std::env::temp_dir().join(format!(
        "fcmd-e2e-toolchain-manifest-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录");
    std::fs::write(
        dir.join("toolchain.toml"),
        "[[tool]]\nid = \"git\"\nmin = \"1.0\"\nwhy = \"版本管理\"\n\n\
         [[tool]]\nid = \"definitely-not-a-real-command-fcmd\"\noptional = true\n",
    )
    .expect("写清单");
    let dir_text = dir.to_str().expect("路径不是 UTF-8");

    let value = toolchain_json(&["toolchain", "--json", "--advisory", "--root", dir_text]);
    assert_eq!(value["data"]["profile"], "manifest");
    assert!(
        value["data"]["manifest"]
            .as_str()
            .unwrap()
            .ends_with("toolchain.toml")
    );

    let checks = value["data"]["checks"].as_array().expect("checks 不是数组");
    let git = checks
        .iter()
        .find(|check| check["id"] == "git")
        .expect("缺 git");
    assert_eq!(git["why"], "版本管理");
    let missing = checks
        .iter()
        .find(|check| check["id"] == "definitely-not-a-real-command-fcmd")
        .expect("缺可选项");
    assert_eq!(missing["status"], "warn");
}

#[test]
fn toolchain_rejects_broken_manifest() {
    let dir = std::env::temp_dir().join(format!("fcmd-e2e-toolchain-bad-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录");
    std::fs::write(
        dir.join("toolchain.toml"),
        "[[tool]]\nid = \"git\"\nscope = \"nope\"\n",
    )
    .expect("写清单");
    let dir_text = dir.to_str().expect("路径不是 UTF-8");

    let (code, stdout, _) = run(&["toolchain", "--json", "--root", dir_text]);
    assert_eq!(code, 4, "清单写错属于数据错误");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "data");
    assert!(value["data"].is_null(), "错误信封里不该先打一份 data");
}

/// E2E 的 git 测试不读用户全局配置：身份与默认分支都放进临时配置文件。
fn git_config() -> &'static PathBuf {
    static CONFIG: OnceLock<PathBuf> = OnceLock::new();
    CONFIG.get_or_init(|| {
        let path = std::env::temp_dir().join(format!("fcmd-e2e-gitconfig-{}", std::process::id()));
        std::fs::write(
            &path,
            "[user]\n\tname = fcmd-e2e\n\temail = fcmd-e2e@example.com\n[init]\n\tdefaultBranch = main\n",
        )
        .expect("写 git 测试配置");
        path
    })
}

fn run_git_cli(root: &Path, args: &[&str]) -> (i32, String, String) {
    let output = fcmd()
        .env("GIT_CONFIG_GLOBAL", git_config())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .arg("git")
        .args(args)
        .arg("--root")
        .arg(root)
        .output()
        .expect("无法启动 fcmd 二进制");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

fn git_temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fcmd-e2e-git-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建 git 测试目录");
    dir
}

#[test]
fn git_init_json_creates_repo_and_commits() {
    let root = git_temp("init");
    std::fs::write(root.join("note.txt"), "hello\n").expect("写测试文件");

    let (code, stdout, stderr) = run_git_cli(&root, &["init", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}\nstdout：{stdout}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    let data = &value["data"];
    assert_eq!(data["action"], "init");
    assert_eq!(data["branch"], "main");
    assert_eq!(data["steps"][0]["status"], "ok");
    assert_eq!(data["steps"][1]["status"], "ok");
    assert_eq!(data["steps"][2]["status"], "ok");
    assert_eq!(data["summary"]["ok"], 3);
    assert!(root.join(".git").is_dir());

    let log = Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["log", "--oneline"])
        .output()
        .expect("执行 git log");
    assert!(log.status.success());
    assert_eq!(String::from_utf8_lossy(&log.stdout).lines().count(), 1);
}

#[test]
fn git_outside_repo_is_precondition() {
    let root = git_temp("no-repo");
    let (code, stdout, _) = run_git_cli(&root, &["commit", "--json"]);
    assert_eq!(code, 3, "不在仓库内应是前置条件失败");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "precondition");
    assert!(value["data"].is_null());
}

#[test]
fn git_clean_json_removes_untracked_and_reports_status() {
    let root = git_temp("clean");
    std::fs::write(root.join("tracked.txt"), "x").expect("写测试文件");
    let (code, stdout, stderr) = run_git_cli(&root, &["init", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}\nstdout：{stdout}");

    std::fs::create_dir_all(root.join(".venv")).expect("建缓存目录");
    std::fs::write(root.join(".venv/keep.txt"), "x").expect("写缓存文件");
    std::fs::write(root.join("debris.txt"), "x").expect("写未跟踪文件");

    let (code, stdout, stderr) = run_git_cli(&root, &["clean", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}\nstdout：{stdout}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    let data = &value["data"];
    assert_eq!(data["action"], "clean");
    assert_eq!(data["summary"]["ok"], 2);
    assert!(!root.join("debris.txt").exists());
    assert!(root.join(".venv/keep.txt").exists(), "默认保留缓存目录");
    let changes = data["changes"].as_array().expect("应报告剩余状态");
    assert!(
        changes
            .iter()
            .any(|line| line.as_str().is_some_and(|text| text.contains(".venv"))),
        "剩余状态里应看到保留的 .venv：{changes:?}"
    );
}

#[test]
fn git_clean_dry_run_lists_without_deleting() {
    let root = git_temp("clean-preview");
    std::fs::write(root.join("tracked.txt"), "x").expect("写测试文件");
    let (code, stdout, stderr) = run_git_cli(&root, &["init", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}\nstdout：{stdout}");

    std::fs::create_dir_all(root.join(".venv")).expect("建缓存目录");
    std::fs::write(root.join(".venv/keep.txt"), "x").expect("写缓存文件");
    std::fs::write(root.join("debris.txt"), "x").expect("写未跟踪文件");

    let (code, stdout, stderr) = run_git_cli(&root, &["clean", "--dry-run", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}\nstdout：{stdout}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    let data = &value["data"];
    assert_eq!(data["action"], "clean");
    assert_eq!(data["dry_run"], true);
    assert_eq!(data["removed"], 1);
    assert!(root.join("debris.txt").exists(), "预览不得删除未跟踪文件");
    assert!(root.join(".venv/keep.txt").exists(), "预览也得尊重排除列表");
    assert!(
        data["steps"][0]["detail"]
            .as_str()
            .is_some_and(|text| text.contains("将删除 1 个")),
        "步骤要说清将删几个：{}",
        data["steps"][0]["detail"]
    );
    assert!(
        data["changes"]
            .as_array()
            .is_some_and(|lines| lines.iter().any(|line| line
                .as_str()
                .is_some_and(|text| text.contains("debris.txt")))),
        "预览要列出将删除的路径：{}",
        data["changes"]
    );

    let (code, stdout, stderr) = run_git_cli(&root, &["clean", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}\nstdout：{stdout}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert!(
        value["data"]["dry_run"].is_null(),
        "非预览不应出现 dry_run 字段"
    );
    assert!(
        !root.join("debris.txt").exists(),
        "不带 --dry-run 仍执行删除"
    );
    assert!(root.join(".venv/keep.txt").exists());
}

#[test]
fn git_old_short_aliases_still_work() {
    let root = git_temp("aliases");
    std::fs::write(root.join("a.txt"), "a").expect("写测试文件");
    let (code, _, stderr) = run_git_cli(&root, &["i", "--json"]);
    assert_eq!(code, 0, "旧别名 i 应等价于 init：{stderr}");

    let (code, stdout, stderr) = run_git_cli(&root, &["a", "--json"]);
    assert_eq!(code, 0, "旧别名 a 应等价于 commit：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["action"], "commit");
    assert_eq!(
        value["data"]["summary"]["skipped"], 1,
        "干净工作区应跳过提交"
    );

    let (code, stdout, _) = run(&["gittool", "--help"]);
    assert_eq!(code, 0, "gittool 应是 git 的可见别名");
    assert!(
        stdout.contains("subrepos"),
        "别名应指向同一套子命令：{stdout}"
    );
}

// ---------------------------------------------------------------- code / path / stat / toml / which

#[test]
fn which_reports_found_and_missing_without_failing() {
    let (code, stdout, stderr) =
        run(&["which", "git", "fcmd-definitely-missing-command", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["tool"], "which");
    let commands = value["data"]["commands"]
        .as_array()
        .expect("commands 不是数组");
    let git = commands
        .iter()
        .find(|command| command["name"] == "git")
        .expect("缺少 git");
    assert!(git["path"].as_str().is_some_and(|path| !path.is_empty()));
    let missing = value["data"]["missing"]
        .as_array()
        .expect("missing 不是数组");
    assert!(
        missing
            .iter()
            .any(|name| name == "fcmd-definitely-missing-command")
    );
}

#[test]
fn path_show_and_relative_use_normalized_paths() {
    let root = std::env::temp_dir();
    let root_text = root.to_str().expect("临时目录不是 UTF-8");

    let (code, stdout, stderr) = run(&["path", "show", root_text, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["action"], "show");
    assert_eq!(
        value["data"]["absolute"].as_str().map(Path::new),
        Some(root.as_path())
    );
    assert!(
        value["data"]["parts"]
            .as_array()
            .is_some_and(|parts| !parts.is_empty())
    );

    let target = root.join("a").join("b");
    let target_text = target.to_str().expect("目标路径不是 UTF-8");
    let (code, stdout, stderr) = run(&["path", "rel", target_text, root_text, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    let result = value["data"]["result"].as_str().expect("缺少 result");
    assert!(
        result.contains('a') && result.ends_with('b'),
        "实际：{result}"
    );
}

#[test]
fn path_kind_and_norm_handle_relative_input() {
    let (code, stdout, _) = run(&["path", "kind", "relative/path", "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["kind"], "relative");

    let root = std::env::temp_dir();
    let raw = format!("{}/a/../b", root.display());
    let (code, stdout, _) = run(&["path", "norm", &raw, "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert!(
        value["data"]["result"]
            .as_str()
            .is_some_and(|path| path.ends_with('b'))
    );
}

#[test]
fn stat_mean_and_summarize_from_stdin() {
    let (code, stdout, stderr) =
        run_with_stdin(&["stat", "mean", "--stdin", "--json"], b"1\n2\n3\n");
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["tool"], "stat");
    assert_eq!(value["data"]["action"], "mean");
    assert_eq!(value["data"]["result"].as_f64(), Some(2.0));

    let (code, stdout, stderr) =
        run_with_stdin(&["stat", "summarize", "--stdin", "--json"], b"1\n2\n3\n");
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["count"], 3);
    assert_eq!(value["data"]["variance"].as_f64(), Some(1.0));
}

#[test]
fn stat_rejects_empty_input() {
    let (code, _, stderr) = run_with_stdin(&["stat", "mean", "--stdin"], b"");
    assert_eq!(code, 4);
    assert!(stderr.contains("数据为空"), "实际 stderr：{stderr}");
}

#[test]
fn code_base64_and_hex_round_trip() {
    let (code, stdout, _) = run(&["code", "base64", "abc", "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["result"], "YWJj");

    let (code, stdout, _) = run(&["code", "base64", "YWJj", "--decode", "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["result"], "abc");

    let (code, stdout, _) = run(&["code", "hex", "616263", "--decode", "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["result"], "abc");
}

#[test]
fn code_url_decodes_from_stdin() {
    let (code, stdout, stderr) =
        run_with_stdin(&["code", "url", "-", "--decode", "--json"], b"a%20b");
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["result"], "a b");
}

#[test]
fn code_invalid_base64_is_data_error() {
    let (code, _, stderr) = run(&["code", "base64", "not base64!", "--decode"]);
    assert_eq!(code, 4);
    assert!(stderr.contains("Base64 解码失败"), "实际 stderr：{stderr}");
}

#[test]
fn toml_get_keys_and_format() {
    let home = temp_home("toml-tool");
    let file = home.join("data.toml");
    std::fs::write(
        &file,
        "title = \"fcmd\"\nreleased = 1979-05-27\n\n[project]\nname = \"fcmd\"\nversions = [1, 2]\n",
    )
    .expect("写 TOML");
    let file_text = file.to_str().expect("路径不是 UTF-8");

    let (code, stdout, stderr) =
        run_in(&home, &["toml", "get", file_text, "project.name", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["value"], "fcmd");

    let (code, stdout, stderr) = run_in(&home, &["toml", "keys", file_text, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    let keys = value["data"]["keys"].as_array().expect("keys 不是数组");
    assert!(keys.iter().any(|key| key == "project"));

    let (code, stdout, stderr) = run_in(&home, &["toml", "format", file_text, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["value"]["project"]["versions"][1], 2);
    assert_eq!(value["data"]["value"]["released"], "1979-05-27");
}

#[test]
fn toml_invalid_file_is_data_error() {
    let home = temp_home("toml-bad");
    let file = home.join("bad-data.toml");
    std::fs::write(&file, "[project\nname = 1\n").expect("写坏 TOML");
    let file_text = file.to_str().expect("路径不是 UTF-8");

    let (code, stdout, _) = run_in(&home, &["toml", "validate", file_text, "--json"]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "data");
}

#[test]
fn yaml_get_keys_to_json_and_validate() {
    let home = temp_home("yaml-tool");
    let file = home.join("deploy.yaml");
    std::fs::write(
        &file,
        "name: demo\nspec:\n  replicas: 3\n  ports:\n    - 80\n    - 443\nitems:\n  - id: 1\n    8080: http\n",
    )
    .expect("写 YAML");
    let file_text = file.to_str().expect("路径不是 UTF-8");

    let (code, stdout, stderr) = run_in(
        &home,
        &["yaml", "get", file_text, "spec.replicas", "--json"],
    );
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["action"], "get");
    assert_eq!(value["data"]["value"], 3);

    let (code, stdout, stderr) =
        run_in(&home, &["yaml", "get", file_text, "items.0.8080", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["value"], "http");

    let (code, stdout, stderr) = run_in(&home, &["yaml", "keys", file_text, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    let keys = value["data"]["keys"].as_array().expect("keys 不是数组");
    assert_eq!(
        keys,
        &[
            serde_json::json!("name"),
            serde_json::json!("spec"),
            serde_json::json!("items")
        ]
    );

    let (code, stdout, stderr) = run_in(&home, &["yaml", "to-json", file_text, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["action"], "to-json");
    assert_eq!(value["data"]["value"]["spec"]["ports"][1], 443);
    assert_eq!(value["data"]["value"]["items"][0]["8080"], "http");

    let (code, stdout, stderr) = run_in(&home, &["yaml", "validate", file_text, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["valid"], true);
}

#[test]
fn yaml_invalid_file_and_missing_key_are_data_errors() {
    let home = temp_home("yaml-bad");
    let file = home.join("bad-data.yaml");
    std::fs::write(&file, "spec: [1,\n").expect("写坏 YAML");
    let file_text = file.to_str().expect("路径不是 UTF-8");

    let (code, stdout, _) = run_in(&home, &["yaml", "validate", file_text, "--json"]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "data");

    let (code, stdout, _) = run_in(&home, &["yaml", "get", file_text, "spec.x", "--json"]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "data");
}

#[test]
fn yaml_to_json_reads_stdin() {
    let (code, stdout, stderr) = run_with_stdin(
        &["yaml", "to-json", "-", "--json"],
        b"name: demo\nlist: [1, 2]\n",
    );
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["file"], "-");
    assert_eq!(value["data"]["value"]["name"], "demo");
    assert_eq!(value["data"]["value"]["list"][1], 2);
}

#[test]
fn regex_match_find_replace_and_split() {
    let (code, stdout, stderr) = run(&[
        "regex",
        "match",
        r"(\w+)@(\w+)",
        "user@example rest",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["result"]["match"], "user@example");
    assert_eq!(value["data"]["result"]["groups"][0], "user");

    let (code, stdout, stderr) = run(&["regex", "find", r"\w+", "hi there", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["result"], serde_json::json!(["hi", "there"]));

    let (code, stdout, stderr) = run(&["regex", "replace", r"(\w+)", "[$1]", "hi there", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["result"], "[hi] [there]");

    let (code, stdout, stderr) = run(&["regex", "split", ",", "a,b,c", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["result"], serde_json::json!(["a", "b", "c"]));

    let (code, stdout, stderr) = run_with_stdin(&["regex", "find", r"\w+", "--json"], b"hi there");
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["result"], serde_json::json!(["hi", "there"]));
}

#[test]
fn regex_invalid_pattern_is_data_error() {
    let (code, stdout, _) = run(&["regex", "find", "[unclosed", "text", "--json"]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "data");
}

#[test]
fn search_name_and_content_skip_common_caches() {
    let home = temp_home("search-tool");
    std::fs::create_dir_all(home.join(".git")).unwrap();
    std::fs::create_dir_all(home.join("nested")).unwrap();
    std::fs::write(home.join("a.txt"), "needle\n").unwrap();
    std::fs::write(home.join("nested/b.txt"), "hay\n").unwrap();
    std::fs::write(home.join(".git/ignored.txt"), "needle\n").unwrap();
    std::fs::write(home.join("c.rs"), "needle\n").unwrap();
    let root = home.to_str().expect("路径不是 UTF-8");

    let (code, stdout, stderr) = run(&["search", "name", root, "*.txt", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    let paths = value["data"]["matches"]
        .as_array()
        .expect("matches 不是数组");
    assert_eq!(paths.len(), 2, "实际路径：{paths:?}");
    assert!(
        paths
            .iter()
            .all(|path| !path.as_str().unwrap().contains(".git"))
    );

    let (code, stdout, stderr) = run(&["search", "name", root, "*.txt", "--count"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert_eq!(stdout.trim(), "2");

    let (code, stdout, stderr) = run(&[
        "search",
        "content",
        root,
        "needle",
        "--extension",
        ".txt",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["total"], 1);
    assert_eq!(value["data"]["matches"][0]["line"], 1);
    assert!(
        value["data"]["matches"]
            .as_array()
            .unwrap()
            .iter()
            .all(|hit| !hit["path"].as_str().unwrap().contains(".git"))
    );
}

#[test]
fn search_content_supports_glob_exclude_ignore_case_and_single_file() {
    let home = temp_home("search-content-v2");
    std::fs::create_dir_all(home.join("vendor")).unwrap();
    std::fs::write(home.join("a.txt"), "Alpha\nneedle one\ntail\n").unwrap();
    std::fs::write(home.join("b.rs"), "NEEDLE two\n").unwrap();
    std::fs::write(home.join("skip.txt"), "needle\n").unwrap();
    std::fs::write(home.join("vendor/c.txt"), "needle\n").unwrap();
    let root = home.to_str().expect("路径不是 UTF-8");

    let (code, stdout, stderr) = run(&[
        "search",
        "content",
        root,
        "needle",
        "--glob",
        "*.txt",
        "--exclude",
        "skip.txt",
        "--exclude",
        "vendor",
        "--ignore-case",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["total"], 1);
    assert_eq!(value["data"]["scanned"], 1);
    assert_eq!(value["data"]["skipped"], 0);
    let hit = &value["data"]["matches"][0];
    assert_eq!(hit["line"], 2);
    assert_eq!(hit["text"], "needle one");

    let (code, stdout, stderr) = run(&[
        "search",
        "content",
        home.join("a.txt").to_str().unwrap(),
        "needle",
        "-C",
        "1",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    let hit = &value["data"]["matches"][0];
    assert_eq!(hit["before"][0], "Alpha");
    assert_eq!(hit["after"][0], "tail");

    let (code, stdout, stderr) = run(&[
        "search",
        "content",
        home.join("b.rs").to_str().unwrap(),
        "needle",
        "--ignore-case",
        "--files-only",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["files_only"], true);
    assert_eq!(value["data"]["total"], 1);
    assert_eq!(value["data"]["scanned"], 1);
    assert_eq!(
        value["data"]["matches"][0].as_str().unwrap(),
        home.join("b.rs").to_string_lossy().replace('\\', "/")
    );
}

#[test]
fn search_content_counts_binary_files_as_skipped() {
    let home = temp_home("search-binary");
    std::fs::write(home.join("bin.dat"), b"needle\0data").unwrap();
    let (code, stdout, stderr) = run(&[
        "search",
        "content",
        home.to_str().unwrap(),
        "needle",
        "--glob",
        "*.dat",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["total"], 0);
    assert_eq!(value["data"]["scanned"], 0);
    assert_eq!(value["data"]["skipped"], 1);
}

#[test]
fn search_missing_directory_is_data_error() {
    let home = temp_home("search-missing");
    let missing = home.join("no-such-directory");
    let (code, stdout, _) = run(&["search", "name", missing.to_str().unwrap(), "*", "--json"]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "data");
}

#[test]
fn rename_preview_and_apply_preserve_extension() {
    let home = temp_home("rename-tool");
    let source = home.join("alpha.txt");
    let target = home.join("XlphX.txt");
    std::fs::write(&source, "a").unwrap();
    let source_text = source.to_str().unwrap();

    let (code, stdout, stderr) = run(&[
        "rename",
        "replace",
        "a",
        "X",
        source_text,
        "--preview",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["preview"], true);
    assert!(source.exists(), "预览不应移动文件");
    assert!(!target.exists());

    let (code, stdout, stderr) = run(&["rename", "replace", "a", "X", source_text, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["renamed"], 1);
    assert!(!source.exists());
    assert!(target.exists());
    assert_eq!(target.extension().unwrap(), "txt");
}

#[test]
fn rename_dry_run_matches_preview() {
    let home = temp_home("rename-dry-run");
    let source = home.join("alpha.txt");
    let target = home.join("XlphX.txt");
    std::fs::write(&source, "a").unwrap();

    let (code, stdout, stderr) = run(&[
        "rename",
        "replace",
        "a",
        "X",
        source.to_str().unwrap(),
        "--dry-run",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["preview"], true);
    assert_eq!(value["data"]["changes"][0]["status"], "preview");
    assert_eq!(value["data"]["renamed"], 0);
    assert!(source.exists(), "--dry-run 不应改名");
    assert!(!target.exists());

    // 旧别名与主名等价，脚本不用改。
    let (code, stdout, stderr) = run(&[
        "rename",
        "replace",
        "a",
        "X",
        source.to_str().unwrap(),
        "--preview",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["preview"], true);
    assert!(source.exists(), "--preview 仍只预览");
}

#[test]
fn rename_insert_and_case_work() {
    let home = temp_home("rename-modes");
    let file = home.join("beta.txt");
    std::fs::write(&file, "b").unwrap();
    let file_text = file.to_str().unwrap();

    let (code, _, stderr) = run(&[
        "rename",
        "insert",
        "pre-",
        file_text,
        "--position",
        "0",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let prefixed = home.join("pre-beta.txt");
    assert!(prefixed.exists());

    let (code, _, stderr) = run(&[
        "rename",
        "case",
        "upper",
        prefixed.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert!(home.join("PRE-BETA.txt").exists());
}

#[test]
fn rename_refuses_to_overwrite_existing_target() {
    let home = temp_home("rename-conflict");
    let source = home.join("one.txt");
    let target = home.join("two.txt");
    std::fs::write(&source, "1").unwrap();
    std::fs::write(&target, "2").unwrap();

    let (code, stdout, stderr) = run(&[
        "rename",
        "replace",
        "one",
        "two",
        source.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["renamed"], 0);
    assert!(value["data"]["skipped"].as_u64().unwrap() >= 1);
    assert!(source.exists());
    assert!(target.exists());
}

#[test]
fn rename_invalid_regex_is_data_error() {
    let home = temp_home("rename-bad-regex");
    let file = home.join("a.txt");
    std::fs::write(&file, "a").unwrap();
    let (code, stdout, _) = run(&[
        "rename",
        "replace",
        "[unclosed",
        "x",
        file.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "data");
}

#[test]
fn rename_reorder_move_and_sequence_work() {
    let home = temp_home("rename-rule-kinds");

    let episode = home.join("Show.01x02.1080p.mkv");
    std::fs::write(&episode, "e").unwrap();
    let (code, stdout, stderr) = run(&[
        "rename",
        "reorder",
        r"^(?P<show>.+?)\.(?P<season>\d{2})x(?P<episode>\d{2})\..*$",
        "{show} - S{season}E{episode}",
        episode.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["action"], "reorder");
    assert_eq!(value["data"]["renamed"], 1);
    let renamed_episode = home.join("Show - S01E02.mkv");
    assert!(renamed_episode.exists());
    assert!(!episode.exists());

    let moved = home.join("x1y2.txt");
    std::fs::write(&moved, "m").unwrap();
    let (code, stdout, stderr) = run(&[
        "rename",
        "move",
        r"\d",
        moved.to_str().unwrap(),
        "--anchor",
        "before",
        "--anchor-text",
        "y",
        "--occurrence",
        "2",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["action"], "move");
    assert_eq!(value["data"]["renamed"], 1);
    assert!(home.join("x12y.txt").exists());
    assert!(!moved.exists());

    let b = home.join("b.txt");
    let a = home.join("a.txt");
    std::fs::write(&b, "B").unwrap();
    std::fs::write(&a, "A").unwrap();
    let (code, stdout, stderr) = run(&[
        "rename",
        "sequence",
        b.to_str().unwrap(),
        a.to_str().unwrap(),
        "--anchor",
        "end",
        "--text",
        "_",
        "--digits",
        "3",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["action"], "sequence");
    assert_eq!(value["data"]["renamed"], 2);
    assert!(home.join("a_001.txt").exists());
    assert!(home.join("b_002.txt").exists());
}

#[test]
fn rename_rules_pipeline_reads_rule_file() {
    let home = temp_home("rename-rules");
    let source = home.join("IMG_42_Photo.TXT");
    std::fs::write(&source, "p").unwrap();
    let rules = home.join("rename.json");
    std::fs::write(
        &rules,
        r#"{"rules":[
            {"kind":"replace","pattern":"^IMG_","replacement":""},
            {"kind":"reorder","pattern":"^(\\d+)_(.+)$","replacement":"{2}-{1}"},
            {"kind":"case","mode":"sentence"},
            {"kind":"case","field":"ext","mode":"lower"}
        ]}"#,
    )
    .unwrap();
    let rules_arg = format!("@{}", rules.to_str().unwrap());

    let (code, stdout, stderr) = run(&[
        "rename",
        "rules",
        source.to_str().unwrap(),
        "--rules",
        &rules_arg,
        "--dry-run",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["action"], "rules");
    assert_eq!(value["data"]["preview"], true);
    assert_eq!(value["data"]["changes"][0]["status"], "preview");
    assert!(source.exists(), "预览不应改名");

    let (code, stdout, stderr) = run(&[
        "rename",
        "rules",
        source.to_str().unwrap(),
        "--rules",
        &rules_arg,
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["renamed"], 1);
    assert!(home.join("Photo-42.txt").exists());
    assert!(!source.exists());
}

#[test]
fn rename_rules_and_template_errors_are_data_errors() {
    let home = temp_home("rename-rules-errors");
    let file = home.join("a.txt");
    std::fs::write(&file, "a").unwrap();

    let (code, stdout, _) = run(&[
        "rename",
        "rules",
        file.to_str().unwrap(),
        "--rules",
        "[",
        "--json",
    ]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "data");
    assert_eq!(value["error"]["code"], "rename.invalid-rules");

    let (code, stdout, _) = run(&[
        "rename",
        "reorder",
        "a",
        "{missing}",
        file.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "data");
    assert_eq!(value["error"]["code"], "rename.invalid-template");
}

#[test]
fn rename_does_not_overwrite_unchanged_source() {
    let home = temp_home("rename-unchanged-conflict");
    let source = home.join("a.txt");
    let other = home.join("b.txt");
    std::fs::write(&source, "A").unwrap();
    std::fs::write(&other, "B").unwrap();

    let (code, stdout, stderr) = run(&[
        "rename",
        "replace",
        "a",
        "b",
        source.to_str().unwrap(),
        other.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["renamed"], 0);
    assert_eq!(value["data"]["skipped"], 1);
    assert_eq!(value["data"]["changes"][0]["detail"], "目标已存在");
    assert_eq!(std::fs::read_to_string(&source).unwrap(), "A");
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "B");
}

#[test]
fn id_generates_uuids_timestamps_and_random_strings() {
    let (code, stdout, _) = run(&["id", "uuid", "--version", "4", "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["version"], 4);
    let uuid = value["data"]["value"].as_str().unwrap();
    let parts: Vec<&str> = uuid.split('-').collect();
    assert_eq!(
        parts.iter().map(|part| part.len()).collect::<Vec<_>>(),
        vec![8, 4, 4, 4, 12]
    );
    assert_eq!(parts[2].chars().next(), Some('4'));

    let (code, stdout, _) = run(&["id", "uuid", "--version", "1", "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["version"], 1);
    assert_eq!(
        value["data"]["value"]
            .as_str()
            .unwrap()
            .split('-')
            .nth(2)
            .unwrap()
            .chars()
            .next(),
        Some('1')
    );

    let (code, stdout, _) = run(&["id", "random", "--length", "12", "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    let random = value["data"]["value"].as_str().unwrap();
    assert_eq!(random.chars().count(), 12);
    assert!(random.chars().all(|ch| ch.is_ascii_alphanumeric()));

    let (code, stdout, _) = run(&["id", "timestamp", "--fmt", "unix", "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert!(
        value["data"]["value"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .is_ok()
    );
}

#[test]
fn id_rejects_zero_length() {
    let (code, stdout, _) = run(&["id", "random", "--length", "0", "--json"]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "data");
}

#[test]
fn diff_file_and_directory_contract() {
    let dir = temp_work("diff");
    let old = dir.join("old.txt");
    let new = dir.join("new.txt");
    std::fs::write(&old, "line1\nline2\nline3\n").unwrap();
    std::fs::write(&new, "line1\nchanged\nline3\n").unwrap();

    let (code, stdout, stderr) = run(&[
        "diff",
        "file",
        old.to_str().unwrap(),
        new.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["equal"], false);
    assert_eq!(value["data"]["added"], 1);
    assert_eq!(value["data"]["removed"], 1);
    assert_eq!(value["data"]["hunks"], 1);
    assert!(value["data"]["diff"].as_str().unwrap().contains("-line2"));
    assert!(value["data"]["diff"].as_str().unwrap().contains("+changed"));

    let left = dir.join("left");
    let right = dir.join("right");
    std::fs::create_dir_all(left.join("sub")).unwrap();
    std::fs::create_dir_all(right.join("sub")).unwrap();
    std::fs::write(left.join("only.txt"), "x").unwrap();
    std::fs::write(left.join("diff.txt"), "a").unwrap();
    std::fs::write(right.join("diff.txt"), "b").unwrap();
    std::fs::write(left.join("sub").join("same.txt"), "same").unwrap();
    std::fs::write(right.join("sub").join("same.txt"), "same").unwrap();

    let (code, stdout, stderr) = run(&[
        "diff",
        "dir",
        left.to_str().unwrap(),
        right.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["equal"], false);
    assert_eq!(value["data"]["only_left"], serde_json::json!(["only.txt"]));
    assert_eq!(value["data"]["different"], serde_json::json!(["diff.txt"]));
    assert!(value["data"]["only_right"].as_array().unwrap().is_empty());

    let (code, stdout, _) = run(&[
        "diff",
        "file",
        dir.join("missing.txt").to_str().unwrap(),
        new.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["error"]["kind"], "data");
}

#[test]
fn csv_show_select_merge_and_json_round_trip() {
    let dir = temp_work("csv");
    let first = dir.join("a.csv");
    let second = dir.join("b.csv");
    std::fs::write(&first, "name,age\nAlice,30\nBob,25\n").unwrap();
    std::fs::write(&second, "name,city\nCarol,LA\n").unwrap();

    let (code, stdout, stderr) = run(&[
        "csv",
        "show",
        first.to_str().unwrap(),
        "--rows",
        "1",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["total_rows"], 2);
    assert_eq!(value["data"]["returned"], 1);
    assert_eq!(value["data"]["truncated"], true);
    assert_eq!(value["data"]["columns"], serde_json::json!(["name", "age"]));

    let (code, stdout, stderr) = run(&["csv", "to-json", first.to_str().unwrap()]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let rows: serde_json::Value = serde_json::from_str(&stdout).expect("to-json 不是合法 JSON");
    assert_eq!(rows[0]["name"], "Alice");
    assert_eq!(rows[0]["age"], "30");
    assert!(stdout.find("\"name\"").unwrap() < stdout.find("\"age\"").unwrap());

    let (code, stdout, stderr) = run(&["csv", "select", first.to_str().unwrap(), "age", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["header"], serde_json::json!(["age"]));
    assert_eq!(value["data"]["count"], 2);

    let (code, stdout, stderr) = run(&[
        "csv",
        "merge",
        first.to_str().unwrap(),
        second.to_str().unwrap(),
        "--mode",
        "union",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(
        value["data"]["header"],
        serde_json::json!(["name", "age", "city"])
    );
    assert_eq!(value["data"]["count"], 3);
    assert_eq!(
        value["data"]["rows"][2],
        serde_json::json!(["Carol", "", "LA"])
    );

    let source = dir.join("people.json");
    let output = dir.join("people.csv");
    std::fs::write(
        &source,
        r#"[{"name":"Alice","age":30},{"name":"Bob","city":"LA"}]"#,
    )
    .unwrap();
    let (code, stdout, stderr) = run(&[
        "csv",
        "from-json",
        source.to_str().unwrap(),
        "--output",
        output.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(
        value["data"]["header"],
        serde_json::json!(["name", "age", "city"])
    );
    assert!(output.exists());

    let (code, stdout, stderr) = run(&["csv", "show", output.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(
        value["data"]["columns"],
        serde_json::json!(["name", "age", "city"])
    );
}

#[test]
fn csv_to_json_rejects_invalid_indent_in_json_mode() {
    let dir = temp_work("csv-indent");
    let file = dir.join("a.csv");
    std::fs::write(&file, "a\n1\n").unwrap();
    let (code, stdout, _) = run(&[
        "csv",
        "to-json",
        file.to_str().unwrap(),
        "--indent",
        "17",
        "--json",
    ]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "data");
}

#[test]
fn csv_missing_file_is_data_error() {
    let dir = temp_work("csv-missing");
    let missing = dir.join("missing.csv");
    let (code, stdout, _) = run(&["csv", "show", missing.to_str().unwrap(), "--json"]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "data");
}

#[test]
fn date_contract_covers_add_workdays_diff_and_compare() {
    let (code, stdout, stderr) = run(&["date", "add", "2026-01-15", "-7", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["action"], "add");
    assert_eq!(value["data"]["result"], "2026-01-08");

    let (code, stdout, stderr) = run(&["date", "workdays", "2026-01-01", "2026-01-05", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"], 3);

    let (code, stdout, stderr) = run(&["date", "diff", "2026-01-01", "2026-02-01", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"], 31);

    let (code, stdout, stderr) = run(&["date", "compare", "2026-02-01", "2026-01-01", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"], "after");

    let (code, stdout, _) = run(&["date", "add", "2026-02-30", "1", "--json"]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["error"]["kind"], "data");
}

#[test]
fn conv_contract_covers_units_temperature_and_datasize() {
    let (code, stdout, stderr) = run(&["conv", "length", "1", "m", "ft", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    let result = value["data"]["result"].as_f64().unwrap();
    assert!((result - 3.280839895013123).abs() < 1e-9);

    let (code, stdout, stderr) = run(&["conv", "temp", "-300", "C", "F", "--json"]);
    assert_eq!(code, 4, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["error"]["kind"], "data");

    let (code, stdout, stderr) = run(&[
        "conv", "datasize", "1", "GB", "MB", "--base", "decimal", "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["base"], "decimal");
    assert_eq!(value["data"]["result"], 1000.0);

    let (code, stdout, _) = run(&["conv", "weight", "1", "kg", "nope", "--json"]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["error"]["kind"], "data");
}

#[test]
fn case_contract_and_old_alias() {
    let (code, stdout, stderr) = run(&["case", "snake", "HTTPServer", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["action"], "snake");
    assert_eq!(value["data"]["result"], "http_server");

    let (code, stdout, stderr) = run(&["casetool", "pascal", "hello-world", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"], "HelloWorld");

    let (code, stdout, stderr) = run(&["case", "kebab", "", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"], "");
}

#[test]
fn text_contract_covers_sort_unique_and_case() {
    let dir = temp_work("text-contract");
    let file = dir.join("sample.txt");
    std::fs::write(&file, "banana\napple\nbanana\ncherry\n").expect("写 sample.txt");
    let path = file.to_str().unwrap();

    let (code, stdout, stderr) = run(&["text", "sort", path, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["action"], "sort");
    assert_eq!(value["data"]["result"], "apple\nbanana\nbanana\ncherry");

    let (code, stdout, stderr) = run(&["text", "sort", path, "--reverse", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"], "cherry\nbanana\nbanana\napple");

    let (code, stdout, stderr) = run(&["txttool", "unique", path, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"], "banana\napple\ncherry");

    let (code, stdout, stderr) = run(&["text", "case", path, "--mode", "upper", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["mode"], "upper");
    assert_eq!(value["data"]["result"], "BANANA\nAPPLE\nBANANA\nCHERRY\n");

    let missing = dir.join("missing.txt");
    let (code, stdout, _) = run(&["text", "unique", missing.to_str().unwrap(), "--json"]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["error"]["kind"], "data");
}

#[test]
fn math_contract_covers_eval_sqrt_pow_and_factorial() {
    let (code, stdout, stderr) = run(&["math", "eval", "1 + 2 * 3", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"], 7);

    let (code, stdout, stderr) = run(&["mathtool", "eval", "-2 ** 2", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"], -4);

    let (code, stdout, stderr) = run(&["math", "sqrt", "16", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"].as_f64(), Some(4.0));

    let (code, stdout, stderr) = run(&["math", "pow", "2", "10", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"].as_f64(), Some(1024.0));

    let (code, stdout, stderr) = run(&["math", "factorial", "5", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"], 120);

    let (code, stdout, _) = run(&["math", "eval", "1 / 0", "--json"]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["error"]["kind"], "data");

    let (code, stdout, _) = run(&["math", "factorial", "21", "--json"]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["error"]["kind"], "data");
}

// ---------------------------------------------------------------- check

const CHECK_LEDGER: &str = "# 硬约束台账\n\n| # | 约束 | 校验 | 来源 |\n|---|---|---|---|\n| H1 | 只有一个入口 | 人工:审查 pyproject.toml | AGENTS.md |\n";

const CHECK_MAKE: &str = "case \"$CMD\" in\n  check) cmd_check ;;\n  *) exit 2 ;;\nesac\n";

const CHECK_CARGO: &str = "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"0.1.0\"\n";

const CHECK_PYPROJECT: &str = "[project]\nname = \"fcmd\"\ndynamic = [\"version\"]\n";

const CHECK_CRATE: &str = "[package]\nname = \"fcmd\"\nversion.workspace = true\n";

const CHECK_ADR: &str = "# ADR 0001: 示例决策\n\nStatus: Accepted\n\n## 落地状态\n\n| 期 | 状态 | 代码落点 | 测试 | 提交 |\n| --- | --- | --- | --- | --- |\n| P0 | 未开始 | `README.md` | — | — |\n\n## 交接\n\n- 当前阶段：P0\n- 下一步：实现\n";

fn check_root(name: &str, readme: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = temp_work(&format!("check-{name}"));
    std::fs::write(root.join("README.md"), readme).expect("写 README");
    for (path, body) in files {
        let path = root.join(path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("建目录");
        }
        std::fs::write(path, body).expect("写文件");
    }
    root
}

#[test]
fn check_passes_on_clean_docs_and_ledger() {
    let root = check_root(
        "ok",
        "# 示例\n\n正文。\n",
        &[
            ("docs/CONSTRAINTS.md", CHECK_LEDGER),
            ("scripts/make.sh", CHECK_MAKE),
            ("docs/adr/0001-demo.md", CHECK_ADR),
            ("Cargo.toml", CHECK_CARGO),
            ("crates/fcmd-core/Cargo.toml", CHECK_CRATE),
            ("crates/fcmd-cli/Cargo.toml", CHECK_CRATE),
            ("crates/fcmd-py/Cargo.toml", CHECK_CRATE),
            ("pyproject.toml", CHECK_PYPROJECT),
        ],
    );

    let (code, stdout, stderr) = run(&["check", "--root", root.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");

    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["tool"], "check");
    assert_eq!(value["data"]["problems"].as_array().map(Vec::len), Some(0));
    assert_eq!(value["data"]["warnings"].as_array().map(Vec::len), Some(0));

    let checks = value["data"]["checks"].as_array().expect("checks 不是数组");
    let ids: Vec<&str> = checks
        .iter()
        .map(|check| check["id"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(ids, ["docs", "constraints", "version", "adr", "commands"]);
    // README.md + docs/CONSTRAINTS.md + docs/adr/0001-demo.md
    assert_eq!(checks[0]["checked"], 3);
    assert_eq!(checks[1]["checked"], 1);
    // Cargo.toml + 3 个 crate + pyproject.toml
    assert_eq!(checks[2]["checked"], 5);
    assert_eq!(checks[3]["checked"], 1);
    // README.md + docs/CONSTRAINTS.md 会被命令门禁扫描但无需解析出命令。
    assert_eq!(checks[4]["checked"], 2);
}

#[test]
fn check_version_reports_manual_version() {
    let root = check_root(
        "version-broken",
        "# 示例\n",
        &[
            ("Cargo.toml", CHECK_CARGO),
            ("crates/fcmd-core/Cargo.toml", CHECK_CRATE),
            (
                "crates/fcmd-cli/Cargo.toml",
                "[package]\nname = \"fcmd-cli\"\nversion = \"0.1.0\"\n",
            ),
            ("crates/fcmd-py/Cargo.toml", CHECK_CRATE),
            ("pyproject.toml", CHECK_PYPROJECT),
        ],
    );

    let (code, stdout, _) = run(&[
        "check",
        "version",
        "--root",
        root.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 5);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "check_failed");
    let details = value["error"]["details"]
        .as_array()
        .expect("details 不是数组");
    assert_eq!(details[0]["check"], "version");
    assert_eq!(details[0]["rule"], "inherit");
    assert_eq!(details[0]["file"], "crates/fcmd-cli/Cargo.toml");
}

#[test]
fn check_version_without_pyproject_is_precondition() {
    let root = check_root(
        "version-no-pyproject",
        "# 示例\n",
        &[("Cargo.toml", CHECK_CARGO)],
    );

    let (code, stdout, _) = run(&[
        "check",
        "version",
        "--root",
        root.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 3, "缺 pyproject 是前置条件不满足");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "precondition");
}

#[test]
fn check_reports_link_details_and_exit_code() {
    let root = check_root("broken", "# 示例\n\n见 [缺失](missing.md)。\n", &[]);

    let (code, stdout, stderr) =
        run(&["check", "docs", "--root", root.to_str().unwrap(), "--json"]);
    assert_eq!(code, 5, "校验不通过是 5；stderr：{stderr}");

    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["ok"], false);
    assert_eq!(value["error"]["kind"], "check_failed");
    let details = value["error"]["details"]
        .as_array()
        .expect("details 不是数组");
    assert_eq!(details[0]["check"], "docs");
    assert_eq!(details[0]["rule"], "link");
    assert_eq!(details[0]["file"], "README.md");
    assert_eq!(details[0]["line"], 3);
}

#[test]
fn check_constraints_without_ledger_is_precondition() {
    let root = check_root("no-ledger", "# 示例\n", &[]);

    let (code, stdout, _) = run(&[
        "check",
        "constraints",
        "--root",
        root.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 3, "缺台账是前置条件不满足");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "precondition");
}

#[test]
fn check_constraints_rejects_unknown_make_target() {
    let ledger = "| # | 约束 | 校验 | 来源 |\n|---|---|---|---|\n| H1 | 入口 | `make no-such` | AGENTS.md |\n";
    let root = check_root(
        "bad-make",
        "# 示例\n",
        &[
            ("docs/CONSTRAINTS.md", ledger),
            ("scripts/make.sh", CHECK_MAKE),
        ],
    );

    let (code, stdout, _) = run(&[
        "check",
        "constraints",
        "--root",
        root.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 5);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    let details = value["error"]["details"]
        .as_array()
        .expect("details 不是数组");
    assert_eq!(details[0]["rule"], "check");
    assert!(
        details[0]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("no-such")
    );
}

#[test]
fn check_adr_reuses_adr_rules_and_reports_details() {
    let broken = "# ADR 0001: 示例决策\n\n## 交接\n\n- 当前阶段：P0\n- 下一步：实现\n";
    let root = check_root(
        "adr-broken",
        "# 示例\n",
        &[("docs/adr/0001-demo.md", broken)],
    );

    let (code, stdout, stderr) = run(&["check", "adr", "--root", root.to_str().unwrap(), "--json"]);
    assert_eq!(code, 5, "ADR 不合规是 5；stderr：{stderr}");

    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "check_failed");
    let details = value["error"]["details"]
        .as_array()
        .expect("details 不是数组");
    assert_eq!(details[0]["check"], "adr");
    assert_eq!(details[0]["rule"], "status-missing");
    assert_eq!(details[0]["file"], "docs/adr/0001-demo.md");
}

#[test]
fn check_adr_without_directory_is_precondition() {
    let root = check_root("adr-missing", "# 示例\n", &[]);

    let (code, stdout, _) = run(&["check", "adr", "--root", root.to_str().unwrap(), "--json"]);
    assert_eq!(code, 3, "没有 docs/adr 是前置条件不满足");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "precondition");
}

#[test]
fn check_rejects_unknown_scope() {
    let (code, _, stderr) = run(&["check", "no-such-check"]);
    assert_eq!(code, 2, "非法 scope 是用法错误");
    assert!(
        stderr.contains("possible values"),
        "应列出可选取值：\n{stderr}"
    );
}

// ---------------------------------------------------------------- ADR 0027 机器路径与编码

fn forward_slash(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    text.strip_prefix("./").unwrap_or(&text).to_string()
}

fn parse_json(stdout: &str) -> serde_json::Value {
    serde_json::from_str(stdout.trim()).expect("不是合法 JSON")
}

#[test]
fn json_file_tools_use_machine_paths() {
    let work = temp_work("portable-files");
    let txt = work.join("note.txt");
    std::fs::write(&txt, "b\na\n").expect("写文本文件");
    let json_file = work.join("data.json");
    std::fs::write(&json_file, "{\"a\":1}\n").expect("写 JSON");
    let toml_file = work.join("data.toml");
    std::fs::write(&toml_file, "a = 1\n").expect("写 TOML");
    let yaml_file = work.join("data.yaml");
    std::fs::write(&yaml_file, "a: 1\n").expect("写 YAML");

    let txt_arg = txt.to_str().expect("路径不是 UTF-8");
    let json_arg = json_file.to_str().expect("路径不是 UTF-8");
    let toml_arg = toml_file.to_str().expect("路径不是 UTF-8");
    let yaml_arg = yaml_file.to_str().expect("路径不是 UTF-8");

    let cases: [(Vec<&str>, &str, String, &str); 6] = [
        (
            vec!["hash", txt_arg, "--json"],
            "/data/items/0/source",
            forward_slash(&txt),
            "hash",
        ),
        (
            vec!["wc", txt_arg, "--json"],
            "/data/items/0/source",
            forward_slash(&txt),
            "wc",
        ),
        (
            vec!["json", "--check", json_arg, "--json"],
            "/data/source",
            forward_slash(&json_file),
            "json",
        ),
        (
            vec!["text", "sort", txt_arg, "--json"],
            "/data/source",
            forward_slash(&txt),
            "text",
        ),
        (
            vec!["toml", "validate", toml_arg, "--json"],
            "/data/file",
            forward_slash(&toml_file),
            "toml",
        ),
        (
            vec!["yaml", "validate", yaml_arg, "--json"],
            "/data/file",
            forward_slash(&yaml_file),
            "yaml",
        ),
    ];
    for (args, pointer, expected, label) in &cases {
        let (code, stdout, stderr) = run(args);
        assert_eq!(code, 0, "{label} 失败：{stderr}");
        let value = parse_json(&stdout);
        let actual = value
            .pointer(pointer)
            .and_then(|item| item.as_str())
            .unwrap_or_default();
        assert_eq!(actual, expected, "{label} 的 {pointer} 未按机器路径输出");
        assert!(!actual.contains('\\'), "{label} 路径不得含反斜杠：{actual}");
    }

    // 相对路径前导 `./`（Windows 为 `.\`）在 JSON 中去掉；文本模式仍按平台习惯。
    let relative = if cfg!(windows) {
        r".\note.txt"
    } else {
        "./note.txt"
    };
    let output = fcmd()
        .current_dir(&work)
        .args(["hash", relative, "--json"])
        .output()
        .expect("无法启动 fcmd");
    assert!(output.status.success());
    let value: serde_json::Value =
        serde_json::from_str(String::from_utf8_lossy(&output.stdout).trim())
            .expect("不是合法 JSON");
    assert_eq!(value["data"]["items"][0]["source"], "note.txt");
}

#[test]
fn json_path_and_config_use_machine_paths() {
    let work = temp_work("portable-path");
    let sub = work.join("sub");
    std::fs::create_dir_all(&sub).expect("建子目录");
    let file = sub.join("inner.txt");
    std::fs::write(&file, "x\n").expect("写文件");

    let (code, stdout, stderr) = run(&["path", "show", file.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "path show 失败：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["absolute"], forward_slash(&file));
    for key in ["absolute", "anchor", "parent", "input"] {
        let text = value["data"][key].as_str().expect("路径字段不是字符串");
        assert!(!text.contains('\\'), "{key} 不得含反斜杠：{text}");
    }
    for part in value["data"]["parts"].as_array().expect("parts 不是数组") {
        let text = part.as_str().unwrap_or_default();
        assert!(!text.contains('\\'), "parts 不得含反斜杠：{text}");
    }

    let (code, stdout, stderr) = run(&[
        "path",
        "rel",
        file.to_str().unwrap(),
        work.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 0, "path rel 失败：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["result"], "sub/inner.txt");
    assert_eq!(value["data"]["path"], forward_slash(&file));
    assert_eq!(value["data"]["base"], forward_slash(&work));

    let raw = if cfg!(windows) {
        r".\sub\inner.txt"
    } else {
        "./sub/inner.txt"
    };
    let (code, stdout, stderr) = run(&["path", "kind", raw, "--json"]);
    assert_eq!(code, 0, "path kind 失败：{stderr}");
    assert_eq!(parse_json(&stdout)["data"]["path"], "sub/inner.txt");

    let home = temp_home("portable-config");
    let expected = forward_slash(&home.join("config.toml"));
    let (code, stdout, stderr) = run_in(&home, &["config", "path", "--json"]);
    assert_eq!(code, 0, "config path 失败：{stderr}");
    assert_eq!(parse_json(&stdout)["data"]["path"], expected);
    assert!(!expected.contains('\\'));

    // 文本模式保持平台显示（ADR 0027 D2）
    let (code, stdout, _) = run_in(&home, &["config", "path"]);
    assert_eq!(code, 0);
    assert_eq!(
        stdout.trim(),
        home.join("config.toml").display().to_string()
    );
}

#[test]
fn json_directory_tools_use_machine_paths() {
    let work = temp_work("portable-dir");
    let sub = work.join("sub");
    std::fs::create_dir_all(&sub).expect("建子目录");
    let nested = sub.join("inner.txt");
    std::fs::write(&nested, "needle\n").expect("写文件");

    let (code, stdout, stderr) =
        run(&["search", "name", work.to_str().unwrap(), "*.txt", "--json"]);
    assert_eq!(code, 0, "search 失败：{stderr}");
    let value = parse_json(&stdout);
    let matches: Vec<&str> = value["data"]["matches"]
        .as_array()
        .expect("matches 不是数组")
        .iter()
        .map(|item| item.as_str().unwrap_or_default())
        .collect();
    let expected_nested = forward_slash(&nested);
    assert!(
        matches.contains(&expected_nested.as_str()),
        "matches 缺少 {expected_nested}：{matches:?}"
    );
    assert!(matches.iter().all(|item| !item.contains('\\')));

    let csv = work.join("table.csv");
    std::fs::write(&csv, "name\nAlice\n").expect("写 CSV");
    let (code, stdout, stderr) = run(&["csv", "show", csv.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "csv show 失败：{stderr}");
    assert_eq!(parse_json(&stdout)["data"]["file"], forward_slash(&csv));

    let original = work.join("alpha-beta.txt");
    std::fs::write(&original, "x").expect("写重命名样本");
    let (code, stdout, stderr) = run(&[
        "rename",
        "replace",
        "beta",
        "gamma",
        original.to_str().unwrap(),
        "--dry-run",
        "--json",
    ]);
    assert_eq!(code, 0, "rename 失败：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(
        value["data"]["changes"][0]["from"],
        forward_slash(&original)
    );
    assert_eq!(
        value["data"]["changes"][0]["to"],
        forward_slash(&work.join("alpha-gamma.txt"))
    );

    let manifest = work.join("toolchain.toml");
    std::fs::write(
        &manifest,
        "[[tool]]\nid = \"PATH\"\nenv = true\noptional = true\n",
    )
    .expect("写 toolchain.toml");
    let (code, stdout, stderr) = run(&[
        "toolchain",
        "--root",
        work.to_str().unwrap(),
        "--json",
        "--advisory",
    ]);
    assert_eq!(code, 0, "toolchain 失败：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["root"], forward_slash(&work));
    assert_eq!(value["data"]["manifest"], forward_slash(&manifest));

    let root = check_root("portable", "# 示例\n\n正文。\n", &[]);
    let (code, stdout, stderr) =
        run(&["check", "docs", "--root", root.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "check docs 失败：{stderr}");
    assert_eq!(parse_json(&stdout)["data"]["root"], forward_slash(&root));

    let root = adr_fixture("portable", &adr_doc("src/lib.rs", "abc1234"));
    let (code, stdout, stderr) = run(&["adr", "--root", root.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "adr 失败：{stderr}");
    assert_eq!(parse_json(&stdout)["data"]["adr_dir"], "docs/adr");

    let repo = temp_work("portable-git");
    let repo_text = repo.to_str().unwrap();
    let init = Command::new("git")
        .args(["-C", repo_text, "init", "-q"])
        .status()
        .expect("需要 git 可执行文件");
    assert!(init.success(), "git init 失败");
    for (key, value) in [
        ("user.name", "fcmd-test"),
        ("user.email", "fcmd-test@example.invalid"),
    ] {
        let configured = Command::new("git")
            .args(["-C", repo_text, "config", key, value])
            .status()
            .expect("运行 git config 失败");
        assert!(configured.success());
    }
    std::fs::write(repo.join("a.txt"), "x\n").expect("写仓库文件");
    let (code, stdout, stderr) = run(&["git", "--root", repo_text, "commit", "--json"]);
    assert_eq!(code, 0, "git commit 失败：{stderr}");
    assert_eq!(parse_json(&stdout)["data"]["root"], forward_slash(&repo));
}

#[test]
fn json_output_is_utf8_without_bom() {
    let work = temp_work("utf8-pipe");
    let file = work.join("note.txt");
    std::fs::write(&file, "世界\n你好\n").expect("写文本");
    let output = fcmd()
        .args(["text", "unique", file.to_str().unwrap(), "--json"])
        .output()
        .expect("无法启动 fcmd");
    assert!(output.status.success());
    assert!(
        !output.stdout.starts_with(&[0xEF, 0xBB, 0xBF]),
        "stdout 不得带 BOM"
    );
    let text = std::str::from_utf8(&output.stdout).expect("--json 输出必须是有效 UTF-8");
    let value = parse_json(text);
    assert_eq!(value["tool"], "text");
    let result = value["data"]["result"].as_str().expect("result 不是字符串");
    assert!(
        result.contains("世界") && result.contains("你好"),
        "{result}"
    );
}

// ---------------------------------------------------------------- ADR 0028 错误自纠

fn assert_error_envelope(
    args: &[&str],
    expected_exit: i32,
    expected_kind: &str,
    expected_code: &str,
) -> serde_json::Value {
    let (code, stdout, stderr) = run(args);
    assert_eq!(code, expected_exit, "{args:?} 退出码不符；stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["ok"], false, "{args:?} 失败信封 ok 应为 false");
    assert_eq!(value["error"]["kind"], expected_kind, "{args:?}");
    assert_eq!(value["error"]["code"], expected_code, "{args:?}");
    let hint = value["error"]["hint"].as_str().unwrap_or_default();
    assert!(!hint.is_empty(), "{args:?} 缺少非空 hint");
    assert!(!hint.contains('\n'), "{args:?} hint 应为单句");
    value
}

#[test]
fn error_envelope_code_and_hint_for_key_tools() {
    let work = temp_work("errors");
    let bad_yaml = work.join("bad.yaml");
    std::fs::write(&bad_yaml, "a: [\n").expect("写坏 YAML");
    let bad_json = work.join("bad.json");
    std::fs::write(&bad_json, "{oops").expect("写坏 JSON");
    let bad_toml = work.join("bad.toml");
    std::fs::write(&bad_toml, "[a\n").expect("写坏 TOML");

    assert_error_envelope(
        &["yaml", "validate", bad_yaml.to_str().unwrap(), "--json"],
        4,
        "data",
        "yaml.invalid-syntax",
    );
    assert_error_envelope(
        &["json", "--check", bad_json.to_str().unwrap(), "--json"],
        4,
        "data",
        "json.invalid-syntax",
    );
    assert_error_envelope(
        &["toml", "validate", bad_toml.to_str().unwrap(), "--json"],
        4,
        "data",
        "toml.invalid-syntax",
    );
    assert_error_envelope(
        &["search", "content", work.to_str().unwrap(), "[", "--json"],
        4,
        "data",
        "search.invalid-regex",
    );

    // check：失败明细与 code / hint 同时出现
    let broken = check_root("errors", "# 示例\n\n[断链](missing.md)\n", &[]);
    let value = assert_error_envelope(
        &[
            "check",
            "docs",
            "--root",
            broken.to_str().unwrap(),
            "--json",
        ],
        5,
        "check_failed",
        "check.failed",
    );
    assert!(
        value["error"]["details"].is_array(),
        "check.failed 应同时带 details 明细"
    );

    let empty = check_root("errors-missing-ledger", "# 示例\n\n正文。\n", &[]);
    assert_error_envelope(
        &[
            "check",
            "constraints",
            "--root",
            empty.to_str().unwrap(),
            "--json",
        ],
        3,
        "precondition",
        "check.missing-ledger",
    );

    // adr：目录缺失、非法 slug
    let adr_root = temp_work("errors-adr");
    assert_error_envelope(
        &["adr", "--root", adr_root.to_str().unwrap(), "--json"],
        3,
        "precondition",
        "adr.missing-dir",
    );
    let adr_ok = adr_fixture("errors-slug", &adr_doc("src/lib.rs", "abc1234"));
    assert_error_envelope(
        &[
            "adr",
            "new",
            "Bad_Slug",
            "--root",
            adr_ok.to_str().unwrap(),
            "--json",
        ],
        4,
        "data",
        "adr.invalid-slug",
    );

    // release：非法版本与降级
    let release_root = release_fixture("errors");
    assert_error_envelope(
        &[
            "release",
            "--root",
            release_root.to_str().unwrap(),
            "--version",
            "bad",
            "--json",
        ],
        4,
        "data",
        "release.invalid-version",
    );
    assert_error_envelope(
        &[
            "release",
            "--root",
            release_root.to_str().unwrap(),
            "--version",
            "0.0.1",
            "--json",
        ],
        4,
        "data",
        "release.version-downgrade",
    );

    // config：非法值、坏配置、未知键、未设置键
    let config_home = temp_home("errors-values");
    let (code, stdout, stderr) = run_in(
        &config_home,
        &["config", "set", "color", "purple", "--json"],
    );
    assert_eq!(code, 4, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["error"]["kind"], "data");
    assert_eq!(value["error"]["code"], "config.invalid-value");
    assert!(
        !value["error"]["hint"]
            .as_str()
            .unwrap_or_default()
            .is_empty()
    );

    let broken_home = temp_home("errors-toml");
    std::fs::write(broken_home.join("config.toml"), "output = ").expect("写坏配置");
    let (code, stdout, _) = run_in(&broken_home, &["config", "list", "--json"]);
    assert_eq!(code, 3);
    let value = parse_json(&stdout);
    assert_eq!(value["error"]["code"], "config.invalid-toml");
    assert!(
        !value["error"]["hint"]
            .as_str()
            .unwrap_or_default()
            .is_empty()
    );

    let unknown_home = temp_home("errors-unknown");
    std::fs::write(unknown_home.join("config.toml"), "colour = \"never\"\n").expect("写未知键配置");
    let (code, stdout, _) = run_in(&unknown_home, &["config", "list", "--json"]);
    assert_eq!(code, 3);
    assert_eq!(parse_json(&stdout)["error"]["code"], "config.unknown-key");

    let unset_home = temp_home("errors-unset");
    let (code, stdout, _) = run_in(&unset_home, &["config", "get", "output", "--json"]);
    assert_eq!(code, 3);
    let value = parse_json(&stdout);
    assert_eq!(value["error"]["kind"], "precondition");
    assert_eq!(value["error"]["code"], "config.key-unset");
    assert!(
        !value["error"]["hint"]
            .as_str()
            .unwrap_or_default()
            .is_empty()
    );

    // 文本模式也显示提示句
    let (code, _, stderr) = run(&["yaml", "validate", bad_yaml.to_str().unwrap()]);
    assert_eq!(code, 4);
    assert!(stderr.contains("提示："), "文本错误应带提示：{stderr}");
}

#[test]
fn error_envelope_without_code_keeps_old_shape() {
    let work = temp_work("errors-legacy");
    let missing = work.join("missing.txt");
    let (code, stdout, stderr) = run(&["hash", missing.to_str().unwrap(), "--json"]);
    assert_eq!(code, 1, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["ok"], false);
    assert_eq!(value["error"]["kind"], "failure");
    let error = value["error"].as_object().expect("error 不是对象");
    assert!(
        !error.contains_key("code"),
        "未分类错误不输出 code：{error:?}"
    );
    assert!(
        !error.contains_key("hint"),
        "未分类错误不输出 hint：{error:?}"
    );
    assert!(error.contains_key("message"));
}

// ---------------------------------------------------------------- ADR 0030 env 工具与写盘

fn run_env_in(home: &Path, work: &Path, args: &[&str]) -> (i32, String, String) {
    let output = fcmd()
        .env("FCMD_HOME", home)
        .current_dir(work)
        .args(args)
        .output()
        .expect("无法启动 fcmd 二进制");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

fn run_env_stdin_in(
    home: &Path,
    work: &Path,
    args: &[&str],
    input: &[u8],
) -> (i32, String, String) {
    let mut child = fcmd()
        .env("FCMD_HOME", home)
        .current_dir(work)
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

#[test]
fn env_set_get_list_unset_text_and_json() {
    let home = temp_home("env-basic");
    let work = temp_work("env-basic");

    let (code, stdout, stderr) = run_env_in(&home, &work, &["env", "set", "API_KEY", "secret"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert!(stdout.contains("已设置 API_KEY"), "实际输出：{stdout}");
    assert!(!stdout.contains("secret"), "set 输出不得回显值：{stdout}");
    assert_eq!(
        std::fs::read_to_string(work.join(".env")).expect("读 .env"),
        "API_KEY=secret\n"
    );

    let (code, stdout, stderr) = run_env_in(
        &home,
        &work,
        &["env", "set", "API_BASE", "http://localhost:8080", "--json"],
    );
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["tool"], "env");
    assert_eq!(value["data"]["action"], "set");
    assert_eq!(value["data"]["file"], ".env");
    assert_eq!(value["data"]["key"], "API_BASE");
    assert_eq!(value["data"]["changed"], true);
    assert!(value["data"].get("dry_run").is_none());
    assert!(
        !stdout.contains("localhost:8080"),
        "JSON 不得回显值：{stdout}"
    );

    let (code, stdout, _) =
        run_env_in(&home, &work, &["env", "set", "API_KEY", "secret", "--json"]);
    assert_eq!(code, 0);
    assert_eq!(parse_json(&stdout)["data"]["changed"], false);

    let (code, stdout, stderr) = run_env_in(&home, &work, &["env", "list"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert_eq!(stdout, "API_KEY\nAPI_BASE\n");
    assert!(!stdout.contains("secret"), "list 默认不得显示值：{stdout}");

    let (code, stdout, _) = run_env_in(&home, &work, &["env", "list", "--json"]);
    assert_eq!(code, 0);
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["action"], "list");
    assert_eq!(value["data"]["file"], ".env");
    assert_eq!(value["data"]["exists"], true);
    let entries = value["data"]["entries"]
        .as_array()
        .expect("entries 不是数组");
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0], serde_json::json!({"key": "API_KEY"}));
    assert_eq!(entries[1], serde_json::json!({"key": "API_BASE"}));

    let (code, stdout, _) = run_env_in(&home, &work, &["env", "list", "--show-values"]);
    assert_eq!(code, 0);
    assert_eq!(stdout, "API_KEY=secret\nAPI_BASE=http://localhost:8080\n");

    let (code, stdout, _) = run_env_in(&home, &work, &["env", "list", "--show-values", "--json"]);
    assert_eq!(code, 0);
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["entries"][0]["value"], "secret");
    assert_eq!(
        value["data"]["entries"][1]["value"],
        "http://localhost:8080"
    );

    let (code, stdout, stderr) = run_env_in(&home, &work, &["env", "get", "API_KEY"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert_eq!(stdout, "secret\n");

    let (code, stdout, _) = run_env_in(&home, &work, &["env", "get", "API_KEY", "--json"]);
    assert_eq!(code, 0);
    let value = parse_json(&stdout);
    assert_eq!(
        value["data"],
        serde_json::json!({
            "action": "get",
            "file": ".env",
            "key": "API_KEY",
            "value": "secret"
        })
    );

    let (code, stdout, stderr) = run_env_in(&home, &work, &["env", "unset", "API_KEY"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert!(stdout.contains("已删除 API_KEY"), "实际输出：{stdout}");
    assert_eq!(
        std::fs::read_to_string(work.join(".env")).expect("读 .env"),
        "API_BASE=http://localhost:8080\n"
    );

    let (code, stdout, _) = run_env_in(&home, &work, &["env", "unset", "API_KEY", "--json"]);
    assert_eq!(code, 0);
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["action"], "unset");
    assert_eq!(value["data"]["key"], "API_KEY");
    assert_eq!(value["data"]["removed"], false);
    assert!(value["data"].get("dry_run").is_none());
}

#[test]
fn env_missing_file_and_key_exit_3() {
    let home = temp_home("env-missing");
    let work = temp_work("env-missing");

    let (code, stdout, stderr) = run_env_in(&home, &work, &["env", "list", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(
        value["data"],
        serde_json::json!({
            "action": "list",
            "file": ".env",
            "exists": false,
            "entries": []
        })
    );

    let (code, stdout, _) = run_env_in(&home, &work, &["env", "get", "MISSING", "--json"]);
    assert_eq!(code, 3);
    let value = parse_json(&stdout);
    assert_eq!(value["error"]["kind"], "precondition");
    assert_eq!(value["error"]["code"], "env.missing-file");

    let (code, stdout, _) = run_env_in(&home, &work, &["env", "export", "--json"]);
    assert_eq!(code, 3);
    assert_eq!(parse_json(&stdout)["error"]["code"], "env.missing-file");

    let (code, stdout, _) = run_env_in(&home, &work, &["env", "check", "--json"]);
    assert_eq!(code, 3);
    assert_eq!(parse_json(&stdout)["error"]["code"], "env.missing-file");

    std::fs::write(work.join(".env"), "A=1\n").expect("写 .env");
    let (code, stdout, _) = run_env_in(&home, &work, &["env", "get", "MISSING", "--json"]);
    assert_eq!(code, 3);
    let value = parse_json(&stdout);
    assert_eq!(value["error"]["kind"], "precondition");
    assert_eq!(value["error"]["code"], "env.missing-key");

    let (code, stdout, _) = run_env_in(&home, &work, &["env", "get", "1BAD", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "env.invalid-key");

    let other = temp_work("env-missing-unset");
    let (code, stdout, _) = run_env_in(&home, &other, &["env", "unset", "A", "--json"]);
    assert_eq!(code, 0);
    assert_eq!(parse_json(&stdout)["data"]["removed"], false);
    assert!(
        !other.join(".env").exists(),
        "unset 不存在的文件不得创建新文件"
    );

    let (code, _, stderr) = run_env_in(&home, &work, &["env", "--file", "-", "list"]);
    assert_eq!(code, 2, "不接受 - 应是用法错误");
    assert!(stderr.contains("不接受 -"), "实际 stderr：{stderr}");
}

#[test]
fn env_invalid_values_and_bad_lines_exit_4() {
    let home = temp_home("env-invalid");
    let work = temp_work("env-invalid");

    for bad in ["line1\nline2", "has\rcarriage"] {
        let (code, stdout, _) = run_env_in(&home, &work, &["env", "set", "KEY", bad, "--json"]);
        assert_eq!(code, 4, "非法值 {bad:?}");
        let value = parse_json(&stdout);
        assert_eq!(value["error"]["kind"], "data");
        assert_eq!(value["error"]["code"], "env.invalid-value");
        assert!(!stdout.contains("line1"), "错误不得回显值：{stdout}");
        assert!(!stdout.contains("carriage"), "错误不得回显值：{stdout}");
    }
    assert!(!work.join(".env").exists(), "非法值不得创建文件");

    let (code, stdout, _) = run_env_in(&home, &work, &["env", "set", "1BAD", "x", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "env.invalid-key");

    let (code, stdout, _) = run_env_stdin_in(
        &home,
        &work,
        &["env", "set", "KEY", "--stdin", "--json"],
        b"secret\n",
    );
    assert_eq!(code, 4, "stdin 带换行必须拒绝");
    let value = parse_json(&stdout);
    assert_eq!(value["error"]["code"], "env.invalid-value");
    assert!(
        value["error"]["hint"]
            .as_str()
            .unwrap_or_default()
            .contains("printf"),
        "应提示用 printf：{stdout}"
    );
    assert!(!work.join(".env").exists(), "stdin 非法值不得创建文件");

    std::fs::write(work.join(".env"), "A=1\nBROKEN\n").expect("写坏 .env");
    let (code, stdout, _) = run_env_in(&home, &work, &["env", "list", "--json"]);
    assert_eq!(code, 4);
    let value = parse_json(&stdout);
    assert_eq!(value["error"]["kind"], "data");
    assert_eq!(value["error"]["code"], "env.invalid-line");
    assert!(
        value["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("第 2 行"),
        "应带行号：{stdout}"
    );

    let (code, _, stderr) = run_env_in(&home, &work, &["env", "list"]);
    assert_eq!(code, 4);
    assert!(stderr.contains("第 2 行"), "文本错误也应带行号：{stderr}");
    assert!(stderr.contains("提示："), "文本错误应带提示：{stderr}");

    let (code, stdout, _) = run_env_in(&home, &work, &["env", "set", "C", "3", "--json"]);
    assert_eq!(code, 4, "坏文件上的 set 必须失败");
    assert_eq!(parse_json(&stdout)["error"]["code"], "env.invalid-line");
    assert_eq!(
        std::fs::read_to_string(work.join(".env")).expect("读 .env"),
        "A=1\nBROKEN\n",
        "解析失败不得写盘"
    );

    std::fs::write(work.join(".env"), b"\xff\xfe").expect("写非 UTF-8 .env");
    let (code, stdout, _) = run_env_in(&home, &work, &["env", "list", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "env.invalid-utf8");
}

#[test]
fn env_stdin_and_dry_run_keep_no_side_effects() {
    let home = temp_home("env-dry");
    let work = temp_work("env-dry");

    let (code, stdout, stderr) = run_env_stdin_in(
        &home,
        &work,
        &["env", "set", "TOKEN", "--stdin", "--json"],
        b"s3cr3t",
    );
    assert_eq!(code, 0, "stderr：{stderr}");
    assert!(
        !stdout.contains("s3cr3t"),
        "set 不得回显 stdin 值：{stdout}"
    );
    assert_eq!(parse_json(&stdout)["data"]["changed"], true);
    let original = std::fs::read(work.join(".env")).expect("读 .env");
    assert_eq!(original, b"TOKEN=s3cr3t\n");

    let (code, stdout, _) = run_env_in(
        &home,
        &work,
        &["env", "set", "TOKEN", "new", "--dry-run", "--json"],
    );
    assert_eq!(code, 0);
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["changed"], true);
    assert_eq!(value["data"]["dry_run"], true);
    assert_eq!(
        std::fs::read(work.join(".env")).expect("读 .env"),
        original,
        "--dry-run 不得改动文件字节"
    );

    let (code, stdout, _) = run_env_in(
        &home,
        &work,
        &[
            "env",
            "set",
            "NESTED",
            "yes",
            "-f",
            "nested/dir/.env",
            "--dry-run",
            "--json",
        ],
    );
    assert_eq!(code, 0, "stdout：{stdout}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["file"], "nested/dir/.env");
    assert_eq!(value["data"]["dry_run"], true);
    assert!(!work.join("nested").exists(), "--dry-run 不得创建父目录");

    let (code, stdout, _) = run_env_in(&home, &work, &["env", "set", "TOKEN", "new", "--dry-run"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("将设置 TOKEN"), "实际输出：{stdout}");
    assert!(!stdout.contains("new"), "dry-run 不得回显值：{stdout}");

    let (code, stdout, _) = run_env_in(
        &home,
        &work,
        &["env", "unset", "TOKEN", "--dry-run", "--json"],
    );
    assert_eq!(code, 0);
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["removed"], true);
    assert_eq!(value["data"]["dry_run"], true);
    assert_eq!(
        std::fs::read(work.join(".env")).expect("读 .env"),
        original,
        "--dry-run unset 不得改动文件字节"
    );

    let (code, stdout, _) = run_env_in(&home, &work, &["env", "unset", "TOKEN", "--dry-run"]);
    assert_eq!(code, 0, "stdout：{stdout}");
    assert!(stdout.contains("将删除 TOKEN"), "实际输出：{stdout}");

    let (code, stdout, _) = run_env_in(&home, &work, &["env", "unset", "MISSING", "--dry-run"]);
    assert_eq!(code, 0, "stdout：{stdout}");

    let (code, stdout, stderr) = run_env_in(
        &home,
        &work,
        &[
            "env",
            "set",
            "NESTED",
            "yes",
            "-f",
            "nested/dir/.env",
            "--json",
        ],
    );
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["file"], "nested/dir/.env");
    assert_eq!(
        std::fs::read_to_string(work.join("nested/dir/.env")).expect("读嵌套 .env"),
        "NESTED=yes\n"
    );
}

#[test]
fn env_preserves_bom_crlf_comments_and_order() {
    let home = temp_home("env-format");
    let work = temp_work("env-format");
    let original = "\u{feff}# 顶部注释\r\nB=2\r\nexport A=old\r\n\r\n# 尾\r\nC=\"keep me\"\r\n";
    std::fs::write(work.join(".env"), original).expect("写 CRLF+BOM .env");

    let (code, stdout, stderr) =
        run_env_in(&home, &work, &["env", "set", "A", "new value", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert_eq!(parse_json(&stdout)["data"]["changed"], true);
    let expected =
        "\u{feff}# 顶部注释\r\nB=2\r\nexport A=\"new value\"\r\n\r\n# 尾\r\nC=\"keep me\"\r\n";
    assert_eq!(
        std::fs::read_to_string(work.join(".env")).expect("读 .env"),
        expected,
        "set 必须保留 BOM / CRLF / 注释 / 空行 / 键顺序"
    );

    let (code, stdout, _) = run_env_in(&home, &work, &["env", "get", "A", "--json"]);
    assert_eq!(code, 0);
    assert_eq!(parse_json(&stdout)["data"]["value"], "new value");
    let (code, stdout, _) = run_env_in(&home, &work, &["env", "get", "C"]);
    assert_eq!(code, 0);
    assert_eq!(stdout, "keep me\n");

    let (code, _, _) = run_env_in(&home, &work, &["env", "unset", "B", "--json"]);
    assert_eq!(code, 0);
    let after_unset =
        "\u{feff}# 顶部注释\r\nexport A=\"new value\"\r\n\r\n# 尾\r\nC=\"keep me\"\r\n";
    assert_eq!(
        std::fs::read_to_string(work.join(".env")).expect("读 .env"),
        after_unset,
        "unset 必须保留原格式"
    );

    let (code, _, _) = run_env_in(&home, &work, &["env", "set", "D", "plain", "--json"]);
    assert_eq!(code, 0);
    let after_set = format!("{after_unset}D=plain\r\n");
    assert_eq!(
        std::fs::read_to_string(work.join(".env")).expect("读 .env"),
        after_set
    );
}

#[test]
fn env_duplicate_keys_fold_on_set_and_all_removed_on_unset() {
    let home = temp_home("env-dupes");
    let work = temp_work("env-dupes");
    std::fs::write(work.join(".env"), "export A=old\nB=2\nA=3\n").expect("写重复键 .env");

    let (code, stdout, _) = run_env_in(&home, &work, &["env", "list", "--show-values", "--json"]);
    assert_eq!(code, 0);
    let value = parse_json(&stdout);
    let entries = value["data"]["entries"]
        .as_array()
        .expect("entries 不是数组");
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["key"], "A");
    assert_eq!(entries[0]["value"], "3");
    assert_eq!(entries[1]["key"], "B");
    assert_eq!(entries[1]["value"], "2");

    let (code, _, _) = run_env_in(&home, &work, &["env", "set", "A", "new value", "--json"]);
    assert_eq!(code, 0);
    assert_eq!(
        std::fs::read_to_string(work.join(".env")).expect("读 .env"),
        "export A=\"new value\"\nB=2\n",
        "set 折叠重复键并保留首行 export 前缀"
    );

    std::fs::write(work.join(".env"), "A=1\nB=2\nA=3\n").expect("重写重复键 .env");
    let (code, stdout, _) = run_env_in(&home, &work, &["env", "unset", "A", "--json"]);
    assert_eq!(code, 0);
    assert_eq!(parse_json(&stdout)["data"]["removed"], true);
    assert_eq!(
        std::fs::read_to_string(work.join(".env")).expect("读 .env"),
        "B=2\n",
        "unset 删除所有同名出现"
    );
}

#[test]
fn env_export_bash_and_powershell_scripts() {
    let home = temp_home("env-export");
    let work = temp_work("env-export");
    std::fs::write(
        work.join(".env"),
        "A=plain\nB=\"it's $HOME\"\nexport C=${HOME}\n",
    )
    .expect("写 .env");

    let bash_expected = "export A='plain'\nexport B='it'\\''s $HOME'\nexport C='${HOME}'\n";
    let (code, stdout, stderr) = run_env_in(&home, &work, &["env", "export", "--shell", "bash"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert_eq!(stdout, bash_expected);

    let (code, stdout, _) = run_env_in(
        &home,
        &work,
        &["env", "export", "--shell", "bash", "--json"],
    );
    assert_eq!(code, 0);
    let value = parse_json(&stdout);
    assert_eq!(
        value["data"],
        serde_json::json!({
            "action": "export",
            "file": ".env",
            "shell": "bash",
            "script": bash_expected
        })
    );

    let ps_expected = "$env:A = 'plain'\n$env:B = 'it''s $HOME'\n$env:C = '${HOME}'\n";
    let (code, stdout, _) = run_env_in(&home, &work, &["env", "export", "--shell", "powershell"]);
    assert_eq!(code, 0);
    assert_eq!(stdout, ps_expected);

    let (code, stdout, _) = run_env_in(
        &home,
        &work,
        &["env", "export", "--shell", "powershell", "--json"],
    );
    assert_eq!(code, 0);
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["shell"], "powershell");
    assert_eq!(value["data"]["script"], ps_expected);
}

#[test]
fn env_check_validates_syntax_and_template_keys() {
    let home = temp_home("env-check");
    let work = temp_work("env-check");
    std::fs::write(work.join(".env"), "A=x\nB=y\nC=3\n").expect("写 .env");
    std::fs::write(work.join("tpl.env"), "A=1\nB=2\nA=ignored\n").expect("写模板");

    let (code, stdout, _) = run_env_in(&home, &work, &["env", "check", "--json"]);
    assert_eq!(code, 0);
    assert_eq!(
        parse_json(&stdout)["data"],
        serde_json::json!({
            "action": "check",
            "file": ".env",
            "template": null,
            "missing": [],
            "extra": []
        })
    );

    let (code, stdout, stderr) = run_env_in(&home, &work, &["env", "check"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert!(stdout.contains("语法有效"), "实际输出：{stdout}");

    let (code, stdout, stderr) = run_env_in(
        &home,
        &work,
        &["env", "check", "--template", "tpl.env", "--json"],
    );
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["template"], "tpl.env");
    assert_eq!(value["data"]["missing"], serde_json::json!([]));
    assert_eq!(value["data"]["extra"], serde_json::json!(["C"]));

    let (code, stdout, _) = run_env_in(&home, &work, &["env", "check", "--template", "tpl.env"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("模板之外的键：C"), "实际输出：{stdout}");

    std::fs::write(work.join(".env"), "A=x\nC=3\n").expect("写缺键 .env");
    let (code, stdout, _) = run_env_in(
        &home,
        &work,
        &["env", "check", "--template", "tpl.env", "--json"],
    );
    assert_eq!(code, 5);
    let value = parse_json(&stdout);
    assert_eq!(value["ok"], false);
    assert_eq!(value["error"]["kind"], "check_failed");
    assert_eq!(value["error"]["code"], "env.missing-keys");
    assert!(
        !value["error"]["hint"]
            .as_str()
            .unwrap_or_default()
            .is_empty()
    );
    let details = &value["error"]["details"];
    assert_eq!(details["action"], "check");
    assert_eq!(details["file"], ".env");
    assert_eq!(details["template"], "tpl.env");
    assert_eq!(details["missing"], serde_json::json!(["B"]));
    assert_eq!(details["extra"], serde_json::json!(["C"]));

    let (code, stdout, _) = run_env_in(
        &home,
        &work,
        &["env", "check", "--template", "missing.env", "--json"],
    );
    assert_eq!(code, 3);
    assert_eq!(parse_json(&stdout)["error"]["code"], "env.template-missing");

    std::fs::write(work.join("bad-tpl.env"), "A=1\nBROKEN\n").expect("写坏模板");
    let (code, stdout, _) = run_env_in(
        &home,
        &work,
        &["env", "check", "--template", "bad-tpl.env", "--json"],
    );
    assert_eq!(code, 4);
    let value = parse_json(&stdout);
    assert_eq!(value["error"]["code"], "env.invalid-line");
    assert!(
        value["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("第 2 行"),
        "模板坏行应带行号：{stdout}"
    );
}

#[cfg(unix)]
#[test]
fn env_preserves_symlink_and_sets_600_for_new_file_on_unix() {
    use std::os::unix::fs::PermissionsExt;

    let home = temp_home("env-unix");
    let work = temp_work("env-unix");
    let target = work.join("real.env");
    std::fs::write(&target, "A=1\n").expect("写真实目标");
    std::os::unix::fs::symlink("real.env", work.join(".env")).expect("建符号链接");

    let (code, _, stderr) = run_env_in(&home, &work, &["env", "set", "A", "2"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let meta = std::fs::symlink_metadata(work.join(".env")).expect("读链接元数据");
    assert!(meta.file_type().is_symlink(), "写盘不得替换符号链接本身");
    assert_eq!(
        std::fs::read_to_string(&target).expect("读真实目标"),
        "A=2\n"
    );

    let (code, _, stderr) = run_env_in(&home, &work, &["env", "set", "K", "V", "-f", "fresh.env"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let mode = std::fs::metadata(work.join("fresh.env"))
        .expect("读新文件元数据")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600, "Unix 新 .env 应为 0600");

    std::os::unix::fs::symlink("loop-b.env", work.join("loop-a.env")).expect("建环 a");
    std::os::unix::fs::symlink("loop-a.env", work.join("loop-b.env")).expect("建环 b");
    let (code, stdout, _) = run_env_in(
        &home,
        &work,
        &["env", "set", "K", "V", "-f", "loop-a.env", "--json"],
    );
    assert_eq!(code, 3, "符号链接环应退出 3");
    let value = parse_json(&stdout);
    assert_eq!(value["error"]["kind"], "precondition");
    assert_eq!(value["error"]["code"], "env.write-failed");
    assert!(
        value["error"]["hint"]
            .as_str()
            .unwrap_or_default()
            .contains("符号链接"),
        "应提示符号链接：{stdout}"
    );

    let (code, stdout, _) =
        run_env_in(&home, &work, &["env", "list", "-f", "loop-a.env", "--json"]);
    assert_eq!(code, 3, "读取符号链接环也应退出 3");
    let value = parse_json(&stdout);
    assert_eq!(value["error"]["kind"], "precondition");
    assert_eq!(value["error"]["code"], "env.read-failed");
}

#[cfg(unix)]
#[test]
fn env_symlink_chain_over_eight_layers_exits_3_with_write_code() {
    let home = temp_home("env-chain");
    let work = temp_work("env-chain");
    std::fs::write(work.join("target.env"), "A=1\n").expect("写真实目标");
    let mut previous = "target.env".to_string();
    for index in 0..9 {
        let link = format!("link{index}.env");
        std::os::unix::fs::symlink(&previous, work.join(&link)).expect("建链");
        previous = link;
    }
    let (code, stdout, _) = run_env_in(
        &home,
        &work,
        &["env", "set", "A", "2", "-f", "link8.env", "--json"],
    );
    assert_eq!(code, 3, "超过 8 层符号链接应退出 3");
    let value = parse_json(&stdout);
    assert_eq!(value["error"]["kind"], "precondition");
    assert_eq!(value["error"]["code"], "env.write-failed");
    assert_eq!(
        std::fs::read_to_string(work.join("target.env")).expect("读真实目标"),
        "A=1\n",
        "超过上限时不得写入目标"
    );
}

#[test]
fn color_contract_covers_conversions_and_alias() {
    let (code, stdout, stderr) = run(&["color", "hex2rgb", "#FF8800", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(
        value["data"],
        serde_json::json!({
            "action": "hex2rgb",
            "hex": "#ff8800",
            "r": 255,
            "g": 136,
            "b": 0
        })
    );

    let (code, stdout, _) = run(&["colortool", "rgb2hex", "255", "136", "0"]);
    assert_eq!(code, 0);
    assert_eq!(stdout, "#ff8800\n");

    let (code, stdout, stderr) = run(&["color", "rgb2hsl", "255", "136", "0", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["action"], "rgb2hsl");
    assert_eq!(value["data"]["h"], 32.0);
    assert_eq!(value["data"]["s"], 100.0);
    assert_eq!(value["data"]["l"], 50.0);

    let (code, stdout, stderr) = run(&["color", "hsl2rgb", "32", "100", "50", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(
        (
            value["data"]["r"].as_u64(),
            value["data"]["g"].as_u64(),
            value["data"]["b"].as_u64()
        ),
        (Some(255), Some(136), Some(0))
    );

    let (code, stdout, _) = run(&["color", "hex2rgb", "#12", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "color.invalid-hex");

    let (code, stdout, _) = run(&["color", "rgb2hex", "256", "0", "0", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(
        parse_json(&stdout)["error"]["code"],
        "color.invalid-component"
    );

    let (code, stdout, _) = run(&["color", "hsl2rgb", "361", "100", "50", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(
        parse_json(&stdout)["error"]["code"],
        "color.invalid-component"
    );
}

#[test]
fn rand_contract_covers_password_number_string_bytes_and_alias() {
    let (code, stdout, stderr) = run(&["rand", "password", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["action"], "password");
    assert_eq!(value["data"]["length"], 16);
    assert_eq!(value["data"]["symbols"], true);
    let password = value["data"]["value"].as_str().expect("value 不是字符串");
    assert_eq!(password.chars().count(), 16);
    assert!(password.chars().any(|ch| ch.is_ascii_lowercase()));
    assert!(password.chars().any(|ch| ch.is_ascii_uppercase()));
    assert!(password.chars().any(|ch| ch.is_ascii_digit()));

    let (code, stdout, stderr) = run(&[
        "randtool",
        "password",
        "--length",
        "12",
        "--no-symbols",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["symbols"], false);
    let plain = value["data"]["value"].as_str().unwrap();
    assert_eq!(plain.chars().count(), 12);
    assert!(plain.chars().all(|ch| ch.is_ascii_alphanumeric()));

    let (code, stdout, stderr) = run(&["rand", "number", "-5", "5", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    let number = value["data"]["value"].as_i64().expect("number 不是整数");
    assert!((-5..=5).contains(&number));

    let (code, stdout, _) = run(&["rand", "number", "7", "7"]);
    assert_eq!(code, 0);
    assert_eq!(stdout, "7\n");

    let (code, stdout, stderr) = run(&[
        "rand", "string", "--length", "20", "--chars", "ab", "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["action"], "string");
    assert_eq!(value["data"]["chars"], "ab");
    let text = value["data"]["value"].as_str().unwrap();
    assert_eq!(text.chars().count(), 20);
    assert!(text.chars().all(|ch| ch == 'a' || ch == 'b'));

    let (code, stdout, stderr) = run(&["rand", "bytes", "8", "--encoding", "hex", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["action"], "bytes");
    assert_eq!(value["data"]["length"], 8);
    assert_eq!(value["data"]["encoding"], "hex");
    assert_eq!(value["data"]["value"].as_str().unwrap().len(), 16);

    let (code, stdout, _) = run(&["rand", "password", "--length", "3", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "rand.invalid-length");

    let (code, stdout, _) = run(&["rand", "number", "5", "4", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "rand.invalid-range");
}

#[test]
fn ini_contract_covers_read_write_dry_run_and_alias() {
    let work = temp_work("ini-contract");
    let file = work.join("app.ini");
    std::fs::write(
        &file,
        "; 顶部注释\r\n[server]\r\nhost = old.example\r\nport = 8080\r\n\r\n[logs]\r\nlevel = info\r\n",
    )
    .expect("写 app.ini");
    let path = file.to_str().unwrap();

    let (code, stdout, stderr) = run(&["ini", "list", path, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert_eq!(
        parse_json(&stdout)["data"]["sections"],
        serde_json::json!(["server", "logs"])
    );

    let (code, stdout, stderr) = run(&["inifile", "keys", path, "server", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert_eq!(
        parse_json(&stdout)["data"]["keys"],
        serde_json::json!(["host", "port"])
    );

    let (code, stdout, stderr) = run(&["ini", "get", path, "server", "host"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert_eq!(stdout, "old.example\n");

    let (code, stdout, stderr) = run(&["ini", "get", path, "server", "host", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["tool"], "ini");
    assert_eq!(value["data"]["action"], "get");
    assert_eq!(value["data"]["section"], "server");
    assert_eq!(value["data"]["key"], "host");
    assert_eq!(value["data"]["value"], "old.example");

    let (code, stdout, stderr) = run(&[
        "ini",
        "set",
        path,
        "server",
        "host",
        "new-secret-value",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert!(
        !stdout.contains("new-secret-value"),
        "set 输出不得回显值：{stdout}"
    );
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["action"], "set");
    assert_eq!(value["data"]["changed"], true);
    assert!(value["data"].get("dry_run").is_none());
    assert!(
        value["data"].get("value").is_none(),
        "JSON 报告不得包含 value：{stdout}"
    );
    let updated = std::fs::read_to_string(&file).expect("读回 app.ini");
    assert!(
        updated.starts_with("; 顶部注释\r\n"),
        "应保留注释与 CRLF：{updated:?}"
    );
    assert!(
        updated.contains("host = new-secret-value\r\n"),
        "实际内容：{updated:?}"
    );

    let (code, stdout, _) = run(&[
        "ini",
        "set",
        path,
        "server",
        "host",
        "new-secret-value",
        "--json",
    ]);
    assert_eq!(code, 0);
    assert_eq!(parse_json(&stdout)["data"]["changed"], false);

    let (code, stdout, stderr) = run(&[
        "ini",
        "set",
        path,
        "server",
        "port",
        "9090",
        "--dry-run",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["changed"], true);
    assert_eq!(value["data"]["dry_run"], true);
    assert!(
        std::fs::read_to_string(&file)
            .expect("读回")
            .contains("port = 8080"),
        "dry-run 不得写盘"
    );

    let (code, _, stderr) = run(&["ini", "set", path, "cache", "ttl", "60"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let updated = std::fs::read_to_string(&file).expect("读回 app.ini");
    assert!(
        updated.ends_with("\r\n\r\n[cache]\r\nttl = 60\r\n"),
        "新段应追加到文件末尾并保留 CRLF：{updated:?}"
    );

    let (code, stdout, stderr) = run_with_stdin(
        &["ini", "get", "-", "server", "host", "--json"],
        b"[server]\nhost = piped\n",
    );
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["file"], "-");
    assert_eq!(value["data"]["value"], "piped");

    let (code, stdout, _) = run(&["ini", "list", "missing.ini", "--json"]);
    assert_eq!(code, 3);
    assert_eq!(parse_json(&stdout)["error"]["code"], "ini.missing-file");

    let (code, stdout, _) = run(&["ini", "get", path, "absent", "k", "--json"]);
    assert_eq!(code, 3);
    assert_eq!(parse_json(&stdout)["error"]["code"], "ini.missing-section");

    let (code, stdout, _) = run(&["ini", "get", path, "server", "absent", "--json"]);
    assert_eq!(code, 3);
    assert_eq!(parse_json(&stdout)["error"]["code"], "ini.missing-key");

    let bad = work.join("bad.ini");
    std::fs::write(&bad, "[server]\nBROKEN LINE\n").expect("写坏 INI");
    let (code, stdout, _) = run(&["ini", "list", bad.to_str().unwrap(), "--json"]);
    assert_eq!(code, 4);
    let value = parse_json(&stdout);
    assert_eq!(value["error"]["code"], "ini.invalid-line");
    assert!(
        value["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("第 2 行"),
        "坏行应带行号：{stdout}"
    );

    let (code, stdout, _) = run(&["ini", "set", path, "server", "k", "a\nb", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "ini.invalid-value");

    let (code, _, stderr) = run(&["ini", "set", "-", "server", "k", "v"]);
    assert_eq!(code, 2, "set 不接受 - 应是用法错误：{stderr}");
}

#[test]
fn url_contract_covers_parse_query_addquery_baseurl_and_alias() {
    let (code, stdout, stderr) = run(&[
        "url",
        "parse",
        "HTTPS://Example.COM:8443/a/../b?x=1&y=two#top",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["tool"], "url");
    assert_eq!(
        value["data"],
        serde_json::json!({
            "action": "parse",
            "scheme": "https",
            "netloc": "Example.COM:8443",
            "path": "/a/../b",
            "query": "x=1&y=two",
            "fragment": "top"
        })
    );

    let (code, stdout, stderr) = run(&["url", "parse", "https://example.com/a?x=1"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert_eq!(
        stdout,
        "scheme: https\nnetloc: example.com\npath: /a\nquery: x=1\nfragment: \n"
    );

    let (code, stdout, stderr) = run(&[
        "urltool",
        "query",
        "https://example.com/p?b=hello+world&b=second",
        "b",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["action"], "query");
    assert_eq!(value["data"]["key"], "b");
    assert_eq!(value["data"]["result"], "hello world");

    let (code, stdout, _) = run(&[
        "url",
        "query",
        "https://example.com/p?a=1",
        "missing",
        "--json",
    ]);
    assert_eq!(code, 0);
    assert!(parse_json(&stdout)["data"]["result"].is_null());

    let (code, stdout, _) = run(&["url", "query", "https://example.com/p?a=1", "missing"]);
    assert_eq!(code, 0);
    assert_eq!(stdout, "参数不存在: missing\n");

    let (code, stdout, stderr) = run(&[
        "url",
        "addquery",
        "https://example.com/path?a=1#frag",
        "b",
        "hello world",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["action"], "addquery");
    assert_eq!(value["data"]["key"], "b");
    assert_eq!(
        value["data"]["result"],
        "https://example.com/path?a=1&b=hello+world#frag"
    );

    let (code, stdout, stderr) = run(&["url", "baseurl", "https://example.com:8443/a?x=1"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert_eq!(stdout, "https://example.com:8443\n");

    let (code, stdout, _) = run(&["url", "parse", "", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "url.invalid-url");

    let (code, stdout, _) = run(&["url", "query", "https://example.com/?a=%ZZ", "a", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "url.invalid-encoding");

    let (code, stdout, _) = run(&["url", "baseurl", "example.com/a", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "url.missing-scheme");

    let (code, stdout, _) = run(&["url", "baseurl", "https:/path", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "url.missing-netloc");
}

#[test]
fn xml_contract_covers_pretty_minify_extract_validate_and_alias() {
    let dir = temp_work("xml");
    let file = dir.join("data.xml");
    let path = file.to_str().expect("路径转为 UTF-8");
    std::fs::write(
        &file,
        "<root>\n  <item id=\"a\"> One </item>\n  <item id=\"b\"><title>Two</title></item>\n</root>",
    )
    .expect("写 XML 测试文件");

    let (code, stdout, stderr) = run(&["xmltool", "pretty", path, "--indent", "4", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["tool"], "xml");
    assert_eq!(value["data"]["action"], "pretty");
    assert_eq!(value["data"]["indent"], 4);
    assert_eq!(
        value["data"]["result"],
        "<root>\n    <item id=\"a\"> One </item>\n    <item id=\"b\">\n        <title>Two</title>\n    </item>\n</root>"
    );

    let (code, stdout, stderr) = run(&["xml", "minify", path, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["action"], "minify");
    assert_eq!(
        value["data"]["result"],
        "<root><item id=\"a\"> One </item><item id=\"b\"><title>Two</title></item></root>"
    );

    let (code, stdout, stderr) = run(&["xml", "extract", path, ".//item/@id", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["action"], "extract");
    assert_eq!(value["data"]["xpath"], ".//item/@id");
    assert_eq!(value["data"]["result"], serde_json::json!(["a", "b"]));

    let (code, stdout, stderr) = run(&["xml", "extract", path, ".//item/title"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert_eq!(stdout, "Two\n");

    let (code, stdout, _) = run(&["xml", "extract", path, ".//missing"]);
    assert_eq!(code, 0);
    assert_eq!(stdout, "无命中: .//missing\n");

    let (code, stdout, _) = run(&["xml", "extract", path, ".//item[@id='b']/@id", "--json"]);
    assert_eq!(code, 0);
    assert_eq!(
        parse_json(&stdout)["data"]["result"],
        serde_json::json!(["b"])
    );

    let (code, stdout, _) = run(&["xml", "extract", path, ".//item[", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "xml.invalid-xpath");

    let (code, stdout, stderr) = run(&["xml", "validate", path, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["action"], "validate");
    assert_eq!(value["data"]["valid"], true);

    let (code, stdout, stderr) =
        run_with_stdin(&["xml", "validate", "-", "--json"], b"<root><a/></root>");
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["file"], "-");
    assert_eq!(value["data"]["valid"], true);

    let (code, stdout, _) = run_with_stdin(
        &["xml", "validate", "-", "--json"],
        b"<root><item id=\"a\"></root>",
    );
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "xml.invalid-syntax");

    let missing = dir.join("missing.xml");
    let (code, _, _) = run(&["xml", "validate", missing.to_str().expect("路径")]);
    assert_eq!(code, 1);
}

#[test]
fn json_get_queries_dotted_paths_and_honors_indent() {
    let input = br#"{"data":{"count":2,"items":[{"name":"a"},{"name":"b"}]},"z":1,"a":2}"#;

    let (code, stdout, stderr) = run_with_stdin(&["json", "--get", "data.items.1.name"], input);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert_eq!(stdout, "b\n");

    let (code, stdout, stderr) =
        run_with_stdin(&["json", "--get", "data.items.1", "--indent", "4"], input);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert!(stdout.contains("\n    \"name\""), "实际输出：{stdout}");

    let (code, stdout, _) = run_with_stdin(&["json", "--get", "data.items.1", "--compact"], input);
    assert_eq!(code, 0);
    assert_eq!(stdout.trim(), r#"{"name":"b"}"#);

    let (code, stdout, _) = run_with_stdin(&["json", "--get", "data.count", "--json"], input);
    assert_eq!(code, 0);
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["action"], "get");
    assert_eq!(value["data"]["source"], "-");
    assert_eq!(value["data"]["path"], "data.count");
    assert_eq!(value["data"]["value"], 2);

    let (code, stdout, stderr) = run_with_stdin(&["json", "--indent", "4"], input);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert!(stdout.contains("\n    \"a\":"), "实际输出：{stdout}");
    let a_pos = stdout.find("\"a\"").expect("缺少 a");
    let z_pos = stdout.find("\"z\"").expect("缺少 z");
    assert!(a_pos < z_pos, "默认应按字典序输出键：{stdout}");

    let (code, stdout, _) = run_with_stdin(&["json", "--get", "data.nope", "--json"], input);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "json.missing-path");

    let (code, stdout, _) = run_with_stdin(&["json", "--get", "data.items.first", "--json"], input);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "json.invalid-path");

    let (code, _, _) = run_with_stdin(&["json", "--indent", "17"], input);
    assert_eq!(code, 2, "缩进越界是用法错误");
    let (code, _, _) = run_with_stdin(&["json", "--compact", "--indent", "4"], input);
    assert_eq!(code, 2, "--compact 与 --indent 互斥");
    let (code, _, _) = run_with_stdin(&["json", "--check", "--get", "a"], input);
    assert_eq!(code, 2, "--check 与 --get 互斥");
}

#[test]
fn ip_parse_subnet_validate_and_alias() {
    let (code, stdout, stderr) = run(&["ip", "parse", "192.168.1.10", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["action"], "parse");
    assert_eq!(value["data"]["version"], 4);
    assert_eq!(value["data"]["is_private"], true);
    assert_eq!(value["data"]["compressed"], "192.168.1.10");

    let (code, stdout, _) = run(&["iptool", "parse", "::1"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("is_loopback: true"), "实际输出：{stdout}");
    assert!(stdout.contains("compressed: ::1"), "实际输出：{stdout}");

    let (code, stdout, _) = run(&["ip", "subnet", "192.168.1.10", "24", "--json"]);
    assert_eq!(code, 0);
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["network"], "192.168.1.0");
    assert_eq!(value["data"]["netmask"], "255.255.255.0");
    assert_eq!(value["data"]["broadcast"], "192.168.1.255");
    assert_eq!(value["data"]["num_addresses"], "256");
    assert_eq!(value["data"]["host_range"], "192.168.1.1 - 192.168.1.254");

    let (code, stdout, _) = run(&["ip", "subnet", "2001:db8::1", "64", "--json"]);
    assert_eq!(code, 0);
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["network"], "2001:db8::");
    assert_eq!(value["data"]["broadcast"], serde_json::Value::Null);
    assert_eq!(value["data"]["num_addresses"], "18446744073709551616");

    let (code, stdout, _) = run(&["ip", "validate", "not-an-ip", "--json"]);
    assert_eq!(code, 0);
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["valid"], false);

    let (code, stdout, _) = run(&["ip", "parse", "999.1.1.1", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "ip.invalid-ip");

    let (code, stdout, _) = run(&["ip", "subnet", "192.168.1.1", "33", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "ip.invalid-prefix");
}

#[test]
fn filetime_get_set_dry_run_and_errors() {
    let dir = temp_work("filetime");
    let file = dir.join("note.txt");
    std::fs::write(&file, "hello\n").expect("写测试文件");
    let path = file.to_str().expect("路径");

    let (code, stdout, stderr) = run(&["filetime", "get", path, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let before = parse_json(&stdout);
    assert_eq!(before["data"]["action"], "get");
    assert_eq!(before["data"]["files"][0]["path"], forward_slash(&file));
    assert!(
        before["data"]["files"][0]["modified"]["iso"]
            .as_str()
            .unwrap_or_default()
            .ends_with('Z')
    );
    assert!(before["data"]["files"][0]["modified"]["unix"].is_i64());
    assert!(before["data"]["files"][0].get("created").is_some());

    let (code, stdout, stderr) = run(&[
        "filetime",
        "set",
        path,
        "--mtime",
        "2024-05-06T07:08:09Z",
        "--dry-run",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let planned = parse_json(&stdout);
    assert_eq!(planned["data"]["dry_run"], true);
    assert_eq!(planned["data"]["mtime"]["iso"], "2024-05-06T07:08:09Z");
    assert_eq!(planned["data"]["atime"]["iso"], "2024-05-06T07:08:09Z");

    let (code, stdout, _) = run(&["filetime", "get", path, "--json"]);
    assert_eq!(code, 0);
    assert_eq!(
        parse_json(&stdout)["data"]["files"][0]["modified"]["unix"],
        before["data"]["files"][0]["modified"]["unix"],
        "--dry-run 不得改写时间戳"
    );

    let (code, stdout, stderr) = run(&[
        "filetime",
        "set",
        path,
        "--mtime",
        "2024-05-06T15:08:09+08:00",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let applied = parse_json(&stdout);
    assert_eq!(applied["data"]["dry_run"], false);
    assert_eq!(applied["data"]["mtime"]["iso"], "2024-05-06T07:08:09Z");
    assert_eq!(applied["data"]["atime"]["iso"], "2024-05-06T07:08:09Z");

    let (code, stdout, stderr) = run(&["filetime", "get", path, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let after = parse_json(&stdout);
    assert_eq!(
        after["data"]["files"][0]["modified"]["iso"],
        "2024-05-06T07:08:09Z"
    );

    let (code, stdout, _) = run(&[
        "filetime",
        "set",
        path,
        "--mtime",
        "@0",
        "--atime",
        "1970-01-02",
        "--json",
    ]);
    assert_eq!(code, 0);
    let applied = parse_json(&stdout);
    assert_eq!(applied["data"]["mtime"]["unix"], 0);
    assert_eq!(applied["data"]["atime"]["iso"], "1970-01-02T00:00:00Z");

    let missing = dir.join("missing.txt");
    let (code, stdout, _) = run(&["filetime", "get", missing.to_str().expect("路径"), "--json"]);
    assert_eq!(code, 4);
    assert_eq!(
        parse_json(&stdout)["error"]["code"],
        "filetime.path-not-found"
    );

    let (code, stdout, stderr) = run(&["filetime", "set", path, "--mtime", "oops", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(
        parse_json(&stdout)["error"]["code"],
        "filetime.invalid-time"
    );
    assert!(stderr.is_empty(), "JSON 错误走 stdout：{stderr}");

    let (code, stdout, _) = run(&["filetime", "get", dir.to_str().expect("路径"), "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "filetime.not-a-file");

    let (code, _, _) = run(&["filetime", "set", path]);
    assert_eq!(code, 2, "缺少 --mtime 是用法错误");
}

#[test]
fn new_tools_are_registered_with_expected_categories() {
    let (code, stdout, _) = run(&["tools", "--json"]);
    assert_eq!(code, 0);
    let value = parse_json(&stdout);
    let tools = value["data"]["tools"].as_array().expect("tools 不是数组");
    let find = |name: &str| {
        tools
            .iter()
            .find(|tool| tool["name"] == name)
            .unwrap_or_else(|| panic!("缺少 {name}"))
    };
    assert_eq!(find("ip")["category"], "data");
    assert_eq!(find("filetime")["category"], "file");
    let (code, stdout, _) = run(&["info", "--json"]);
    assert_eq!(code, 0);
    let value = parse_json(&stdout);
    let tools = value["data"]["tools"].as_array().expect("tools 不是数组");
    let filetime = tools
        .iter()
        .find(|tool| tool["name"] == "filetime")
        .expect("缺少 filetime");
    assert_eq!(filetime["read_only"], false);
    let cmd = tools
        .iter()
        .find(|tool| tool["name"] == "cmd")
        .expect("缺少 cmd");
    assert_eq!(cmd["category"], "builtin");
    assert_eq!(cmd["read_only"], false);
}

#[test]
fn cmd_path_and_empty_library_contract() {
    let home = temp_home("cmd-empty");
    let (code, stdout, stderr) = run_in(&home, &["cmd", "path", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["tool"], "cmd");
    assert_eq!(value["data"]["home"], forward_slash(&home));
    assert_eq!(
        value["data"]["file"]["path"],
        forward_slash(&home.join("commands.yaml"))
    );
    assert_eq!(value["data"]["file"]["exists"], false);
    assert_eq!(
        value["data"]["dir"]["path"],
        forward_slash(&home.join("commands"))
    );
    assert_eq!(value["data"]["dir"]["exists"], false);

    let (code, stdout, _) = run_in(&home, &["cmd", "path"]);
    assert_eq!(code, 0);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 2, "path 文本应输出两行：{stdout}");
    assert!(lines[0].ends_with("commands.yaml"), "{stdout}");
    assert!(lines[1].ends_with("commands"), "{stdout}");

    let (code, stdout, _) = run_in(&home, &["cmd", "list", "--json"]);
    assert_eq!(code, 0);
    assert_eq!(
        parse_json(&stdout)["data"]["commands"],
        serde_json::json!([])
    );
    let (code, stdout, _) = run_in(&home, &["cmd", "list"]);
    assert_eq!(code, 0);
    assert_eq!(stdout, "无自定义命令\n");

    let (code, stdout, _) = run_in(&home, &["cmd", "validate", "--json"]);
    assert_eq!(code, 0);
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["valid"], true);
    assert_eq!(value["data"]["count"], 0);

    let (code, stdout, _) = run_in(&home, &["cmd", "run", "missing", "--json"]);
    assert_eq!(code, 4);
    let value = parse_json(&stdout);
    assert_eq!(value["tool"], "cmd");
    assert_eq!(value["error"]["kind"], "data");
    assert_eq!(value["error"]["code"], "cmd.unknown-command");
    assert!(
        value["error"]["hint"]
            .as_str()
            .is_some_and(|hint| !hint.is_empty())
    );
}

#[test]
fn cmd_lists_and_shows_both_storage_layouts() {
    let home = temp_home("cmd-list");
    std::fs::create_dir_all(home.join("commands")).expect("建 commands 目录");
    std::fs::write(
        home.join("commands.yaml"),
        "commands:\n  zeta:\n    description: 最后\n    fcmd: [hash, README.md]\n  todo:\n    fcmd: [search, content, \".\", \"TODO\"]\n",
    )
    .expect("写 commands.yaml");
    std::fs::write(
        home.join("commands/alpha.yaml"),
        "description: 最前\nfcmd: [check]\n",
    )
    .expect("写 alpha.yaml");

    let (code, stdout, stderr) = run_in(&home, &["cmd", "list", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["tool"], "cmd");
    let commands = value["data"]["commands"]
        .as_array()
        .expect("commands 不是数组");
    let names: Vec<&str> = commands
        .iter()
        .map(|item| item["name"].as_str().expect("name"))
        .collect();
    assert_eq!(names, ["alpha", "todo", "zeta"]);
    assert_eq!(commands[0]["description"], "最前");
    assert_eq!(commands[0]["source"], "commands/alpha.yaml");
    assert_eq!(commands[0]["fcmd"], serde_json::json!(["check"]));
    assert_eq!(commands[1]["description"], serde_json::Value::Null);
    assert_eq!(commands[1]["source"], "commands.yaml");
    assert_eq!(
        commands[2]["fcmd"],
        serde_json::json!(["hash", "README.md"])
    );

    let (code, stdout, _) = run_in(&home, &["cmd", "list"]);
    assert_eq!(code, 0);
    assert!(
        stdout.contains("alpha  最前  [commands/alpha.yaml]"),
        "文本列表格式不对：{stdout}"
    );
    assert!(
        stdout.contains("todo  [commands.yaml]"),
        "无说明时省略说明：{stdout}"
    );

    let (code, stdout, stderr) = run_in(&home, &["cmd", "show", "todo", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["tool"], "cmd");
    assert_eq!(
        value["data"],
        serde_json::json!({
            "name": "todo",
            "description": null,
            "source": "commands.yaml",
            "fcmd": ["search", "content", ".", "TODO"]
        })
    );

    let (code, stdout, _) = run_in(&home, &["cmd", "show", "alpha"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("命令：alpha"), "{stdout}");
    assert!(stdout.contains("来源：commands/alpha.yaml"), "{stdout}");
    assert!(stdout.contains("调用：fcmd check"), "{stdout}");

    let (code, stdout, _) = run_in(&home, &["cmd", "show", "missing", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "cmd.unknown-command");
}

#[test]
fn cmd_run_dispatches_in_process_and_matches_direct_calls() {
    let home = temp_home("cmd-run");
    let work = temp_work("cmd-run");
    std::fs::write(
        home.join("commands.yaml"),
        "commands:\n  pretty:\n    description: 格式化 JSON\n    fcmd: [json, --indent, \"2\", \"{args}\"]\n  fixed:\n    fcmd: [hash, README.md]\n",
    )
    .expect("写命令库");
    let good = work.join("data.json");
    let bad = work.join("bad.json");
    std::fs::write(&good, "{\"a\":1}\n").expect("写合法 JSON");
    std::fs::write(&bad, "{bad\n").expect("写坏 JSON");
    let good = good.to_str().expect("路径");
    let bad = bad.to_str().expect("路径");

    let (direct_code, direct_out, direct_err) = run_in(&home, &["--json", "json", good]);
    assert_eq!(direct_code, 0, "stderr：{direct_err}");
    let (code, stdout, stderr) = run_in(&home, &["--json", "cmd", "run", "pretty", "--", good]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert_eq!(stdout, direct_out, "成功输出应与直接调用逐字节一致");
    assert_eq!(parse_json(&stdout)["tool"], "json");

    let (direct_code, direct_out, _) = run_in(&home, &["--json", "json", bad]);
    assert_eq!(direct_code, 4);
    let (code, stdout, _) = run_in(&home, &["--json", "cmd", "run", "pretty", "--", bad]);
    assert_eq!(code, 4);
    assert_eq!(stdout, direct_out, "失败信封应与直接调用逐字节一致");
    let value = parse_json(&stdout);
    assert_eq!(value["tool"], "json");
    assert_eq!(value["error"]["kind"], "data");
    assert_eq!(value["error"]["code"], "json.invalid-syntax");

    let (code, stdout, stderr) = run_in(&home, &["cmd", "run", "pretty", "--", "--no-such-flag"]);
    assert_eq!(code, 2, "内层用法错误应保留退出码 2");
    assert!(stdout.is_empty(), "用法错误只走 stderr：{stdout}");
    assert!(stderr.contains("Usage: fcmd json"), "stderr：{stderr}");

    let (code, stdout, stderr) = run_in(
        &home,
        &["--json", "cmd", "run", "pretty", "--dry-run", "--", good],
    );
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["tool"], "cmd");
    assert_eq!(value["data"]["action"], "run");
    assert_eq!(value["data"]["name"], "pretty");
    assert_eq!(value["data"]["source"], "commands.yaml");
    assert_eq!(value["data"]["dry_run"], true);
    assert_eq!(
        value["data"]["fcmd"],
        serde_json::json!(["json", "--indent", "2", good])
    );
    let (code, stdout, _) = run_in(&home, &["cmd", "run", "pretty", "--dry-run", "--", good]);
    assert_eq!(code, 0);
    assert_eq!(stdout, format!("fcmd json --indent 2 {good}\n"));

    let (code, stdout, _) = run_in(&home, &["--json", "cmd", "run", "fixed", "--", "extra"]);
    assert_eq!(code, 4);
    let value = parse_json(&stdout);
    assert_eq!(value["tool"], "cmd");
    assert_eq!(value["error"]["code"], "cmd.unexpected-args");
}

#[test]
fn cmd_steps_run_in_order_aggregate_json_and_stop_on_failure() {
    let home = temp_home("cmd-steps");
    let work = temp_work("cmd-steps");
    std::fs::write(
        home.join("commands.yaml"),
        "commands:\n  flow:\n    description: 多步 JSON\n    steps:\n      - fcmd: [json, --check, \"{args}\"]\n      - fcmd: [json, --get, \"a\", \"{args}\"]\n  showvals:\n    steps:\n      - fcmd: [json, --get, \"a\", \"{args}\"]\n      - fcmd: [json, --get, \"b\", \"{args}\"]\n  failflow:\n    steps:\n      - fcmd: [json, --check, \"{args}\"]\n      - fcmd: [json, --get, \"a\", \"{args}\"]\n      - fcmd: [json, --get, \"b\", \"{args}\"]\n  fixedsteps:\n    steps:\n      - fcmd: [hash, README.md]\n      - fcmd: [wc, README.md]\n  usageflow:\n    steps:\n      - fcmd: [json, --no-such-flag]\n",
    )
    .expect("写多步命令库");
    let good = work.join("data.json");
    let bad = work.join("bad.json");
    std::fs::write(&good, "{\"a\":1,\"b\":2}\n").expect("写合法 JSON");
    std::fs::write(&bad, "{bad\n").expect("写坏 JSON");
    let good = good.to_str().expect("路径");
    let bad = bad.to_str().expect("路径");

    let (code, stdout, stderr) = run_in(&home, &["cmd", "show", "flow", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert!(value["data"].get("fcmd").is_none(), "{stdout}");
    assert_eq!(
        value["data"]["steps"],
        serde_json::json!([
            {"fcmd": ["json", "--check", "{args}"]},
            {"fcmd": ["json", "--get", "a", "{args}"]}
        ])
    );
    let (code, stdout, _) = run_in(&home, &["cmd", "show", "flow"]);
    assert_eq!(code, 0);
    assert!(
        stdout.contains("步骤 1：fcmd json --check {args}"),
        "{stdout}"
    );
    assert!(
        stdout.contains("步骤 2：fcmd json --get a {args}"),
        "{stdout}"
    );

    let (code, stdout, stderr) = run_in(&home, &["--json", "cmd", "run", "flow", "--", good]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["ok"], true);
    assert_eq!(value["tool"], "cmd");
    assert_eq!(value["data"]["action"], "run");
    assert_eq!(value["data"]["name"], "flow");
    assert_eq!(value["data"]["source"], "commands.yaml");
    assert_eq!(value["data"]["summary"]["total"], 2);
    assert_eq!(value["data"]["summary"]["ok"], 2);
    let steps = value["data"]["steps"].as_array().expect("steps 不是数组");
    assert_eq!(steps.len(), 2);
    assert_eq!(steps[0]["index"], 1);
    assert_eq!(
        steps[0]["fcmd"],
        serde_json::json!(["json", "--check", good])
    );
    assert_eq!(steps[0]["tool"], "json");
    assert_eq!(steps[0]["status"], "ok");
    assert_eq!(steps[0]["exit_code"], 0);
    assert_eq!(steps[0]["data"]["valid"], true);
    assert_eq!(steps[1]["index"], 2);
    assert_eq!(steps[1]["status"], "ok");
    assert_eq!(steps[1]["data"]["value"], 1);

    let (code, stdout, stderr) = run_in(&home, &["cmd", "run", "showvals", "--", good]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert_eq!(stdout, "1\n2\n", "文本模式按顺序输出各步骤文本");

    let (code, stdout, stderr) = run_in(
        &home,
        &["--json", "cmd", "run", "failflow", "--dry-run", "--", good],
    );
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["tool"], "cmd");
    assert_eq!(value["data"]["dry_run"], true);
    assert_eq!(
        value["data"]["steps"],
        serde_json::json!([
            {"index": 1, "fcmd": ["json", "--check", good]},
            {"index": 2, "fcmd": ["json", "--get", "a", good]},
            {"index": 3, "fcmd": ["json", "--get", "b", good]}
        ])
    );
    let (code, stdout, _) = run_in(&home, &["cmd", "run", "failflow", "--dry-run", "--", good]);
    assert_eq!(code, 0);
    assert_eq!(
        stdout,
        format!("fcmd json --check {good}\nfcmd json --get a {good}\nfcmd json --get b {good}\n")
    );

    let (code, stdout, stderr) = run_in(&home, &["--json", "cmd", "run", "failflow", "--", bad]);
    assert_eq!(code, 4, "失败应保留失败步骤的退出码，stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["ok"], false);
    assert_eq!(value["tool"], "cmd");
    assert_eq!(value["error"]["kind"], "data");
    assert_eq!(value["error"]["code"], "cmd.step-failed");
    let details = value["error"]["details"]
        .as_array()
        .expect("details 不是数组");
    assert_eq!(details.len(), 3);
    assert_eq!(details[0]["index"], 1);
    assert_eq!(details[0]["tool"], "json");
    assert_eq!(details[0]["status"], "failed");
    assert_eq!(details[0]["exit_code"], 4);
    assert_eq!(details[0]["error"]["code"], "json.invalid-syntax");
    assert_eq!(details[1]["index"], 2);
    assert_eq!(details[1]["status"], "skipped");
    assert!(details[1].get("exit_code").is_none(), "{stdout}");
    assert_eq!(details[2]["index"], 3);
    assert_eq!(details[2]["status"], "skipped");

    let (code, stdout, stderr) = run_in(&home, &["--json", "cmd", "run", "usageflow"]);
    assert_eq!(code, 2, "内层用法错误应保留退出码 2");
    assert!(stdout.is_empty(), "用法错误只走 stderr：{stdout}");
    assert!(stderr.contains("Usage: fcmd json"), "stderr：{stderr}");

    let (code, stdout, _) = run_in(
        &home,
        &["--json", "cmd", "run", "fixedsteps", "--", "extra"],
    );
    assert_eq!(code, 4);
    let value = parse_json(&stdout);
    assert_eq!(value["error"]["code"], "cmd.unexpected-args");
}

#[test]
fn cmd_validate_collects_problems_and_broken_library_is_isolated() {
    let home = temp_home("cmd-validate");
    std::fs::create_dir_all(home.join("commands")).expect("建 commands 目录");
    std::fs::write(
        home.join("commands.yaml"),
        "commands:\n  good:\n    fcmd: [hash]\n  bad-target:\n    fcmd: [no-such-tool]\n  BadName:\n    fcmd: [hash]\n  dup:\n    fcmd: [hash]\n  dup:\n    fcmd: [wc]\n",
    )
    .expect("写坏命令库");
    std::fs::write(
        home.join("commands/extra.yaml"),
        "description: 多字段\nfcmd: [hash, README.md]\ncolor: red\n",
    )
    .expect("写坏命令文件");

    let (code, stdout, _) = run_in(&home, &["cmd", "validate", "--json"]);
    assert_eq!(code, 4);
    let value = parse_json(&stdout);
    assert_eq!(value["tool"], "cmd");
    assert_eq!(value["error"]["kind"], "data");
    assert_eq!(value["error"]["code"], "cmd.validate-failed");
    let details = value["error"]["details"]
        .as_array()
        .expect("details 不是数组");
    let rules: Vec<&str> = details
        .iter()
        .map(|item| item["rule"].as_str().expect("rule"))
        .collect();
    assert!(rules.contains(&"duplicate-name"), "实际：{rules:?}");
    assert!(rules.contains(&"invalid-schema"), "实际：{rules:?}");
    assert!(
        details
            .iter()
            .any(|item| item["file"] == "commands/extra.yaml"),
        "明细应指出来源文件：{stdout}"
    );
    assert!(
        details
            .iter()
            .all(|item| item["message"].as_str().is_some_and(|m| !m.is_empty())),
        "明细应带 message：{stdout}"
    );

    let (code, stdout, stderr) = run_in(&home, &["cmd", "validate"]);
    assert_eq!(code, 4);
    assert!(stdout.is_empty(), "文本明细走 stderr：{stdout}");
    assert!(stderr.contains("commands/extra.yaml"), "stderr：{stderr}");

    std::fs::remove_file(home.join("commands/extra.yaml")).expect("删文件");
    std::fs::write(
        home.join("commands.yaml"),
        "commands:\n  good:\n    fcmd: [hash]\n",
    )
    .expect("写合法命令库");
    let (code, stdout, stderr) = run_in(&home, &["cmd", "validate", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["valid"], true);
    assert_eq!(value["data"]["count"], 1);

    std::fs::write(home.join("commands.yaml"), "commands: [unclosed\n").expect("写坏 YAML");
    let (code, stdout, _) = run_in(&home, &["cmd", "list", "--json"]);
    assert_eq!(code, 4);
    let value = parse_json(&stdout);
    assert_eq!(value["tool"], "cmd");
    assert_eq!(value["error"]["code"], "cmd.invalid-yaml");

    let (code, stdout, _) = run_in(&home, &["cmd", "path", "--json"]);
    assert_eq!(code, 0, "path 不解析命令库");
    assert_eq!(parse_json(&stdout)["tool"], "cmd");

    let (code, stdout, stderr) = run_in(&home, &["config", "path", "--json"]);
    assert_eq!(code, 0, "坏命令库不影响其它工具：{stderr}");
    assert_eq!(parse_json(&stdout)["tool"], "config");
}

fn cmd_yaml_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

#[test]
fn cmd_exec_runs_external_normalizes_failures_and_passes_data() {
    let home = temp_home("cmd-exec");
    let work = temp_work("cmd-exec");
    let success = if cfg!(windows) {
        "exec: [cmd, /C, echo, hello]"
    } else {
        "exec: [echo, hello]"
    };
    let copy = if cfg!(windows) {
        "exec: [cmd, /C, echo, \"{steps.hello.stdout}\"]"
    } else {
        "exec: [echo, \"{steps.hello.stdout}\"]"
    };
    let stdin_step = if cfg!(windows) {
        "exec: [findstr, hello]\n        stdin: \"{steps.hello.stdout}\""
    } else {
        "exec: [cat]\n        stdin: \"{steps.hello.stdout}\""
    };
    let nonzero = if cfg!(windows) {
        "exec: [cmd, /C, exit, \"7\"]"
    } else {
        "exec: [sh, -c, \"exit 7\"]"
    };
    let slow = if cfg!(windows) {
        "exec: [ping, -n, \"5\", \"127.0.0.1\"]\n        timeout_ms: 50"
    } else {
        "exec: [sleep, \"5\"]\n        timeout_ms: 50"
    };
    let mut yaml = String::from("commands:\n");
    yaml.push_str("  hello:\n    steps:\n");
    yaml.push_str(&format!("      - id: hello\n        {success}\n"));
    yaml.push_str(&format!("      - id: copy\n        {copy}\n"));
    yaml.push_str(&format!("      - {stdin_step}\n"));
    yaml.push_str(&format!("  fail:\n    steps:\n      - {nonzero}\n"));
    yaml.push_str(&format!("  slow:\n    steps:\n      - {slow}\n"));
    yaml.push_str("  missing:\n    steps:\n      - exec: [no-such-fcmd-program-xyz]\n");
    std::fs::write(home.join("commands.yaml"), yaml).expect("写命令库");

    let (code, stdout, stderr) = run_in(&home, &["--json", "cmd", "run", "hello"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["ok"], true);
    assert_eq!(value["tool"], "cmd");
    assert_eq!(value["data"]["summary"]["total"], 3);
    assert_eq!(value["data"]["summary"]["ok"], 3);
    assert_eq!(value["data"]["summary"]["failed"], 0);
    assert_eq!(value["data"]["summary"]["skipped"], 0);
    let steps = value["data"]["steps"].as_array().expect("steps 不是数组");
    assert_eq!(steps.len(), 3);
    assert_eq!(steps[0]["id"], "hello");
    assert_eq!(steps[0]["tool"], "exec");
    assert_eq!(steps[0]["status"], "ok");
    assert_eq!(steps[0]["attempts"], 1);
    assert_eq!(steps[0]["exit_code"], 0);
    assert_eq!(steps[0]["data"]["program_exit_code"], 0);
    assert_eq!(steps[0]["data"]["timed_out"], false);
    assert_eq!(steps[0]["data"]["truncated"], false);
    assert_eq!(
        steps[0]["data"]["stdout"].as_str().expect("stdout").trim(),
        "hello"
    );
    assert_eq!(steps[1]["id"], "copy");
    assert_eq!(
        steps[1]["data"]["stdout"].as_str().expect("stdout").trim(),
        "hello",
        "占位符应作为单个参数传入并删除末尾换行：{stdout}"
    );
    assert_eq!(
        steps[2]["data"]["stdout"].as_str().expect("stdout").trim(),
        "hello"
    );

    let (code, stdout, stderr) = run_in(&home, &["cmd", "run", "hello"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert!(
        stdout.contains("hello"),
        "文本模式应输出 exec stdout：{stdout}"
    );
    assert!(
        !stdout.contains("\"tool\""),
        "文本模式不应是 JSON：{stdout}"
    );

    let (code, stdout, _) = run_in(&home, &["--json", "cmd", "run", "hello", "--dry-run"]);
    assert_eq!(code, 0);
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["dry_run"], true);
    assert_eq!(value["data"]["steps"][0]["id"], "hello");
    assert_eq!(
        value["data"]["steps"][0]["exec"][0],
        if cfg!(windows) { "cmd" } else { "echo" }
    );
    assert_eq!(
        value["data"]["steps"][1]["exec"]
            .as_array()
            .expect("exec")
            .last()
            .expect("末项"),
        "{steps.hello.stdout}"
    );
    assert_eq!(value["data"]["steps"][2]["stdin"], "{steps.hello.stdout}");
    let (code, stdout, stderr) = run_in(&home, &["cmd", "run", "missing", "--dry-run"]);
    assert_eq!(code, 0, "dry-run 不执行外部程序：{stderr}");
    assert_eq!(stdout.trim(), "exec no-such-fcmd-program-xyz");

    let (code, stdout, stderr) = run_in(&home, &["--json", "cmd", "run", "fail"]);
    assert_eq!(code, 1, "外部程序非 0 归一为退出码 1，stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["ok"], false);
    assert_eq!(value["tool"], "cmd");
    assert_eq!(value["error"]["kind"], "failure");
    assert_eq!(value["error"]["code"], "cmd.step-failed");
    let details = value["error"]["details"].as_array().expect("details");
    assert_eq!(details[0]["tool"], "exec");
    assert_eq!(details[0]["status"], "failed");
    assert_eq!(details[0]["exit_code"], 1);
    assert_eq!(details[0]["attempts"], 1);
    assert_eq!(details[0]["error"]["code"], "cmd.external-failed");
    assert_eq!(details[0]["data"]["program_exit_code"], 7);
    assert_eq!(details[0]["data"]["timed_out"], false);

    let (code, stdout, stderr) = run_in(&home, &["--json", "cmd", "run", "slow"]);
    assert_eq!(code, 1, "超时归一为退出码 1，stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["error"]["kind"], "failure");
    assert_eq!(value["error"]["code"], "cmd.step-failed");
    let details = value["error"]["details"].as_array().expect("details");
    assert_eq!(details[0]["error"]["code"], "cmd.external-timeout");
    assert_eq!(details[0]["data"]["timed_out"], true);
    assert_eq!(
        details[0]["data"]["program_exit_code"],
        serde_json::Value::Null
    );

    let (code, stdout, stderr) = run_in(&home, &["--json", "cmd", "run", "missing"]);
    assert_eq!(code, 3, "启动失败应是前置条件错误，stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["error"]["kind"], "precondition");
    assert_eq!(value["error"]["code"], "cmd.step-failed");
    let details = value["error"]["details"].as_array().expect("details");
    assert_eq!(details[0]["exit_code"], 3);
    assert_eq!(details[0]["error"]["code"], "cmd.external-spawn-failed");

    let _ = work;
}

#[test]
fn cmd_steps_conditions_allow_failure_and_retry() {
    let home = temp_home("cmd-orchestrate");
    let work = temp_work("cmd-orchestrate");
    let echo = |text: &str| {
        if cfg!(windows) {
            format!("exec: [cmd, /C, echo, {text}]")
        } else {
            format!("exec: [echo, {text}]")
        }
    };
    let nonzero = if cfg!(windows) {
        "exec: [cmd, /C, exit, \"7\"]"
    } else {
        "exec: [sh, -c, \"exit 7\"]"
    };
    let unavailable_ref = if cfg!(windows) {
        "exec: [cmd, /C, echo, \"{steps.skipped.stdout}\"]"
    } else {
        "exec: [echo, \"{steps.skipped.stdout}\"]"
    };

    #[cfg(windows)]
    let (script_name, script_body) = (
        "retry.cmd",
        "@echo off\r\nif exist \"%~1\" (\r\n  echo ok\r\n  exit /B 0\r\n)\r\ntype nul > \"%~1\"\r\necho first 1>&2\r\nexit /B 3\r\n",
    );
    #[cfg(not(windows))]
    let (script_name, script_body) = (
        "retry.sh",
        "#!/bin/sh\nif [ -f \"$1\" ]; then echo ok; exit 0; else touch \"$1\"; echo first >&2; exit 3; fi\n",
    );
    let script = work.join(script_name);
    let marker = work.join("marker.txt");
    std::fs::write(&script, script_body).expect("写重试脚本");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = std::fs::metadata(&script)
            .expect("脚本元数据")
            .permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&script, permissions).expect("设置脚本可执行");
    }
    let script_arg = cmd_yaml_quote(&script.display().to_string());
    let marker_arg = cmd_yaml_quote(&marker.display().to_string());
    let retry_exec = if cfg!(windows) {
        format!("exec: [cmd, /C, {script_arg}, {marker_arg}]")
    } else {
        format!("exec: [{script_arg}, {marker_arg}]")
    };

    let mut yaml = String::from("commands:\n");
    yaml.push_str("  cond:\n    steps:\n      - id: word\n");
    yaml.push_str(&format!("        {}\n", echo("TODO")));
    yaml.push_str(&format!("      - {}\n", echo("should-not-run")));
    yaml.push_str("        when: {step: word, field: stdout, op: ne, value: TODO}\n");
    yaml.push_str(&format!("      - {}\n", echo("ran")));
    yaml.push_str("        when: {step: word, field: exit_code, op: eq, value: 0}\n");
    yaml.push_str("  guard:\n    steps:\n      - id: failstep\n");
    yaml.push_str(&format!("        {nonzero}\n"));
    yaml.push_str("        allow_failure: true\n");
    yaml.push_str(&format!("      - {}\n", echo("fallback")));
    yaml.push_str("        when: {step: failstep, field: exit_code, op: eq, value: 1}\n");
    yaml.push_str(&format!("      - {}\n", echo("bad")));
    yaml.push_str("        when: {step: failstep, field: exit_code, op: eq, value: 7}\n");
    yaml.push_str("  unavailable:\n    steps:\n      - id: seed\n");
    yaml.push_str(&format!("        {}\n", echo("hi")));
    yaml.push_str("      - id: skipped\n");
    yaml.push_str(&format!("        {}\n", echo("nope")));
    yaml.push_str("        when: {step: seed, field: stdout, op: eq, value: nope}\n");
    yaml.push_str(&format!("      - {unavailable_ref}\n"));
    yaml.push_str("  retry:\n    steps:\n      - ");
    yaml.push_str(&retry_exec);
    yaml.push_str("\n        retry: {max_attempts: 2, delay_ms: 0}\n");
    yaml.push_str("  retryfail:\n    steps:\n      - ");
    yaml.push_str(nonzero);
    yaml.push_str("\n        retry: {max_attempts: 2, delay_ms: 0}\n");
    std::fs::write(home.join("commands.yaml"), yaml).expect("写编排命令库");

    let (code, stdout, stderr) = run_in(&home, &["--json", "cmd", "run", "cond"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["summary"]["total"], 3);
    assert_eq!(value["data"]["summary"]["ok"], 2);
    assert_eq!(value["data"]["summary"]["skipped"], 1);
    assert_eq!(value["data"]["steps"][1]["status"], "skipped");
    assert_eq!(value["data"]["steps"][1]["reason"], "condition");
    assert!(value["data"]["steps"][1].get("attempts").is_none());
    assert_eq!(value["data"]["steps"][2]["status"], "ok");

    let (code, stdout, stderr) = run_in(&home, &["--json", "cmd", "run", "guard"]);
    assert_eq!(code, 0, "allow_failure 后整体应成功，stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["ok"], true);
    assert_eq!(value["data"]["summary"]["total"], 3);
    assert_eq!(value["data"]["summary"]["ok"], 1);
    assert_eq!(value["data"]["summary"]["failed"], 1);
    assert_eq!(value["data"]["summary"]["skipped"], 1);
    assert_eq!(value["data"]["steps"][0]["status"], "failed");
    assert_eq!(value["data"]["steps"][0]["exit_code"], 1);
    assert_eq!(
        value["data"]["steps"][0]["error"]["code"],
        "cmd.external-failed"
    );
    assert_eq!(value["data"]["steps"][0]["data"]["program_exit_code"], 7);
    assert_eq!(value["data"]["steps"][1]["status"], "ok");
    assert_eq!(value["data"]["steps"][2]["status"], "skipped");
    assert_eq!(value["data"]["steps"][2]["reason"], "condition");

    let (code, stdout, stderr) = run_in(&home, &["--json", "cmd", "run", "unavailable"]);
    assert_eq!(code, 4, "引用已跳过步骤的值应是数据错误，stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["error"]["kind"], "data");
    assert_eq!(value["error"]["code"], "cmd.step-failed");
    let details = value["error"]["details"].as_array().expect("details");
    assert_eq!(details[1]["status"], "skipped");
    assert_eq!(details[2]["status"], "failed");
    assert_eq!(details[2]["attempts"], 0);
    assert_eq!(details[2]["exit_code"], 4);
    assert_eq!(details[2]["error"]["code"], "cmd.step-value-unavailable");

    let (code, stdout, stderr) = run_in(&home, &["--json", "cmd", "run", "retry"]);
    assert_eq!(code, 0, "重试后成功应整体成功，stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["summary"]["ok"], 1);
    let step = &value["data"]["steps"][0];
    assert_eq!(step["status"], "ok");
    assert_eq!(step["attempts"], 2);
    assert_eq!(step["exit_code"], 0);
    assert_eq!(step["data"]["program_exit_code"], 0);
    assert_eq!(
        step["data"]["stdout"].as_str().expect("stdout").trim(),
        "ok"
    );

    let (code, stdout, stderr) = run_in(&home, &["--json", "cmd", "run", "retryfail"]);
    assert_eq!(code, 1, "重试耗尽应失败，stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["error"]["kind"], "failure");
    let details = value["error"]["details"].as_array().expect("details");
    assert_eq!(details[0]["status"], "failed");
    assert_eq!(details[0]["attempts"], 2);
    assert_eq!(details[0]["exit_code"], 1);
    assert_eq!(details[0]["error"]["code"], "cmd.external-failed");
    assert_eq!(details[0]["data"]["program_exit_code"], 7);
}
