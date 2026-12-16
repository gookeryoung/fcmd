//! 文件系统工具：which、path、diff、search、filetime 契约。

use crate::common::*;
use std::path::Path;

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
