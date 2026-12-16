//! 用户命令库 `fcmd cmd`：路径、列表、进程内运行、多步编排与外部执行。

use crate::common::*;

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
