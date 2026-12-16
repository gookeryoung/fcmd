//! 数据格式工具：code、toml、yaml、regex、csv 与 JSON 点路径取值。

use crate::common::*;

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
fn regex_fullmatch_requires_entire_text() {
    let (code, stdout, stderr) = run(&[
        "regex",
        "fullmatch",
        r"(\w+)@(\w+)",
        "user@example",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["action"], "fullmatch");
    assert_eq!(value["data"]["result"]["match"], "user@example");
    assert_eq!(value["data"]["result"]["start"], 0);
    assert_eq!(value["data"]["result"]["end"], 12);
    assert_eq!(value["data"]["result"]["groups"][0], "user");
    assert_eq!(value["data"]["result"]["groups"][1], "example");

    let (code, stdout, stderr) = run(&[
        "regex",
        "fullmatch",
        r"(\w+)@(\w+)",
        "user@example rest",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["action"], "fullmatch");
    assert!(value["data"]["result"].is_null());
}

#[test]
fn regex_flags_apply_to_all_subcommands() {
    let (code, stdout, stderr) = run(&[
        "regex",
        "find",
        "alpha",
        "Alpha ALPHA",
        "--ignore-case",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(
        value["data"]["result"],
        serde_json::json!(["Alpha", "ALPHA"])
    );

    let (code, stdout, stderr) = run(&["regex", "find", "^b", "a\nb", "--multiline", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["result"], serde_json::json!(["b"]));

    let (code, stdout, stderr) = run(&["regex", "match", "a.b", "a\nb", "--dotall", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["result"]["match"], "a\nb");
    assert_eq!(value["data"]["result"]["end"], 3);

    // 标志放在子命令之前（父命令选项）也应生效。
    let (code, stdout, stderr) = run(&[
        "regex",
        "--ignore-case",
        "replace",
        "abc",
        "X",
        "ABC abc",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["result"], "X X");
}

#[test]
fn regex_invalid_pattern_is_data_error() {
    let (code, stdout, _) = run(&["regex", "find", "[unclosed", "text", "--json"]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "data");
    assert_eq!(value["error"]["code"], "regex.invalid-pattern");
    assert!(
        value["error"]["hint"]
            .as_str()
            .is_some_and(|hint| !hint.is_empty()),
        "错误应带可执行提示：{value}"
    );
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
