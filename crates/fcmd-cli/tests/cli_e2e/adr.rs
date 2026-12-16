//! ADR 命令：查看、落地校验、初始化与起草。

use crate::common::*;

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
