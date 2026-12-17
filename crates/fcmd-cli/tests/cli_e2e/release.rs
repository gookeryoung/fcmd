//! 版本与发版：bump 与 release 的预演、同步、说明与 speeda 画像。

use crate::common::*;
use std::process::Command;

#[test]
fn bump_defaults_to_next_patch_and_syncs_lock() {
    let root = release_fixture("bump-default");
    let root_text = root.to_str().expect("路径不是 UTF-8");

    let (code, stdout, stderr) = run(&["bump", "--root", root_text, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["tool"], "bump");
    assert_eq!(value["data"]["from"], "0.1.0");
    assert_eq!(value["data"]["to"], "0.1.1");
    assert_eq!(value["data"]["dry_run"], false);
    let files: Vec<&str> = value["data"]["files"]
        .as_array()
        .expect("files 不是数组")
        .iter()
        .map(|item| item.as_str().expect("files 元素不是字符串"))
        .collect();
    assert_eq!(files, ["Cargo.toml", "Cargo.lock"]);

    let cargo = std::fs::read_to_string(root.join("Cargo.toml")).expect("读 Cargo.toml");
    assert!(cargo.contains("version = \"0.1.1\""));
    let lock = std::fs::read_to_string(root.join("Cargo.lock")).expect("读 Cargo.lock");
    assert!(lock.contains("name = \"fcmd-core\"\nversion = \"0.1.1\""));
}

#[test]
fn bump_explicit_version_dry_run_does_not_write() {
    let root = release_fixture("bump-dry-run");
    let root_text = root.to_str().expect("路径不是 UTF-8");

    let (code, stdout, stderr) =
        run(&["bump", "1.2.3", "--root", root_text, "--dry-run", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["data"]["from"], "0.1.0");
    assert_eq!(value["data"]["to"], "1.2.3");
    assert_eq!(value["data"]["dry_run"], true);
    assert_eq!(
        value["data"]["files"].as_array().map(Vec::len),
        Some(2),
        "预演应列出 Cargo.toml 与 Cargo.lock"
    );

    let cargo = std::fs::read_to_string(root.join("Cargo.toml")).expect("读 Cargo.toml");
    assert!(cargo.contains("version = \"0.1.0\""), "预演不能写盘");
    let lock = std::fs::read_to_string(root.join("Cargo.lock")).expect("读 Cargo.lock");
    assert!(lock.contains("version = \"0.1.0\""), "预演不能写盘");
}

#[test]
fn bump_rejects_downgrade_without_force() {
    let root = release_fixture("bump-downgrade");
    let root_text = root.to_str().expect("路径不是 UTF-8");

    let (code, stdout, _) = run(&["bump", "0.0.9", "--root", root_text, "--json"]);
    assert_eq!(code, 4, "降级是数据错误");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["tool"], "bump");
    assert_eq!(value["error"]["kind"], "data");
}

#[test]
fn release_plans_fixture_project() {
    let root = release_fixture("plan");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let (code, stdout, stderr) = run(&["release", "--root", root_text, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");

    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["tool"], "release");
    assert_eq!(value["data"]["project"], "fcmd");
    assert_eq!(value["data"]["stage"], "plan");
    assert_eq!(value["data"]["version"]["from"], "0.1.0");
    assert_eq!(value["data"]["version"]["to"], "0.1.1");
    assert_eq!(value["data"]["steps"][0]["id"], "bump");
    assert_eq!(value["data"]["steps"][0]["status"], "planned");
    let checks = value["data"]["checks"].as_array().expect("checks 不是数组");
    assert!(
        checks
            .iter()
            .any(|check| check["id"] == "tag" && check["level"] == "ok"),
        "tag 预检应通过：{checks:?}"
    );
}

#[test]
fn release_check_runs_prechecks_without_plan() {
    let root = release_fixture("check");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let (code, stdout, stderr) = run(&["release", "--root", root_text, "--check", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");

    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["tool"], "release");
    assert_eq!(value["data"]["stage"], "check");
    assert_eq!(value["data"]["version"]["from"], "0.1.0");
    assert_eq!(value["data"]["version"]["to"], "0.1.1");
    assert_eq!(value["data"]["steps"], serde_json::json!([]));
    assert_eq!(value["data"]["next"], serde_json::json!([]));
    let checks = value["data"]["checks"].as_array().expect("checks 不是数组");
    assert!(
        checks
            .iter()
            .any(|check| check["id"] == "project" && check["level"] == "ok"),
        "check 也要跑完整预检：{checks:?}"
    );
}

#[test]
fn release_check_rejects_apply() {
    let root = release_fixture("check-conflict");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let (code, _, stderr) = run(&["release", "--root", root_text, "--check", "--apply"]);
    assert_eq!(code, 2, "stderr：{stderr}");
    assert!(
        stderr.contains("--check"),
        "stderr 应点名冲突参数：{stderr}"
    );
}

#[test]
fn release_check_reports_blocking_precondition() {
    let root = release_fixture("check-blocked");
    std::fs::write(
        root.join("Cargo.lock"),
        "[[package]]\nname = \"fcmd-core\"\nversion = \"0.0.9\"\n",
    )
    .expect("写 Cargo.lock");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let (code, stdout, _) = run(&["release", "--root", root_text, "--check", "--json"]);
    assert_eq!(code, 3);

    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["ok"], false);
    assert_eq!(value["error"]["kind"], "precondition");
    let details = value["error"]["details"]
        .as_array()
        .expect("details 不是数组");
    assert!(
        details.iter().any(|detail| detail["id"] == "version"),
        "version 预检应进入 details：{details:?}"
    );
}

#[test]
fn release_apply_runs_every_step() {
    let root = release_fixture("apply");
    commit_all(&root, "chore: init");
    commit_all(&root, "feat(cli): 新增 demo 子命令");
    commit_all(&root, "fix(cli): 修正 demo 的空输入");
    commit_all(&root, "docs(adr): 回填 demo 落地状态");
    let bare = add_bare_remote(&root, "apply");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let (code, stdout, stderr) = run(&[
        "release",
        "--root",
        root_text,
        "--apply",
        "--no-publish",
        "--no-gates",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");

    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["data"]["stage"], "apply");
    let steps = value["data"]["steps"].as_array().expect("steps 不是数组");
    for id in ["bump", "notes", "commit", "tag", "push"] {
        let step = steps
            .iter()
            .find(|step| step["id"] == id)
            .unwrap_or_else(|| panic!("缺少 {id} 步骤"));
        assert_eq!(step["status"], "done", "{id} 未执行：{step:?}");
    }
    let gates = steps
        .iter()
        .find(|step| step["id"] == "gates")
        .expect("缺少 gates 步骤");
    assert_eq!(gates["status"], "skipped", "--no-gates 应跳过门禁");

    let cargo = std::fs::read_to_string(root.join("Cargo.toml")).expect("读 Cargo.toml");
    assert!(
        cargo.contains("version = \"0.1.1\""),
        "Cargo.toml 未升级：{cargo}"
    );
    let lock = std::fs::read_to_string(root.join("Cargo.lock")).expect("读 Cargo.lock");
    assert!(
        lock.contains("version = \"0.1.1\""),
        "Cargo.lock 未升级：{lock}"
    );
    let notes =
        std::fs::read_to_string(root.join("docs/releases/v0.1.1.md")).expect("缺少发布说明");
    assert!(
        notes.contains("fcmd:release-draft"),
        "说明应是自动草稿：{notes}"
    );
    assert!(
        notes.contains("- **cli**：新增 demo 子命令"),
        "草稿没收集到 feat：{notes}"
    );
    assert!(
        notes.contains("- **cli**：修正 demo 的空输入"),
        "草稿没收集到 fix：{notes}"
    );
    assert!(
        !notes.contains("fcmd:release-skeleton"),
        "有提交时不该退回骨架：{notes}"
    );
    assert!(
        !notes.contains("chore(release)"),
        "发版提交不该进说明：{notes}"
    );
    assert!(notes.contains("items=4"), "草稿条数不对：{notes}");

    let subject = Command::new("git")
        .args(["log", "-1", "--format=%s"])
        .current_dir(&root)
        .output()
        .expect("读提交信息");
    assert_eq!(
        String::from_utf8_lossy(&subject.stdout).trim(),
        "chore(release): v0.1.1"
    );
    let status = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(&root)
        .output()
        .expect("读工作区状态");
    assert!(
        String::from_utf8_lossy(&status.stdout).trim().is_empty(),
        "提交后工作区应干净：{}",
        String::from_utf8_lossy(&status.stdout)
    );

    let remote_tags = Command::new("git")
        .arg(format!("--git-dir={}", bare.display()))
        .args(["tag", "-l"])
        .output()
        .expect("读远端 tag");
    assert!(
        String::from_utf8_lossy(&remote_tags.stdout).contains("v0.1.1"),
        "远端没有收到 tag：{}",
        String::from_utf8_lossy(&remote_tags.stdout)
    );
}

#[test]
fn release_notes_refresh_fills_skeleton() {
    let root = release_fixture("notes-refresh");
    commit_all(&root, "feat(cli): 新增 demo 子命令");
    std::fs::create_dir_all(root.join("docs/releases")).expect("建说明目录");
    std::fs::write(
        root.join("docs/releases/v0.1.1.md"),
        "# v0.1.1\n\n一句话概括这个版本。\n\n<!-- fcmd:release-skeleton 写完删掉本行。-->\n",
    )
    .expect("预置骨架");
    commit_all(&root, "docs: 预置说明骨架");
    add_bare_remote(&root, "notes-refresh");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let (code, stdout, stderr) = run(&[
        "release",
        "--root",
        root_text,
        "--apply",
        "--no-publish",
        "--no-gates",
        "--notes-refresh",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");

    let notes = std::fs::read_to_string(root.join("docs/releases/v0.1.1.md")).expect("缺说明");
    assert!(
        notes.contains("fcmd:release-draft"),
        "应刷新成草稿：{notes}"
    );
    assert!(
        notes.contains("- **cli**：新增 demo 子命令"),
        "没收集到 feat：{notes}"
    );
    assert!(
        !notes.contains("fcmd:release-skeleton"),
        "旧骨架标记应消失：{notes}"
    );

    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    let step = value["data"]["steps"]
        .as_array()
        .expect("steps 不是数组")
        .iter()
        .find(|step| step["id"] == "notes")
        .expect("缺少 notes 步骤");
    assert_eq!(step["status"], "done");
    assert!(
        step["detail"].as_str().unwrap_or("").contains("刷新"),
        "notes 步骤应说明是刷新：{step:?}"
    );
}

#[test]
fn release_apply_rejects_non_cnb_remote_even_when_cnb_env_is_set() {
    let root = release_fixture("apply-cnb-env");
    commit_all(&root, "chore: init");
    add_bare_remote(&root, "apply-cnb-env");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    // 模拟 CNB Runner：环境和令牌由平台注入，但仓库远端是本地裸库。
    // 本机发版必须以 git 远端为准，不能被残留的环境变量绕过。
    let output = fcmd()
        .args([
            "release",
            "--root",
            root_text,
            "--apply",
            "--no-gates",
            "--json",
        ])
        .env("CNB_REPO_SLUG", "gkzhou/fcmd")
        .env("CNB_TOKEN", "fake-token")
        .env("PYPI_TOKEN", "fake-token")
        .output()
        .expect("无法启动 fcmd 二进制");
    let code = output.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(code, 3, "stderr：{stderr}");

    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    let details = value["error"]["details"]
        .as_array()
        .expect("details 不是数组");
    assert!(
        details.iter().any(|detail| detail["id"] == "cnb"),
        "CNB 环境变量不能绕过远端不是 cnb.cool 的预检：{details:?}"
    );
    let cargo = std::fs::read_to_string(root.join("Cargo.toml")).expect("读 Cargo.toml");
    assert!(cargo.contains("version = \"0.1.0\""), "预检失败不能改版本");
    let tags = Command::new("git")
        .args(["tag", "-l"])
        .current_dir(&root)
        .output()
        .expect("读 tag");
    assert!(
        String::from_utf8_lossy(&tags.stdout).trim().is_empty(),
        "预检失败不能打 tag：{}",
        String::from_utf8_lossy(&tags.stdout)
    );
}

#[test]
fn release_apply_dry_run_plans_end_to_end_without_writing_or_tagging() {
    let root = release_fixture("apply-dry-run");
    commit_all(&root, "chore: init");
    add_bare_remote(&root, "apply-dry-run");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let (code, stdout, stderr) = run(&[
        "release",
        "--root",
        root_text,
        "--apply",
        "--dry-run",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");

    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["data"]["stage"], "apply");
    let steps = value["data"]["steps"].as_array().expect("steps 不是数组");
    let ids = steps
        .iter()
        .map(|step| step["id"].as_str().unwrap_or(""))
        .collect::<Vec<_>>();
    assert_eq!(
        ids,
        vec![
            "bump",
            "notes",
            "gates",
            "commit",
            "push",
            "push-ci",
            "tag",
            "release-ci",
            "collect",
            "pypi",
            "verify"
        ],
        "端到端计划应包含远端门禁与发布步骤且不重复"
    );
    assert!(steps.iter().all(|step| step["status"] == "planned"));
    let cargo = std::fs::read_to_string(root.join("Cargo.toml")).expect("读 Cargo.toml");
    assert!(cargo.contains("version = \"0.1.0\""), "dry-run 不能改版本");
    let tags = Command::new("git")
        .args(["tag", "-l"])
        .current_dir(&root)
        .output()
        .expect("读 tag");
    assert!(
        String::from_utf8_lossy(&tags.stdout).trim().is_empty(),
        "dry-run 不能打 tag：{}",
        String::from_utf8_lossy(&tags.stdout)
    );
}

#[test]
fn release_apply_full_flow_fails_preflight_before_touching_files_without_cnb() {
    let root = release_fixture("apply-preflight");
    commit_all(&root, "chore: init");
    add_bare_remote(&root, "apply-preflight");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let (code, stdout, stderr) = run(&[
        "release",
        "--root",
        root_text,
        "--apply",
        "--no-gates",
        "--json",
    ]);
    assert_eq!(code, 3, "端到端发版缺 CNB 配置应是前置条件错误：{stderr}");

    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["ok"], false);
    let details = value["error"]["details"]
        .as_array()
        .expect("details 不是数组");
    assert!(
        details.iter().any(|detail| detail["id"] == "cnb"),
        "预检应点名 cnb 缺失：{details:?}"
    );
    let cargo = std::fs::read_to_string(root.join("Cargo.toml")).expect("读 Cargo.toml");
    assert!(cargo.contains("version = \"0.1.0\""), "预检失败不能改版本");
    let tags = Command::new("git")
        .args(["tag", "-l"])
        .current_dir(&root)
        .output()
        .expect("读 tag");
    assert!(
        String::from_utf8_lossy(&tags.stdout).trim().is_empty(),
        "预检失败不能打 tag：{}",
        String::from_utf8_lossy(&tags.stdout)
    );
}

#[test]
fn release_unknown_project_is_precondition() {
    let root = temp_home("dev-unknown");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let (code, stdout, _) = run(&["release", "--root", root_text, "--json"]);
    assert_eq!(code, 3, "未知项目是前置条件错误");

    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["tool"], "release");
    assert_eq!(value["error"]["kind"], "precondition");
    let message = value["error"]["message"].as_str().expect("缺少 message");
    assert!(
        message.contains("既不是 fcmd、speeda 也不是 wslman"),
        "实际：{message}"
    );
}

#[test]
fn release_speeda_syncs_every_version_location() {
    let root = speeda_fixture("sync");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let (code, stdout, stderr) = run(&[
        "release",
        "--root",
        root_text,
        "--version",
        "0.2.0",
        "--apply",
        "--no-gates",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");

    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["data"]["project"], "speeda");
    for rel in [
        "Cargo.toml",
        "Cargo.lock",
        "apps/desktop/src-tauri/Cargo.toml",
        "apps/desktop/src-tauri/Cargo.lock",
        "apps/desktop/package.json",
        "apps/desktop/src-tauri/tauri.conf.json",
    ] {
        let text = std::fs::read_to_string(root.join(rel)).expect("读版本文件");
        assert!(text.contains("0.2.0"), "{rel} 未升级：{text}");
    }
    let app = std::fs::read_to_string(root.join("apps/desktop/src/App.svelte")).expect("读界面");
    assert!(app.contains("v0.2.0"), "界面版本文案未升级：{app}");
    // README 的下载链接属于人工步骤，工具不碰。
    let readme = std::fs::read_to_string(root.join("README.md")).expect("读 README");
    assert!(readme.contains("v0.1.0"), "README 不应被自动改写：{readme}");
}

#[test]
fn release_prefers_cnb_remote() {
    let root = release_fixture("remote");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let status = Command::new("git")
        .args(["remote", "add", "cnb", "https://example.invalid/x.git"])
        .current_dir(&root)
        .status()
        .expect("无法执行 git remote add");
    assert!(status.success(), "git remote add 失败");

    let (code, stdout, stderr) = run(&["release", "--root", root_text, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    let steps = value["data"]["steps"].as_array().expect("steps 不是数组");
    let push = steps
        .iter()
        .find(|step| step["id"] == "push")
        .expect("缺少 push 步骤");
    let detail = push["detail"].as_str().expect("缺少 detail");
    assert!(detail.starts_with("cnb 的"), "默认远端应是 cnb：{detail}");
}

#[test]
fn release_speeda_apply_stops_at_commit() {
    let root = speeda_fixture("commit");
    commit_all(&root, "chore: init");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let (code, stdout, stderr) = run(&[
        "release",
        "--root",
        root_text,
        "--version",
        "0.2.0",
        "--apply",
        "--no-gates",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");

    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    let steps = value["data"]["steps"].as_array().expect("steps 不是数组");
    for id in ["bump", "notes", "commit"] {
        let step = steps
            .iter()
            .find(|step| step["id"] == id)
            .unwrap_or_else(|| panic!("缺少 {id} 步骤"));
        assert_eq!(step["status"], "done", "{id} 未执行：{step:?}");
    }
    for id in ["tag", "push"] {
        let step = steps
            .iter()
            .find(|step| step["id"] == id)
            .unwrap_or_else(|| panic!("缺少 {id} 步骤"));
        assert_eq!(step["status"], "skipped", "{id} 应留给 make release");
    }

    let tags = Command::new("git")
        .args(["tag", "-l"])
        .current_dir(&root)
        .output()
        .expect("读 tag");
    assert!(
        String::from_utf8_lossy(&tags.stdout).trim().is_empty(),
        "speeda 不应有本地 tag：{}",
        String::from_utf8_lossy(&tags.stdout)
    );
}

#[test]
fn release_wslman_dry_run_plans_installer_upload_flow() {
    let root = wslman_fixture("plan");
    commit_all(&root, "chore: init");
    add_bare_remote(&root, "wslman-plan");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let (code, stdout, stderr) = run(&[
        "release",
        "--root",
        root_text,
        "--apply",
        "--dry-run",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");

    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["data"]["project"], "wslman");
    let steps = value["data"]["steps"].as_array().expect("steps 不是数组");
    let ids = steps
        .iter()
        .map(|step| step["id"].as_str().unwrap_or(""))
        .collect::<Vec<_>>();
    assert_eq!(
        ids,
        vec![
            "bump",
            "notes",
            "gates",
            "commit",
            "package",
            "artifacts",
            "push",
            "push-ci",
            "tag",
            "release-ci",
            "upload",
            "verify-assets"
        ],
        "wslman 端到端计划应是打包 → 自检 → 门禁 → 幂等上传 → 回查，不含 PyPI"
    );
    assert!(steps.iter().all(|step| step["status"] == "planned"));
    let checks = value["data"]["checks"].as_array().expect("checks 不是数组");
    assert!(
        checks
            .iter()
            .any(|check| check["id"] == "package" && check["level"] == "ok"),
        "应有 package 预检：{checks:?}"
    );
    assert!(
        !checks.iter().any(|check| check["id"] == "pypi"),
        "wslman 不发 PyPI，不应有 pypi 预检：{checks:?}"
    );
    assert!(!root.join("release").exists(), "dry-run 不能产生产物目录");
    let cargo = std::fs::read_to_string(root.join("Cargo.toml")).expect("读 Cargo.toml");
    assert!(cargo.contains("version = \"0.1.0\""), "dry-run 不能改版本");
}

#[test]
fn release_uses_user_profile_override_and_custom_profile() {
    let root = wslman_fixture("profile-override");
    commit_all(&root, "chore: init");
    add_bare_remote(&root, "wslman-profile-override");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let home = temp_home("release-profile");
    std::fs::create_dir_all(home.join("profiles")).expect("建 profiles");
    std::fs::write(
        home.join("profiles/wslman.toml"),
        r#"title = "自定义安装包画像"

[release]
tag_supported = true
publishes_pypi = false
gates = [["git", "--version"]]
push_gates = ["custom-push-gate"]
tag_gates = ["custom-tag-gate"]

[[release.target]]
kind = "workspace"
path = "Cargo.toml"

[[release.target]]
kind = "package"
path = "apps/desktop/src-tauri/Cargo.toml"

[[release.target]]
kind = "json"
path = "apps/desktop/package.json"

[[release.target]]
kind = "json"
path = "apps/desktop/src-tauri/tauri.conf.json"

[[release.target]]
kind = "lock-packages"
path = "Cargo.lock"
names = ["wslman-cli", "wslman-core"]

[[release.target]]
kind = "lock-packages"
path = "apps/desktop/src-tauri/Cargo.lock"
names = ["wslman-core", "wslman-desktop"]

[release.installer]
dir = "release"
manifest = "SHA256SUMS.txt"
max_size = 10485760
max_size_contains = "-setup"
files = [
  "WSLMan_{version}_{arch}-setup.exe",
  "WSLMan_{version}_{arch}-portable.zip",
]
package = ["pwsh", "-NoProfile", "-File", "scripts/package.ps1"]
artifacts = ["pwsh", "-NoProfile", "-File", "scripts/verify-artifacts.ps1"]

[release.next_steps]
apply = ["人工核对 {notes_rel}"]
"#,
    )
    .expect("写覆盖画像");

    let (code, stdout, stderr) = run_in(
        &home,
        &[
            "release",
            "--root",
            root_text,
            "--apply",
            "--dry-run",
            "--json",
        ],
    );
    assert_eq!(code, 0, "stderr：{stderr}\nstdout：{stdout}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["data"]["project"], "wslman");
    let checks = value["data"]["checks"].as_array().expect("checks");
    assert!(
        checks.iter().any(|check| {
            check["id"] == "project"
                && check["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("自定义安装包画像"))
        }),
        "project 检查应显示覆盖后的标题：{checks:?}"
    );
    let steps = value["data"]["steps"].as_array().expect("steps");
    let push_ci = steps
        .iter()
        .find(|step| step["id"] == "push-ci")
        .expect("push-ci");
    assert!(
        push_ci["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("custom-push-gate")),
        "push 门禁应使用配置值：{push_ci:?}"
    );
    let release_ci = steps
        .iter()
        .find(|step| step["id"] == "release-ci")
        .expect("release-ci");
    assert!(
        release_ci["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("custom-tag-gate")),
        "tag 门禁应使用配置值：{release_ci:?}"
    );
    assert_eq!(
        value["data"]["next"],
        serde_json::json!(["人工核对 docs/releases/v0.1.1.md"])
    );

    // 自定义画像通过 --profile 选择，不依赖目录布局。
    let custom_root = release_fixture("profile-custom");
    let custom_root_text = custom_root.to_str().expect("路径不是 UTF-8");
    std::fs::write(
        home.join("profiles/custom.toml"),
        "title = \"自定义发布画像\"\n[release]\ntag_supported = false\npublishes_pypi = false\ngates = []\n[[release.target]]\nkind = \"workspace\"\npath = \"Cargo.toml\"\n",
    )
    .expect("写自定义画像");
    let (code, stdout, stderr) = run_in(
        &home,
        &[
            "release",
            "--root",
            custom_root_text,
            "--profile",
            "custom",
            "--json",
        ],
    );
    assert_eq!(code, 0, "stderr：{stderr}\nstdout：{stdout}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["data"]["project"], "custom");
    let checks = value["data"]["checks"].as_array().expect("checks");
    assert!(
        checks.iter().any(|check| check["id"] == "project"
            && check["message"]
                .as_str()
                .is_some_and(|message| message.contains("自定义发布画像"))),
        "{checks:?}"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn release_profile_errors_use_contract_codes() {
    let root = release_fixture("profile-errors");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let home = temp_home("release-profile-errors");
    let (code, stdout, _) = run_in(
        &home,
        &[
            "release",
            "--root",
            root_text,
            "--profile",
            "nope",
            "--json",
        ],
    );
    assert_eq!(code, 3);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["error"]["code"], "profile.unknown");

    std::fs::create_dir_all(home.join("profiles")).expect("建 profiles");
    std::fs::write(
        home.join("profiles/tools-only.toml"),
        "title = \"只有 tool\"\n[[tool]]\nid = \"git\"\n",
    )
    .expect("写只有 tool 的画像");
    let (code, stdout, _) = run_in(
        &home,
        &[
            "release",
            "--root",
            root_text,
            "--profile",
            "tools-only",
            "--json",
        ],
    );
    assert_eq!(code, 3);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["error"]["code"], "profile.unsupported");

    std::fs::write(
        home.join("profiles/broken.toml"),
        "title = \"坏画像\"\n[release]\n[[release.target]]\nkind = \"nope\"\npath = \"Cargo.toml\"\n",
    )
    .expect("写坏画像");
    let (code, stdout, _) = run_in(&home, &["release", "--root", root_text, "--json"]);
    assert_eq!(code, 3);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["error"]["code"], "profile.invalid");
    assert!(
        value["error"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("broken.toml")
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[cfg(windows)]
#[test]
fn release_wslman_apply_builds_installers_and_tags_without_pypi() {
    let root = wslman_fixture("apply");
    commit_all(&root, "chore: init");
    let bare = add_bare_remote(&root, "wslman-apply");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let (code, stdout, stderr) = run(&[
        "release",
        "--root",
        root_text,
        "--apply",
        "--no-publish",
        "--no-gates",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");

    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["data"]["project"], "wslman");
    let steps = value["data"]["steps"].as_array().expect("steps 不是数组");
    for id in [
        "bump",
        "notes",
        "commit",
        "package",
        "artifacts",
        "tag",
        "push",
    ] {
        let step = steps
            .iter()
            .find(|step| step["id"] == id)
            .unwrap_or_else(|| panic!("缺少 {id} 步骤"));
        assert_eq!(step["status"], "done", "{id} 未执行：{step:?}");
    }
    assert!(
        !steps.iter().any(|step| step["id"] == "pypi"),
        "wslman 不应出现 PyPI 步骤：{steps:?}"
    );
    for rel in [
        "Cargo.toml",
        "apps/desktop/src-tauri/Cargo.toml",
        "apps/desktop/package.json",
        "apps/desktop/src-tauri/tauri.conf.json",
    ] {
        let text = std::fs::read_to_string(root.join(rel)).expect("读版本文件");
        assert!(text.contains("0.1.1"), "{rel} 未升级：{text}");
    }
    let release_dir = root.join("release");
    let names = std::fs::read_dir(&release_dir)
        .expect("读 release 目录")
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect::<Vec<_>>();
    assert!(
        names
            .iter()
            .any(|name| name.starts_with("WSLMan_0.1.1_") && name.ends_with("-setup.exe")),
        "缺少 setup：{names:?}"
    );
    assert!(
        names
            .iter()
            .any(|name| name.starts_with("WSLMan_0.1.1_") && name.ends_with("-portable.zip")),
        "缺少 portable zip：{names:?}"
    );
    assert!(
        names.iter().any(|name| name == "SHA256SUMS.txt"),
        "缺少清单：{names:?}"
    );

    let status = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(&root)
        .output()
        .expect("读工作区状态");
    assert!(
        String::from_utf8_lossy(&status.stdout).trim().is_empty(),
        "release/ 应被忽略，提交后工作区保持干净：{}",
        String::from_utf8_lossy(&status.stdout)
    );
    let tracked = Command::new("git")
        .args(["ls-files", "release"])
        .current_dir(&root)
        .output()
        .expect("读已跟踪文件");
    assert!(
        String::from_utf8_lossy(&tracked.stdout).trim().is_empty(),
        "安装包产物不能进 git：{}",
        String::from_utf8_lossy(&tracked.stdout)
    );
    let remote_tags = Command::new("git")
        .arg(format!("--git-dir={}", bare.display()))
        .args(["tag", "-l"])
        .output()
        .expect("读远端 tag");
    assert!(
        String::from_utf8_lossy(&remote_tags.stdout).contains("v0.1.1"),
        "远端没有收到 tag：{}",
        String::from_utf8_lossy(&remote_tags.stdout)
    );
}

#[cfg(not(windows))]
#[test]
fn release_wslman_apply_non_windows_fails_preflight_before_writing() {
    let root = wslman_fixture("apply-non-windows");
    commit_all(&root, "chore: init");
    add_bare_remote(&root, "wslman-non-windows");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let (code, stdout, stderr) = run(&[
        "release",
        "--root",
        root_text,
        "--apply",
        "--no-publish",
        "--no-gates",
        "--json",
    ]);
    assert_eq!(code, 3, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "precondition");
    let details = value["error"]["details"]
        .as_array()
        .expect("details 不是数组");
    assert!(
        details.iter().any(|detail| detail["id"] == "package"),
        "应点名 package 只能在 Windows 构建：{details:?}"
    );
    let cargo = std::fs::read_to_string(root.join("Cargo.toml")).expect("读 Cargo.toml");
    assert!(cargo.contains("version = \"0.1.0\""), "预检失败不能改版本");
}

#[test]
fn release_republish_assets_is_explicit_fcmd_only_and_requires_verified_dist() {
    // 安装包画像已有 --publish 幂等上传，--republish-assets 只用于 fcmd。
    let wslman = wslman_fixture("republish-wslman");
    commit_all(&wslman, "chore: init");
    let wslman_text = wslman.to_str().expect("路径不是 UTF-8");
    let (code, stdout, stderr) = run(&[
        "release",
        "--root",
        wslman_text,
        "--republish-assets",
        "--json",
    ]);
    assert_eq!(code, 3, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "precondition");
    assert!(
        value["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("只支持 fcmd 画像")),
        "应明确拒绝安装包画像：{value}"
    );

    // fcmd 没有已校验 dist/ 时，本地校验先失败（不联网）。
    let fcmd = release_fixture("republish-no-dist");
    commit_all(&fcmd, "chore: init");
    let fcmd_text = fcmd.to_str().expect("路径不是 UTF-8");
    let (code, stdout, stderr) = run(&[
        "release",
        "--root",
        fcmd_text,
        "--republish-assets",
        "--json",
    ]);
    assert_eq!(code, 3, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "precondition");
    assert!(
        value["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("SHA256SUMS")),
        "缺校验和应先报本地前置条件：{value}"
    );

    // 恢复分支是独立显式模式，不能与 --apply 混用。
    let (code, _, _) = run(&[
        "release",
        "--root",
        fcmd_text,
        "--republish-assets",
        "--apply",
    ]);
    assert_eq!(code, 2, "冲突开关应按用法错误退出");
}

#[test]
fn release_ci_upload_assets_stage_is_recognized() {
    let root = release_fixture("ci-upload-assets");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let output = fcmd()
        .env_remove("CNB_BRANCH")
        .args([
            "release",
            "--root",
            root_text,
            "--ci",
            "upload-assets",
            "--json",
        ])
        .output()
        .expect("无法启动 fcmd 二进制");
    let code = output.status.code().unwrap_or(-1);
    assert_eq!(
        code,
        3,
        "stderr：{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).expect("不是合法 JSON");
    let message = value["error"]["message"].as_str().unwrap_or("");
    assert!(
        message.contains("CNB_BRANCH"),
        "--ci upload-assets 应是已知阶段并前置检查 CNB_BRANCH：{value}"
    );
    assert!(
        !message.contains("未知的 CI 阶段"),
        "--ci upload-assets 不能被当成未知阶段：{value}"
    );
}

#[test]
fn release_wslman_sign_manifest_profile_plans_signature() {
    let root = wslman_fixture("sign-manifest-plan");
    commit_all(&root, "chore: init");
    add_bare_remote(&root, "wslman-sign-manifest-plan");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let home = temp_home("release-sign-manifest");
    let (code, _, stderr) = run_in(&home, &["config", "profile", "init", "wslman"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let profile_path = home.join("profiles/wslman.toml");
    let text = std::fs::read_to_string(&profile_path).expect("读画像");
    assert!(text.contains("max_size_contains = \"-setup\""));
    let text = text.replacen(
        "max_size_contains = \"-setup\"",
        "max_size_contains = \"-setup\"\nsign_manifest = true",
        1,
    );
    std::fs::write(&profile_path, text).expect("写画像");

    let (code, stdout, stderr) = run_in(
        &home,
        &[
            "release",
            "--root",
            root_text,
            "--apply",
            "--dry-run",
            "--json",
        ],
    );
    assert_eq!(code, 0, "stderr：{stderr}\nstdout：{stdout}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    let checks = value["data"]["checks"].as_array().expect("checks");
    assert!(
        checks
            .iter()
            .any(|check| check["id"] == "sign" && check["level"] == "ok"),
        "启用 sign_manifest 后应出现 sign 预检：{checks:?}"
    );
    let steps = value["data"]["steps"].as_array().expect("steps");
    let upload = steps
        .iter()
        .find(|step| step["id"] == "upload")
        .expect("upload");
    let detail = upload["detail"].as_str().unwrap_or("");
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "x86" => "x86",
        other => other,
    };
    let manifest = if arch == "x64" {
        "SHA256SUMS.txt".to_string()
    } else {
        format!("SHA256SUMS-{arch}.txt")
    };
    assert!(
        detail.contains("4 个") && detail.contains(&format!("{manifest}.minisig")),
        "upload 计划应计入清单签名：{upload:?}"
    );
    let _ = std::fs::remove_dir_all(&home);
}
