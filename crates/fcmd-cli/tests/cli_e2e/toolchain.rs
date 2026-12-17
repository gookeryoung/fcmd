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
fn toolchain_applies_user_profile_override_and_reports_bad_profiles() {
    let root = repo_root();
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let home = temp_home("toolchain-override");
    std::fs::create_dir_all(home.join("profiles")).expect("建 profiles");
    std::fs::write(
        home.join("profiles/fcmd.toml"),
        "title = \"自定义体检画像\"\n\
         [[tool]]\nid = \"git\"\nwhy = \"版本管理\"\nfix = \"装 git\"\n\
         [[tool]]\nid = \"ui-deps\"\nkind = \"dir\"\ndir = \"apps/desktop/node_modules\"\noptional = true\n",
    )
    .expect("写覆盖画像");

    let output = fcmd()
        .env("FCMD_HOME", &home)
        .args(["toolchain", "--json", "--advisory", "--root", root_text])
        .output()
        .expect("运行 toolchain");
    assert_eq!(output.status.code(), Some(0));
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).expect("不是合法 JSON");
    assert_eq!(value["data"]["profile"], "fcmd");
    assert_eq!(value["data"]["title"], "自定义体检画像");
    let checks = value["data"]["checks"].as_array().expect("checks");
    assert_eq!(checks.len(), 2, "覆盖后不应再带内置检查项：{checks:?}");
    assert_eq!(checks[0]["id"], "git");
    assert_eq!(checks[0]["why"], "版本管理");
    assert_eq!(checks[1]["id"], "ui-deps");

    let (code, stdout, _) = run_in(
        &home,
        &[
            "toolchain",
            "--json",
            "--profile",
            "nope",
            "--root",
            root_text,
        ],
    );
    assert_eq!(code, 3);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["error"]["code"], "profile.unknown");

    std::fs::write(
        home.join("profiles/broken.toml"),
        "title = \"坏画像\"\n[[tool]]\nid = \"git\"\nkind = \"nope\"\n",
    )
    .expect("写坏画像");
    let (code, stdout, _) = run_in(&home, &["toolchain", "--json", "--root", root_text]);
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

#[test]
fn toolchain_custom_profile_and_missing_tools_section() {
    let root = temp_work("toolchain-custom-root");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let home = temp_home("toolchain-custom");
    std::fs::create_dir_all(home.join("profiles")).expect("建 profiles");
    std::fs::write(
        home.join("profiles/ci.toml"),
        "title = \"CI 体检\"\n[[tool]]\nid = \"git\"\noptional = true\n",
    )
    .expect("写自定义画像");
    let (code, stdout, stderr) = run_in(
        &home,
        &[
            "toolchain",
            "--json",
            "--advisory",
            "--profile",
            "ci",
            "--root",
            root_text,
        ],
    );
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["data"]["profile"], "ci");
    assert_eq!(value["data"]["title"], "CI 体检");
    assert_eq!(value["data"]["checks"][0]["id"], "git");

    std::fs::write(
        home.join("profiles/fcmd.toml"),
        "title = \"只有 release\"\n[release]\n[[release.target]]\nkind = \"workspace\"\npath = \"Cargo.toml\"\n",
    )
    .expect("写缺 tool 段的画像");
    let fcmd_root = repo_root();
    let (code, stdout, _) = run_in(
        &home,
        &[
            "toolchain",
            "--json",
            "--profile",
            "fcmd",
            "--root",
            fcmd_root.to_str().expect("路径不是 UTF-8"),
        ],
    );
    assert_eq!(code, 3);
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("不是合法 JSON");
    assert_eq!(value["error"]["code"], "profile.unsupported");
    let _ = std::fs::remove_dir_all(&home);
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
