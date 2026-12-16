//! 工具链体检 `fcmd toolchain`：画像、范围、manifest 与布局识别。

use crate::common::*;

#[test]
fn toolchain_reports_profile_and_checks() {
    let root = repo_root();
    let root = root.to_str().expect("路径不是 UTF-8");
    let value = toolchain_json(&["toolchain", "--json", "--advisory", "--root", root]);

    assert_eq!(value["ok"], true);
    assert_eq!(value["tool"], "toolchain");
    assert_eq!(value["data"]["profile"], "fcmd");
    assert_eq!(value["data"]["scope"], "all");

    let checks = value["data"]["checks"].as_array().expect("checks 不是数组");
    assert!(checks.len() >= 5, "内环工具都要覆盖：{checks:?}");
    assert!(checks.iter().all(|check| check["status"].is_string()));
    assert!(checks.iter().any(|check| check["id"] == "bash"));
    assert!(checks.iter().any(|check| check["id"] == "cargo"));

    let summary = &value["data"]["summary"];
    let total = summary["ok"].as_u64().unwrap()
        + summary["warn"].as_u64().unwrap()
        + summary["fail"].as_u64().unwrap();
    assert_eq!(total as usize, checks.len(), "summary 与 checks 必须对得上");
}

#[test]
fn toolchain_profile_can_be_forced() {
    let root = repo_root();
    let root = root.to_str().expect("路径不是 UTF-8");
    let value = toolchain_json(&[
        "toolchain",
        "--json",
        "--advisory",
        "--profile",
        "speeda",
        "--root",
        root,
    ]);
    assert_eq!(value["data"]["profile"], "speeda");
}

#[test]
fn toolchain_scope_narrows_checks() {
    let root = repo_root();
    let root = root.to_str().expect("路径不是 UTF-8");
    let core = toolchain_json(&[
        "toolchain",
        "--json",
        "--advisory",
        "--scope",
        "core",
        "--root",
        root,
    ]);
    let all = toolchain_json(&["toolchain", "--json", "--advisory", "--root", root]);

    let core_len = core["data"]["checks"].as_array().unwrap().len();
    let all_len = all["data"]["checks"].as_array().unwrap().len();
    assert!(
        core_len < all_len,
        "core 应比 all 少：{core_len} vs {all_len}"
    );
    assert!(core["data"]["summary"]["skipped"].as_u64().unwrap() > 0);
}

#[test]
fn toolchain_unknown_layout_is_precondition() {
    let dir = std::env::temp_dir().join(format!("fcmd-e2e-toolchain-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录");
    let dir_text = dir.to_str().expect("路径不是 UTF-8");

    let (code, stdout, _) = run(&["toolchain", "--json", "--root", dir_text]);
    assert_eq!(code, 3, "识别不了仓库应是前置条件失败");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "precondition");
}

#[test]
fn toolchain_reads_project_manifest() {
    let dir = std::env::temp_dir().join(format!(
        "fcmd-e2e-toolchain-manifest-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录");
    std::fs::write(
        dir.join("toolchain.toml"),
        "[[tool]]\nid = \"git\"\nmin = \"1.0\"\nwhy = \"版本管理\"\n\n\
         [[tool]]\nid = \"definitely-not-a-real-command-fcmd\"\noptional = true\n",
    )
    .expect("写清单");
    let dir_text = dir.to_str().expect("路径不是 UTF-8");

    let value = toolchain_json(&["toolchain", "--json", "--advisory", "--root", dir_text]);
    assert_eq!(value["data"]["profile"], "manifest");
    assert!(
        value["data"]["manifest"]
            .as_str()
            .unwrap()
            .ends_with("toolchain.toml")
    );

    let checks = value["data"]["checks"].as_array().expect("checks 不是数组");
    let git = checks
        .iter()
        .find(|check| check["id"] == "git")
        .expect("缺 git");
    assert_eq!(git["why"], "版本管理");
    let missing = checks
        .iter()
        .find(|check| check["id"] == "definitely-not-a-real-command-fcmd")
        .expect("缺可选项");
    assert_eq!(missing["status"], "warn");
}

#[test]
fn toolchain_rejects_broken_manifest() {
    let dir = std::env::temp_dir().join(format!("fcmd-e2e-toolchain-bad-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录");
    std::fs::write(
        dir.join("toolchain.toml"),
        "[[tool]]\nid = \"git\"\nscope = \"nope\"\n",
    )
    .expect("写清单");
    let dir_text = dir.to_str().expect("路径不是 UTF-8");

    let (code, stdout, _) = run(&["toolchain", "--json", "--root", dir_text]);
    assert_eq!(code, 4, "清单写错属于数据错误");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "data");
    assert!(value["data"].is_null(), "错误信封里不该先打一份 data");
}
