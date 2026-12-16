//! 批量重命名 `fcmd rename`：预览、dry-run、规则文件与边界保护。

use crate::common::*;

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
