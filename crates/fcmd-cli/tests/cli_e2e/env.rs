//! `.env` 工具：读写、导出、校验、BOM/CRLF、符号链接与写盘边界。

use crate::common::*;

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
