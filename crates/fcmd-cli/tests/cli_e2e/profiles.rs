//! 仓库画像管理（ADR 0039 P1）：config profile、声明式 [detect] 与 doctor 报告。

use crate::common::*;

#[test]
fn config_profile_init_list_and_show_roundtrip() {
    let home = temp_home("profile-init");

    let (code, _, stderr) = run_in(&home, &["config", "profile", "init", "wslman"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let path = home.join("profiles/wslman.toml");
    let exported = std::fs::read_to_string(&path).expect("wslman.toml 应被导出");
    assert!(exported.contains("[release.installer]"));
    assert!(exported.contains("schema_version = 2"));
    assert!(exported.contains("SHA256SUMS{arch_suffix}.txt"));
    assert!(exported.contains("WSLMan_{version}_{arch}-setup.exe"));

    // 已存在默认拒绝覆盖。
    let (code, stdout, _) = run_in(&home, &["config", "profile", "init", "wslman", "--json"]);
    assert_eq!(code, 3);
    let value = parse_json(&stdout);
    assert_eq!(value["error"]["code"], "profile.exists");
    // --force 覆盖并报告 overwritten。
    let (code, stdout, stderr) = run_in(
        &home,
        &["config", "profile", "init", "wslman", "--force", "--json"],
    );
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["id"], "wslman");
    assert_eq!(value["data"]["overwritten"], true);
    assert_eq!(
        std::fs::read_to_string(&path).expect("重读导出"),
        exported,
        "导出内容应与内置一致"
    );

    // 非内置 id 拒绝导出。
    let (code, stdout, _) = run_in(&home, &["config", "profile", "init", "nope", "--json"]);
    assert_eq!(code, 3);
    assert_eq!(parse_json(&stdout)["error"]["code"], "profile.unknown");

    // 修改用户文件后 list / show 反映覆盖态。
    let custom = exported.replace(
        "Tauri 桌面 + Windows 安装包（NSIS / 便携 zip）",
        "改过的 wslman",
    );
    std::fs::write(&path, custom).expect("改写用户画像");

    let (code, stdout, stderr) = run_in(&home, &["config", "profile", "list", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["exists"], true);
    let profiles = value["data"]["profiles"].as_array().expect("profiles");
    let wslman = profiles
        .iter()
        .find(|item| item["id"] == "wslman")
        .expect("列表应含 wslman");
    assert_eq!(wslman["builtin"], true);
    assert_eq!(wslman["user"], true);
    assert_eq!(wslman["release"], true);
    assert_eq!(wslman["tools"], true);
    assert_eq!(wslman["schema_version"], 2);
    assert_eq!(wslman["repos"], serde_json::json!([]));
    assert_eq!(wslman["title"], "改过的 wslman");
    let fcmd = profiles
        .iter()
        .find(|item| item["id"] == "fcmd")
        .expect("列表应含 fcmd");
    assert_eq!(fcmd["builtin"], true);
    assert_eq!(fcmd["user"], false);

    let (code, stdout, _) = run_in(&home, &["config", "profile", "list"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("wslman") && stdout.contains("内置"));

    let (code, stdout, stderr) = run_in(&home, &["config", "profile", "show", "wslman", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["id"], "wslman");
    assert_eq!(value["data"]["title"], "改过的 wslman");
    assert_eq!(value["data"]["builtin"], true);
    assert_eq!(value["data"]["user"], true);
    assert!(
        value["data"]["path"]
            .as_str()
            .unwrap_or_default()
            .ends_with("wslman.toml")
    );
    assert!(
        value["data"]["toml"]
            .as_str()
            .unwrap_or_default()
            .contains("改过的 wslman")
    );

    // 未覆盖的内置画像直接展示内嵌 TOML，JSON path 为 null。
    let (code, stdout, _) = run_in(&home, &["config", "profile", "show", "fcmd", "--json"]);
    assert_eq!(code, 0);
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["user"], false);
    assert_eq!(value["data"]["path"], serde_json::Value::Null);
    assert!(
        value["data"]["toml"]
            .as_str()
            .unwrap_or("")
            .contains("[release]")
    );
    let (code, stdout, _) = run_in(&home, &["config", "profile", "show", "fcmd"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("Cargo workspace + maturin wheel"));

    let (code, stdout, _) = run_in(&home, &["config", "profile", "show", "nope", "--json"]);
    assert_eq!(code, 3);
    assert_eq!(parse_json(&stdout)["error"]["code"], "profile.unknown");
}

#[test]
fn config_profile_list_and_doctor_report_bad_profile() {
    let home = temp_home("profile-bad");
    std::fs::create_dir_all(home.join("profiles")).expect("建 profiles");
    std::fs::write(home.join("profiles/broken.toml"), "title = ").expect("写坏画像");

    let (code, stdout, _) = run_in(&home, &["config", "profile", "list", "--json"]);
    assert_eq!(code, 3);
    let value = parse_json(&stdout);
    assert_eq!(value["error"]["code"], "profile.invalid");
    assert!(
        value["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("broken.toml")
    );

    let (code, stdout, _) = run_in(&home, &["doctor", "--advisory", "--json"]);
    assert_eq!(code, 0);
    let value = parse_json(&stdout);
    let checks = value["data"]["checks"].as_array().expect("checks");
    let profiles = checks
        .iter()
        .find(|check| check["name"] == "profiles")
        .expect("doctor 应报告 profiles 检查");
    assert_eq!(profiles["ok"], false);
    assert!(
        profiles["detail"]
            .as_str()
            .unwrap_or_default()
            .contains("broken.toml")
    );
}

#[test]
fn config_profile_show_requires_valid_catalog() {
    let home = temp_home("profile-show-bad");
    let (code, stdout, _) = run_in(&home, &["config", "profile", "show", "fcmd", "--json"]);
    assert_eq!(code, 0);
    assert_eq!(parse_json(&stdout)["data"]["id"], "fcmd");
}

#[test]
fn user_detect_drives_release_and_toolchain_and_conflicts_are_ambiguous() {
    let home = temp_home("profile-detect");
    let root = release_fixture("profile-detect");
    std::fs::write(root.join("acme.marker"), "1").expect("写 marker");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    std::fs::create_dir_all(home.join("profiles")).expect("建 profiles");
    let profile = r#"title = "Acme 仓库"
[detect]
all = ["acme.marker"]
[release]
gates = []
push_gates = []
tag_gates = []
publishes_pypi = false
tag_supported = false
[[release.target]]
kind = "workspace"
path = "Cargo.toml"
[[tool]]
id = "git"
kind = "cmd"
"#;
    std::fs::write(home.join("profiles/acme.toml"), profile).expect("写 acme 画像");

    let (code, stdout, stderr) = run_in(
        &home,
        &["release", "--root", root_text, "--check", "--json"],
    );
    assert_eq!(code, 0, "stderr：{stderr}\nstdout：{stdout}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["project"], "acme");

    let (code, stdout, stderr) = run_in(&home, &["toolchain", "--root", root_text, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}\nstdout：{stdout}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["profile"], "acme");
    assert_eq!(value["data"]["title"], "Acme 仓库");

    // 第二个用户画像也命中同一仓库 -> profile.ambiguous（退 3）。
    std::fs::write(home.join("profiles/acme-b.toml"), profile).expect("写冲突画像");
    let (code, stdout, _) = run_in(
        &home,
        &["release", "--root", root_text, "--check", "--json"],
    );
    assert_eq!(code, 3);
    let value = parse_json(&stdout);
    assert_eq!(value["error"]["code"], "profile.ambiguous");
    // 显式 --profile 不受冲突影响。
    let (code, stdout, stderr) = run_in(
        &home,
        &[
            "release",
            "--root",
            root_text,
            "--profile",
            "acme-b",
            "--check",
            "--json",
        ],
    );
    assert_eq!(code, 0, "stderr：{stderr}\nstdout：{stdout}");
    assert_eq!(parse_json(&stdout)["data"]["project"], "acme-b");
}

#[test]
fn repos_path_mapping_wins_over_detect_and_reports_ambiguous_and_schema_errors() {
    let home = temp_home("profile-repos");
    let root = release_fixture("profile-repos");
    std::fs::write(root.join("acme.marker"), "1").expect("写 marker");
    let root_text = root.to_str().expect("路径不是 UTF-8");
    let root_slash = root.to_string_lossy().replace('\\', "/");
    std::fs::create_dir_all(home.join("profiles")).expect("建 profiles");
    let release_section = r#"[release]
gates = []
push_gates = []
tag_gates = []
publishes_pypi = false
tag_supported = false
[[release.target]]
kind = "workspace"
path = "Cargo.toml"
[[tool]]
id = "git"
kind = "cmd"
"#;
    std::fs::write(
        home.join("profiles/acme-detect.toml"),
        format!("title = \"Acme 规则\"\n[detect]\nall = [\"acme.marker\"]\n{release_section}"),
    )
    .expect("写 detect 画像");
    let repos_profile = format!(
        "schema_version = 2\ntitle = \"Acme 路径映射\"\nrepos = [\"{root_slash}\"]\n{release_section}"
    );
    std::fs::write(home.join("profiles/acme-repo.toml"), &repos_profile).expect("写 repos 画像");

    let (code, stdout, stderr) = run_in(
        &home,
        &["release", "--root", root_text, "--check", "--json"],
    );
    assert_eq!(code, 0, "stderr：{stderr}\nstdout：{stdout}");
    assert_eq!(
        parse_json(&stdout)["data"]["project"],
        "acme-repo",
        "repos 路径映射应优先于 [detect]"
    );

    // 第二个画像声明同一路径：报 profile.ambiguous；显式 --profile 仍可用。
    std::fs::write(home.join("profiles/acme-repo-b.toml"), &repos_profile).expect("写冲突画像");
    let (code, stdout, _) = run_in(
        &home,
        &["release", "--root", root_text, "--check", "--json"],
    );
    assert_eq!(code, 3);
    let value = parse_json(&stdout);
    assert_eq!(value["error"]["code"], "profile.ambiguous");
    assert!(
        value["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("repos"),
        "{value}"
    );
    let (code, stdout, stderr) = run_in(
        &home,
        &[
            "release",
            "--root",
            root_text,
            "--profile",
            "acme-detect",
            "--check",
            "--json",
        ],
    );
    assert_eq!(code, 0, "stderr：{stderr}\nstdout：{stdout}");
    assert_eq!(parse_json(&stdout)["data"]["project"], "acme-detect");
    let _ = std::fs::remove_file(home.join("profiles/acme-repo-b.toml"));

    // schema 1 写 repos：提示加 schema_version = 2 与 profile init --force。
    std::fs::write(
        home.join("profiles/acme-repo.toml"),
        format!("title = \"旧 schema 写 repos\"\nrepos = [\"{root_slash}\"]\n{release_section}"),
    )
    .expect("写旧 schema 画像");
    let (code, stdout, _) = run_in(&home, &["config", "profile", "list", "--json"]);
    assert_eq!(code, 3);
    let value = parse_json(&stdout);
    assert_eq!(value["error"]["code"], "profile.invalid");
    assert!(
        value["error"]["hint"]
            .as_str()
            .unwrap_or_default()
            .contains("profile init"),
        "{value}"
    );

    // 未来 schema：提示升级 fcmd。
    std::fs::write(
        home.join("profiles/acme-repo.toml"),
        format!("schema_version = 99\ntitle = \"未来 schema\"\n{release_section}"),
    )
    .expect("写未来 schema 画像");
    let (code, stdout, _) = run_in(&home, &["config", "profile", "list", "--json"]);
    assert_eq!(code, 3);
    let value = parse_json(&stdout);
    assert_eq!(value["error"]["code"], "profile.invalid");
    assert!(
        value["error"]["hint"]
            .as_str()
            .unwrap_or_default()
            .contains("升级 fcmd"),
        "{value}"
    );
    let _ = std::fs::remove_dir_all(&home);
}
