use super::*;

use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(0);

struct TempHome(PathBuf);

impl TempHome {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "fcmd-cmd-unit-{}-{label}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("建临时目录");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, relative: &str, content: &str) {
        let path = self.0.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("建父目录");
        }
        fs::write(path, content).expect("写文件");
    }

    fn write_bytes(&self, relative: &str, content: &[u8]) {
        let path = self.0.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("建父目录");
        }
        fs::write(path, content).expect("写文件");
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn rules(problems: &[Problem]) -> Vec<&'static str> {
    problems.iter().map(|problem| problem.rule).collect()
}

#[test]
fn both_layouts_merge_and_dir_file_stem_is_name() {
    let home = TempHome::new("both");
    home.write(
        "commands.yaml",
        "commands:\n  zeta:\n    description: 最后\n    fcmd: [hash, README.md]\n",
    );
    home.write("commands/alpha.yaml", "description: 最前\nfcmd: [check]\n");

    let loaded = load_library(home.path()).expect("加载命令库");
    assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
    let names: Vec<&str> = loaded.commands.keys().map(String::as_str).collect();
    assert_eq!(names, ["alpha", "zeta"]);
    assert_eq!(loaded.commands["alpha"].source, "commands/alpha.yaml");
    assert_eq!(loaded.commands["zeta"].source, "commands.yaml");
    assert_eq!(
        loaded.commands["alpha"].description.as_deref(),
        Some("最前")
    );
    assert_eq!(
        loaded.commands["zeta"].fcmd,
        Some(vec!["hash".to_string(), "README.md".to_string()])
    );
    assert!(loaded.commands["zeta"].steps.is_none());
}

#[test]
fn bom_crlf_and_missing_description_are_accepted() {
    let home = TempHome::new("bom");
    home.write_bytes(
        "commands.yaml",
        b"\xef\xbb\xbfcommands:\r\n  ok:\r\n    fcmd: [hash, README.md]\r\n",
    );
    let loaded = load_library(home.path()).expect("加载命令库");
    assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
    assert_eq!(loaded.commands["ok"].description, None);
}

#[test]
fn missing_library_is_an_empty_library() {
    let home = TempHome::new("empty");
    let loaded = load_library(home.path()).expect("加载命令库");
    assert!(loaded.problems.is_empty());
    assert!(loaded.commands.is_empty());
}

#[test]
fn unknown_fields_missing_fields_and_bad_types_are_schema_errors() {
    let home = TempHome::new("schema");
    home.write(
        "commands.yaml",
        "commands:\n  extra:\n    fcmd: [hash]\n    color: red\n  missing: {}\n  empty:\n    fcmd: []\n  notlist:\n    fcmd: hash\n  number:\n    fcmd: [json, 2]\n  multiline:\n    description: |\n      a\n      b\n    fcmd: [hash]\n",
    );
    let loaded = load_library(home.path()).expect("加载命令库");
    assert_eq!(rules(&loaded.problems), ["invalid-schema"; 6]);
    assert!(loaded.commands.is_empty());
    assert!(loaded.problems.iter().all(|problem| problem.name.is_some()));
}

#[test]
fn target_tool_must_be_compiled_and_not_cmd_itself() {
    let home = TempHome::new("target");
    home.write(
        "commands.yaml",
        "commands:\n  missing:\n    fcmd: [no-such-tool]\n  recursive:\n    fcmd: [cmd, list]\n  alias:\n    fcmd: [filesearch]\n",
    );
    let loaded = load_library(home.path()).expect("加载命令库");
    assert_eq!(rules(&loaded.problems), ["unknown-tool", "invalid-schema"]);
    assert!(loaded.commands.contains_key("alias"));
}

#[test]
fn names_must_match_ascii_lowercase_pattern_and_not_shadow_builtins() {
    let home = TempHome::new("names");
    home.write(
        "commands.yaml",
        "commands:\n  Upper:\n    fcmd: [hash]\n  1abc:\n    fcmd: [hash]\n  a.b:\n    fcmd: [hash]\n  this-name-is-way-too-long-to-be-valid-x:\n    fcmd: [hash]\n  hash:\n    fcmd: [hash]\n  filesearch:\n    fcmd: [search]\n  help:\n    fcmd: [hash]\n  cmd:\n    fcmd: [hash]\n  good-name_1:\n    fcmd: [hash]\n",
    );
    let loaded = load_library(home.path()).expect("加载命令库");
    let names: BTreeSet<&str> = loaded
        .problems
        .iter()
        .filter_map(|p| p.name.as_deref())
        .collect();
    assert_eq!(
        names,
        BTreeSet::from([
            "Upper",
            "1abc",
            "a.b",
            "this-name-is-way-too-long-to-be-valid-x",
            "hash",
            "filesearch",
            "help",
            "cmd",
        ])
    );
    assert_eq!(loaded.problems.len(), 8);
    assert!(loaded.commands.contains_key("good-name_1"));
}

#[test]
fn invalid_yaml_and_invalid_utf8_have_stable_rules() {
    let home = TempHome::new("syntax");
    home.write("commands.yaml", "commands: [unclosed\n");
    let loaded = load_library(home.path()).expect("加载命令库");
    assert_eq!(rules(&loaded.problems), ["invalid-yaml"]);

    let home = TempHome::new("utf8");
    home.write_bytes("commands/todo.yaml", &[0xff, 0xfe, 0x00]);
    let loaded = load_library(home.path()).expect("加载命令库");
    assert_eq!(rules(&loaded.problems), ["invalid-utf8"]);
}

#[test]
fn duplicate_names_are_errors_without_silent_override() {
    let home = TempHome::new("dup-same");
    home.write(
        "commands.yaml",
        "commands:\n  todo:\n    fcmd: [hash]\n  todo:\n    fcmd: [wc]\n",
    );
    let loaded = load_library(home.path()).expect("加载命令库");
    assert_eq!(rules(&loaded.problems), ["duplicate-name"]);
    assert!(loaded.commands.is_empty());

    let home = TempHome::new("dup-cross");
    home.write("commands.yaml", "commands:\n  todo:\n    fcmd: [hash]\n");
    home.write("commands/todo.yaml", "fcmd: [wc]\n");
    let loaded = load_library(home.path()).expect("加载命令库");
    assert_eq!(rules(&loaded.problems), ["duplicate-name"]);
    assert_eq!(loaded.commands["todo"].source, "commands.yaml");
    assert!(
        loaded.problems[0].message.contains("commands.yaml")
            && loaded.problems[0].message.contains("commands/todo.yaml")
    );
}

#[test]
fn directory_scan_ignores_other_files_and_rejects_bad_stems() {
    let home = TempHome::new("dir");
    home.write("commands/good.yaml", "fcmd: [hash]\n");
    home.write("commands/ignore.txt", "fcmd: [hash]\n");
    home.write("commands/.hidden.yaml", "fcmd: [hash]\n");
    home.write("commands/nested/child.yaml", "fcmd: [hash]\n");
    let loaded = load_library(home.path()).expect("加载命令库");
    assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
    assert_eq!(loaded.commands.len(), 1);
    assert!(loaded.commands.contains_key("good"));

    let home = TempHome::new("dir-bad");
    home.write("commands/Bad.yaml", "fcmd: [hash]\n");
    let loaded = load_library(home.path()).expect("加载命令库");
    assert_eq!(rules(&loaded.problems), ["invalid-name"]);
}

#[test]
fn wrong_path_types_are_precondition_errors() {
    let home = TempHome::new("path");
    fs::create_dir_all(home.path().join("commands.yaml")).expect("建目录");
    let err = load_library(home.path()).expect_err("commands.yaml 是目录应失败");
    assert_eq!(err.code(), Some("cmd.invalid-path"));
    assert_eq!(err.exit_code().as_i32(), 3);

    let home = TempHome::new("path-2");
    home.write("commands", "not a directory");
    let err = load_library(home.path()).expect_err("commands 是文件应失败");
    assert_eq!(err.code(), Some("cmd.invalid-path"));
    assert_eq!(err.exit_code().as_i32(), 3);
}

#[test]
fn strict_load_returns_first_problem_as_data_error() {
    let home = TempHome::new("strict");
    home.write("commands.yaml", "commands:\n  ok:\n    fcmd: [hash]\n");
    home.write("commands/bad.yaml", "fcmd: [no-such-tool]\n");
    let err = load_strict(home.path()).expect_err("坏命令应失败");
    assert_eq!(err.code(), Some("cmd.unknown-tool"));
    assert_eq!(err.kind(), "data");
    assert_eq!(err.exit_code().as_i32(), 4);
    assert!(err.hint().is_some());
}

#[test]
fn expand_argv_replaces_whole_args_tokens() {
    let argv: Vec<String> = ["json", "--indent", "2", "{args}"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let expanded = expand_argv(
        &argv,
        &["a.json".to_string(), "b.json".to_string()],
        "pretty",
    )
    .expect("展开成功");
    assert_eq!(expanded, ["json", "--indent", "2", "a.json", "b.json"]);
    let expanded = expand_argv(&argv, &[], "pretty").expect("无附加参数可展开");
    assert_eq!(expanded, ["json", "--indent", "2"]);

    let twice: Vec<String> = ["json", "{args}", "--get", "{args}"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let expanded = expand_argv(&twice, &["x".to_string()], "twice").expect("多处占位符都可展开");
    assert_eq!(expanded, ["json", "x", "--get", "x"]);

    let fixed: Vec<String> = ["hash", "README.md"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let err =
        expand_argv(&fixed, &["extra".to_string()], "fixed").expect_err("无占位符应拒绝附加参数");
    assert_eq!(err.code(), Some("cmd.unexpected-args"));
    assert_eq!(err.kind(), "data");
    assert_eq!(err.exit_code().as_i32(), 4);
    assert!(expand_argv(&fixed, &[], "fixed").is_ok());
}

#[test]
fn steps_body_is_parsed_in_both_layouts_and_serializes_without_fcmd() {
    let home = TempHome::new("steps");
    home.write(
        "commands.yaml",
        "commands:\n  flow:\n    description: 两步\n    steps:\n      - fcmd: [check]\n      - fcmd: [hash, README.md]\n",
    );
    home.write(
        "commands/pretty.yaml",
        "steps:\n  - fcmd: [json, --indent, \"2\", \"{args}\"]\n",
    );
    let loaded = load_library(home.path()).expect("加载命令库");
    assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
    let flow = &loaded.commands["flow"];
    assert_eq!(flow.fcmd, None);
    let flow_steps = flow.steps.as_ref().expect("应有 steps");
    assert_eq!(flow_steps.len(), 2);
    assert_eq!(flow_steps[0].fcmd, Some(vec!["check".to_string()]));
    assert_eq!(
        flow_steps[1].fcmd,
        Some(vec!["hash".to_string(), "README.md".to_string()])
    );
    assert_eq!(loaded.commands["pretty"].source, "commands/pretty.yaml");
    let value = serde_json::to_value(flow).expect("序列化");
    assert!(
        value.get("fcmd").is_none(),
        "多步不应输出 fcmd 字段：{value}"
    );
    assert_eq!(
        value["steps"],
        json!([
            {"fcmd": ["check"]},
            {"fcmd": ["hash", "README.md"]}
        ])
    );
}

#[test]
fn fcmd_and_steps_are_mutually_exclusive_and_strictly_typed() {
    let home = TempHome::new("steps-schema");
    home.write(
        "commands.yaml",
        "commands:\n  both:\n    fcmd: [hash]\n    steps:\n      - fcmd: [hash]\n  neither: {}\n  empty:\n    steps: []\n  notlist:\n    steps:\n      fcmd: [hash]\n  baditem: [hash]\n  unknown-field:\n    steps:\n      - fcmd: [hash]\n        color: red\n  missing-step:\n    steps:\n      - {}\n  empty-step:\n    steps:\n      - fcmd: []\n  bad-step-type:\n    steps:\n      - fcmd: hash\n  number-step:\n    steps:\n      - fcmd: [json, 2]\n",
    );
    let loaded = load_library(home.path()).expect("加载命令库");
    assert_eq!(rules(&loaded.problems), ["invalid-schema"; 10]);
    assert!(loaded.commands.is_empty());
    assert!(loaded.problems.iter().all(|problem| problem.name.is_some()));
}

#[test]
fn step_targets_are_validated_for_unknown_tool_and_cmd_recursion() {
    let home = TempHome::new("steps-target");
    home.write(
        "commands.yaml",
        "commands:\n  bad-tool:\n    steps:\n      - fcmd: [hash]\n      - fcmd: [no-such-tool]\n  recursive:\n    steps:\n      - fcmd: [cmd, list]\n  alias:\n    steps:\n      - fcmd: [filesearch]\n",
    );
    let loaded = load_library(home.path()).expect("加载命令库");
    assert_eq!(rules(&loaded.problems), ["unknown-tool", "invalid-schema"]);
    assert!(loaded.commands.contains_key("alias"));
}

fn test_step(fcmd: &[&str]) -> Step {
    Step {
        id: None,
        fcmd: Some(fcmd.iter().map(|s| s.to_string()).collect()),
        exec: None,
        stdin: None,
        timeout_ms: None,
        when: None,
        retry: None,
        allow_failure: None,
    }
}

#[test]
fn plan_and_resolve_steps_apply_args_and_step_refs() {
    let steps = vec![
        test_step(&["json", "--get", "a", "{args}"]),
        test_step(&["hash", "{args}"]),
    ];
    let extra = vec!["x.json".to_string(), "y.json".to_string()];
    let planned = plan_steps(&steps, &extra, "flow").expect("展开成功");
    assert_eq!(
        planned[0].fcmd,
        Some(vec![
            "json".to_string(),
            "--get".to_string(),
            "a".to_string(),
            "x.json".to_string(),
            "y.json".to_string()
        ])
    );
    assert_eq!(
        planned[1].fcmd,
        Some(vec![
            "hash".to_string(),
            "x.json".to_string(),
            "y.json".to_string()
        ])
    );
    assert!(plan_steps(&steps, &[], "flow").is_ok());

    let fixed = vec![test_step(&["hash", "README.md"])];
    let err =
        plan_steps(&fixed, &["extra".to_string()], "fixed").expect_err("没有占位符应拒绝附加参数");
    assert_eq!(err.code(), Some("cmd.unexpected-args"));
    assert_eq!(err.exit_code().as_i32(), 4);
    assert!(plan_steps(&fixed, &[], "fixed").is_ok());

    let mut outcomes = BTreeMap::new();
    outcomes.insert(
        "produce".to_string(),
        StepState {
            status: StepStatus::Ok,
            exit_code: Some(0),
            stdout: Some(b"hello\r\n".to_vec()),
            stderr: Some(b"warn\n".to_vec()),
            truncated: false,
        },
    );
    let argv = vec![
        "exec".to_string(),
        "echo".to_string(),
        "{steps.produce.stdout}".to_string(),
    ];
    let resolved = resolve_argv(&argv, &[], &outcomes).expect("解析引用成功");
    assert_eq!(resolved, ["exec", "echo", "hello"]);
    let text_ref = vec!["{steps.produce.stderr}".to_string()];
    assert_eq!(
        resolve_argv(&text_ref, &[], &outcomes).expect("stderr 引用"),
        ["warn"]
    );
    outcomes.get_mut("produce").expect("存在").status = StepStatus::Skipped;
    let err = resolve_argv(&["{steps.produce.stdout}".to_string()], &[], &outcomes)
        .expect_err("已跳过步骤的值不可用");
    assert_eq!(err.code(), Some("cmd.step-value-unavailable"));
    assert_eq!(err.exit_code().as_i32(), 4);
}

#[test]
fn new_step_fields_parse_and_serialize_stably() {
    let home = TempHome::new("orchestration");
    home.write(
        "commands.yaml",
        "commands:\n  flow:\n    steps:\n      - id: seed\n        exec: [echo, hello]\n        timeout_ms: 500\n      - id: copy\n        exec: [cat]\n        stdin: \"{steps.seed.stdout}\"\n        allow_failure: true\n        retry: {max_attempts: 3, delay_ms: 10}\n        when: {step: seed, field: stdout, op: eq, value: hello}\n",
    );
    let loaded = load_library(home.path()).expect("加载命令库");
    assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
    let steps = loaded.commands["flow"].steps.as_ref().expect("steps");
    assert_eq!(steps.len(), 2);
    assert_eq!(steps[0].id.as_deref(), Some("seed"));
    assert_eq!(steps[0].timeout_ms, Some(500));
    assert_eq!(steps[1].stdin.as_deref(), Some("{steps.seed.stdout}"));
    assert_eq!(steps[1].allow_failure, Some(true));
    assert_eq!(
        steps[1].retry,
        Some(Retry {
            max_attempts: 3,
            delay_ms: 10
        })
    );
    assert_eq!(steps[1].when.as_ref().expect("when").step, "seed");
    let value = serde_json::to_value(&loaded.commands["flow"]).expect("序列化");
    assert_eq!(value["steps"][0]["id"], "seed");
    assert_eq!(value["steps"][1]["stdin"], "{steps.seed.stdout}");
    assert_eq!(value["steps"][1]["when"]["field"], "stdout");
}

#[test]
fn invalid_orchestration_schema_is_rejected_with_step_context() {
    let home = TempHome::new("orchestration-bad");
    home.write(
        "commands.yaml",
        "commands:\n  both:\n    steps:\n      - fcmd: [hash]\n        exec: [echo]\n  neither:\n    steps:\n      - id: only\n  bad-id:\n    steps:\n      - id: Bad\n        exec: [echo]\n  duplicate-id:\n    steps:\n      - id: a\n        exec: [echo]\n      - id: a\n        exec: [echo]\n  forward:\n    steps:\n      - fcmd: [hash, \"{steps.later.stdout}\"]\n      - id: later\n        exec: [echo]\n  fcmd-ref:\n    steps:\n      - id: tool\n        fcmd: [hash]\n      - exec: [echo, \"{steps.tool.stdout}\"]\n  stdin-stderr:\n    steps:\n      - id: a\n        exec: [echo]\n      - exec: [cat]\n        stdin: \"{steps.a.stderr}\"\n  stdin-on-fcmd:\n    steps:\n      - fcmd: [hash]\n        stdin: \"{steps.a.stdout}\"\n  timeout-on-fcmd:\n    steps:\n      - fcmd: [hash]\n        timeout_ms: 10\n  bad-timeout:\n    steps:\n      - exec: [echo]\n        timeout_ms: 0\n  bad-when-op:\n    steps:\n      - id: a\n        exec: [echo]\n      - exec: [echo]\n        when: {step: a, field: exit_code, op: contains, value: 0}\n  bad-when-value:\n    steps:\n      - id: a\n        exec: [echo]\n      - exec: [echo]\n        when: {step: a, field: stdout, op: eq, value: 1}\n  bad-when-extra:\n    steps:\n      - id: a\n        exec: [echo]\n      - exec: [echo]\n        when: {step: a, field: exit_code, op: eq, value: 0, and: []}\n  bad-retry:\n    steps:\n      - exec: [echo]\n        retry: {max_attempts: 11}\n  bad-allow:\n    steps:\n      - exec: [echo]\n        allow_failure: \"yes\"\n  program-placeholder:\n    steps:\n      - exec: [\"{args}\", echo]\n  fcmd-placeholder-target:\n    steps:\n      - fcmd: [\"{steps.a.stdout}\"]\n  embedded-placeholder:\n    steps:\n      - id: a\n        exec: [echo]\n      - exec: [echo, \"--x={steps.a.stdout}\"]\n  unknown-field:\n    steps:\n      - exec: [echo]\n        cwd: /tmp\n",
    );
    let loaded = load_library(home.path()).expect("加载命令库");
    assert_eq!(rules(&loaded.problems), ["invalid-schema"; 19]);
    assert!(loaded.commands.is_empty());
    assert!(
        loaded
            .problems
            .iter()
            .all(|problem| problem.message.contains("第") || problem.message.contains("steps"))
    );
}

#[test]
fn retry_condition_and_placeholder_edge_parsing() {
    let home = TempHome::new("orchestration-valid");
    home.write(
        "commands.yaml",
        "commands:\n  flow:\n    steps:\n      - id: a\n        exec: [echo, \"{args}\"]\n      - exec: [cat]\n        stdin: \"{steps.a.stdout}\"\n        retry: {}\n        when: {step: a, field: stderr, op: contains, value: err}\n",
    );
    let loaded = load_library(home.path()).expect("加载命令库");
    assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
    let steps = loaded.commands["flow"].steps.as_ref().expect("steps");
    assert_eq!(
        steps[1].retry,
        Some(Retry {
            max_attempts: 2,
            delay_ms: 0
        })
    );
    assert_eq!(
        steps[1].when.as_ref().map(|c| c.op.as_str()),
        Some("contains")
    );
    assert_eq!(steps[1].stdin.as_deref(), Some("{steps.a.stdout}"));
}

#[test]
fn truncated_or_non_utf8_exec_output_is_invalid_when_referenced() {
    let mut outcomes = BTreeMap::new();
    outcomes.insert(
        "big".to_string(),
        StepState {
            status: StepStatus::Ok,
            exit_code: Some(0),
            stdout: Some(b"abc".to_vec()),
            stderr: None,
            truncated: true,
        },
    );
    let err = resolve_argv(&["{steps.big.stdout}".to_string()], &[], &outcomes)
        .expect_err("截断输出不可引用");
    assert_eq!(err.code(), Some("cmd.step-output-invalid"));
    assert_eq!(err.exit_code().as_i32(), 4);
    let condition = Condition {
        step: "big".to_string(),
        field: "stdout".to_string(),
        op: "eq".to_string(),
        value: ConditionValue::Text("abc".to_string()),
    };
    let err = eval_condition(&condition, &outcomes).expect_err("截断输出不可比较");
    assert_eq!(err.code(), Some("cmd.step-output-invalid"));

    outcomes.insert(
        "bad".to_string(),
        StepState {
            status: StepStatus::Ok,
            exit_code: Some(0),
            stdout: Some(vec![0xff, 0xfe]),
            stderr: Some(vec![0xff, 0xfe]),
            truncated: false,
        },
    );
    let err = resolve_argv(&["{steps.bad.stderr}".to_string()], &[], &outcomes)
        .expect_err("非 UTF-8 stderr 不可引用");
    assert_eq!(err.code(), Some("cmd.step-output-invalid"));
    let err = resolve_argv(&["{steps.bad.stdout}".to_string()], &[], &outcomes)
        .expect_err("非 UTF-8 stdout 不可引用");
    assert_eq!(err.code(), Some("cmd.step-output-invalid"));

    outcomes.get_mut("big").expect("存在").status = StepStatus::Skipped;
    let condition = Condition {
        step: "big".to_string(),
        field: "stdout".to_string(),
        op: "eq".to_string(),
        value: ConditionValue::Text("abc".to_string()),
    };
    assert!(
        !eval_condition(&condition, &outcomes).expect("跳过步骤条件按假处理"),
        "引用已跳过步骤时条件应为假"
    );
}

#[test]
fn problem_codes_keep_tool_prefix_and_hints() {
    let problem = Problem::new(
        "commands/x.yaml",
        Some("x".to_string()),
        "invalid-yaml",
        "bad",
    );
    let err = problem.into_error();
    assert_eq!(err.code(), Some("cmd.invalid-yaml"));
    assert_eq!(err.kind(), "data");
    assert_eq!(err.exit_code().as_i32(), 4);
    assert!(err.hint().is_some());
}
