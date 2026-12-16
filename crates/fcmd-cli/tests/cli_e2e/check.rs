//! 仓库治理门禁 `fcmd check`：文档、约束台账、版本与 ADR 检查。

use crate::common::*;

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
