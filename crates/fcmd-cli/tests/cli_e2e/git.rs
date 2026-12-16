//! git 工具：初始化、清理、别名与仓库外前置条件。

use crate::common::*;
use std::process::Command;

#[test]
fn git_init_json_creates_repo_and_commits() {
    let root = git_temp("init");
    std::fs::write(root.join("note.txt"), "hello\n").expect("写测试文件");

    let (code, stdout, stderr) = run_git_cli(&root, &["init", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}\nstdout：{stdout}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    let data = &value["data"];
    assert_eq!(data["action"], "init");
    assert_eq!(data["branch"], "main");
    assert_eq!(data["steps"][0]["status"], "ok");
    assert_eq!(data["steps"][1]["status"], "ok");
    assert_eq!(data["steps"][2]["status"], "ok");
    assert_eq!(data["summary"]["ok"], 3);
    assert!(root.join(".git").is_dir());

    let log = Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["log", "--oneline"])
        .output()
        .expect("执行 git log");
    assert!(log.status.success());
    assert_eq!(String::from_utf8_lossy(&log.stdout).lines().count(), 1);
}

#[test]
fn git_outside_repo_is_precondition() {
    let root = git_temp("no-repo");
    let (code, stdout, _) = run_git_cli(&root, &["commit", "--json"]);
    assert_eq!(code, 3, "不在仓库内应是前置条件失败");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "precondition");
    assert!(value["data"].is_null());
}

#[test]
fn git_clean_json_removes_untracked_and_reports_status() {
    let root = git_temp("clean");
    std::fs::write(root.join("tracked.txt"), "x").expect("写测试文件");
    let (code, stdout, stderr) = run_git_cli(&root, &["init", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}\nstdout：{stdout}");

    std::fs::create_dir_all(root.join(".venv")).expect("建缓存目录");
    std::fs::write(root.join(".venv/keep.txt"), "x").expect("写缓存文件");
    std::fs::write(root.join("debris.txt"), "x").expect("写未跟踪文件");

    let (code, stdout, stderr) = run_git_cli(&root, &["clean", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}\nstdout：{stdout}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    let data = &value["data"];
    assert_eq!(data["action"], "clean");
    assert_eq!(data["summary"]["ok"], 2);
    assert!(!root.join("debris.txt").exists());
    assert!(root.join(".venv/keep.txt").exists(), "默认保留缓存目录");
    let changes = data["changes"].as_array().expect("应报告剩余状态");
    assert!(
        changes
            .iter()
            .any(|line| line.as_str().is_some_and(|text| text.contains(".venv"))),
        "剩余状态里应看到保留的 .venv：{changes:?}"
    );
}

#[test]
fn git_clean_dry_run_lists_without_deleting() {
    let root = git_temp("clean-preview");
    std::fs::write(root.join("tracked.txt"), "x").expect("写测试文件");
    let (code, stdout, stderr) = run_git_cli(&root, &["init", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}\nstdout：{stdout}");

    std::fs::create_dir_all(root.join(".venv")).expect("建缓存目录");
    std::fs::write(root.join(".venv/keep.txt"), "x").expect("写缓存文件");
    std::fs::write(root.join("debris.txt"), "x").expect("写未跟踪文件");

    let (code, stdout, stderr) = run_git_cli(&root, &["clean", "--dry-run", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}\nstdout：{stdout}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    let data = &value["data"];
    assert_eq!(data["action"], "clean");
    assert_eq!(data["dry_run"], true);
    assert_eq!(data["removed"], 1);
    assert!(root.join("debris.txt").exists(), "预览不得删除未跟踪文件");
    assert!(root.join(".venv/keep.txt").exists(), "预览也得尊重排除列表");
    assert!(
        data["steps"][0]["detail"]
            .as_str()
            .is_some_and(|text| text.contains("将删除 1 个")),
        "步骤要说清将删几个：{}",
        data["steps"][0]["detail"]
    );
    assert!(
        data["changes"]
            .as_array()
            .is_some_and(|lines| lines.iter().any(|line| line
                .as_str()
                .is_some_and(|text| text.contains("debris.txt")))),
        "预览要列出将删除的路径：{}",
        data["changes"]
    );

    let (code, stdout, stderr) = run_git_cli(&root, &["clean", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}\nstdout：{stdout}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert!(
        value["data"]["dry_run"].is_null(),
        "非预览不应出现 dry_run 字段"
    );
    assert!(
        !root.join("debris.txt").exists(),
        "不带 --dry-run 仍执行删除"
    );
    assert!(root.join(".venv/keep.txt").exists());
}

#[test]
fn git_old_short_aliases_still_work() {
    let root = git_temp("aliases");
    std::fs::write(root.join("a.txt"), "a").expect("写测试文件");
    let (code, _, stderr) = run_git_cli(&root, &["i", "--json"]);
    assert_eq!(code, 0, "旧别名 i 应等价于 init：{stderr}");

    let (code, stdout, stderr) = run_git_cli(&root, &["a", "--json"]);
    assert_eq!(code, 0, "旧别名 a 应等价于 commit：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["action"], "commit");
    assert_eq!(
        value["data"]["summary"]["skipped"], 1,
        "干净工作区应跳过提交"
    );

    let (code, stdout, _) = run(&["gittool", "--help"]);
    assert_eq!(code, 0, "gittool 应是 git 的可见别名");
    assert!(
        stdout.contains("subrepos"),
        "别名应指向同一套子命令：{stdout}"
    );
}
