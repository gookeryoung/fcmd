//! JSON 契约：机器路径、UTF-8 编码与错误信封（code / hint / details）。

use crate::common::*;
use std::process::Command;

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
