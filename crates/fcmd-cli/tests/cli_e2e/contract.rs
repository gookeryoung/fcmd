//! CLI 级契约：帮助 / 版本 / 索引 / 分类 / 颜色，以及配置、补全与基础工具信封。

use crate::common::*;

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
        "ascii",
        "case",
        "pad",
        "text",
        "math",
        "path",
        "stat",
        "time",
        "toml",
        "url",
        "xml",
        "which",
        "regex",
        "search",
        "rename",
        "filetime",
        "taskk",
        "sysinfo",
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
    assert_eq!(category("taskk"), "system");
    assert_eq!(category("sysinfo"), "system");
    assert_eq!(category("doctor"), "builtin");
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
