use super::*;

use std::fs;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fcmd-dev-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("建临时目录");
    dir
}

fn builtin_catalog() -> crate::tools::repo_profile::ProfileCatalog {
    crate::tools::repo_profile::ProfileCatalog::builtins().expect("内置画像可解析")
}

fn builtin_release(id: &str) -> ReleaseProfile {
    let catalog = builtin_catalog();
    catalog
        .get(id)
        .expect("内置画像存在")
        .release()
        .expect("内置画像有 release")
        .clone()
}

fn active_for<'a>(
    catalog: &'a crate::tools::repo_profile::ProfileCatalog,
    id: &str,
) -> ActiveProfile<'a> {
    let profile = catalog.get(id).expect("内置画像存在");
    ActiveProfile {
        id: &profile.id,
        title: &profile.title,
        release: profile.release.as_ref().expect("内置画像有 release"),
    }
}

#[test]
fn user_profile_next_steps_replace_notes_placeholder_and_fall_back() {
    let home = temp("profile-next-steps");
    fs::create_dir_all(home.join("profiles")).expect("建 profiles");
    fs::write(
        home.join("profiles/custom.toml"),
        "title = \"自定义\"\n[release]\ntag_supported = false\npublishes_pypi = false\n[[release.target]]\nkind = \"workspace\"\npath = \"Cargo.toml\"\n[release.next_steps]\npublish = [\"核对 {notes_rel} 的资产\"]\n",
    )
    .expect("写画像");
    let catalog = crate::tools::repo_profile::ProfileCatalog::load(&home).expect("加载画像");
    let profile = resolve_profile(&catalog, Path::new("."), Some("custom")).expect("选画像");
    assert_eq!(
        next_steps(&profile, Stage::Publish, "docs/releases/v1.2.3.md"),
        vec!["核对 docs/releases/v1.2.3.md 的资产"]
    );
    // 未配置的阶段退回通用兜底，而不是空白。
    assert_eq!(
        next_steps(&profile, Stage::Plan, "docs/releases/v1.2.3.md"),
        vec!["fcmd release --apply"]
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn checked_command_reports_timeout() {
    let root = temp("timeout");
    let mut command = if cfg!(windows) {
        let mut command = Command::new("ping");
        command.args(["-n", "6", "127.0.0.1"]);
        command
    } else {
        let mut command = Command::new("sleep");
        command.arg("5");
        command
    };
    let err = run_checked_with_timeout(&root, &mut command, "slow", Duration::from_millis(200))
        .expect_err("慢命令应超时");
    let text = err.to_string();
    assert!(text.contains("slow 超时"), "{text}");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn version_parses_and_bumps_patch() {
    let version = Version::parse("0.4.2").expect("解析版本");
    assert_eq!(version.next_patch().to_string(), "0.4.3");
    assert_eq!(Version::parse("v1.2.3"), Version::parse("1.2.3"));
    assert!(Version::parse("0.4").is_none());
    assert!(Version::parse("0.4.2-rc1").is_none());
    assert!(Version::parse("1.2.3.4").is_none());
}

#[test]
fn publish_targets_the_version_in_the_tree_not_the_next_patch() {
    let current = Version::parse("0.5.3").expect("版本");
    // `--apply` 成功后标记已清：补发要发 0.5.3，不能去找还不存在的 v0.5.4。
    assert_eq!(
        pick_target(Stage::Publish, None, current, None).expect("目标版本"),
        current
    );
    // 显式版本仍然优先：补某一次漏发的旧版本时用它。
    assert_eq!(
        pick_target(Stage::Publish, Some("0.5.2"), current, None).expect("目标版本"),
        Version::parse("0.5.2").expect("版本")
    );
    // 其余阶段照旧：默认下一个 patch；上次没跑完时沿用标记里的版本。
    assert_eq!(
        pick_target(Stage::Apply, None, current, None).expect("目标版本"),
        Version::parse("0.5.4").expect("版本")
    );
    let prepared = Version::parse("0.5.5").expect("版本");
    assert_eq!(
        pick_target(Stage::Apply, None, current, Some(prepared)).expect("目标版本"),
        prepared
    );
    assert!(pick_target(Stage::Plan, Some("x.y"), current, None).is_err());
}

#[test]
fn workspace_version_round_trips_with_crlf() {
    let text = "[workspace]\r\nmembers = []\r\n\r\n[workspace.package]\r\nversion = \"0.4.2\"\r\nedition = \"2024\"\r\n";
    assert_eq!(
        find_section_version(text, "[workspace.package]").as_deref(),
        Some("0.4.2")
    );
    let updated = replace_section_version(text, "[workspace.package]", "0.4.3");
    assert!(updated.contains("version = \"0.4.3\"\r\n"));
    assert!(updated.contains("edition = \"2024\""));
}

#[test]
fn inherited_package_version_is_not_a_literal() {
    let text = "[package]\nname = \"x\"\nversion.workspace = true\n";
    assert_eq!(find_section_version(text, "[package]"), None);
}

#[test]
fn json_version_replaces_only_the_value() {
    let text =
        "{\n  \"name\": \"speeda-desktop\",\n  \"version\": \"0.1.12\",\n  \"scripts\": {}\n}\n";
    let updated = replace_json_version(text, "0.1.13").expect("改写 JSON");
    assert!(updated.contains("\"version\": \"0.1.13\""));
    assert!(updated.contains("\"name\": \"speeda-desktop\""));
    let parsed: serde_json::Value = serde_json::from_str(&updated).expect("仍是合法 JSON");
    assert_eq!(parsed["version"], serde_json::json!("0.1.13"));
}

#[test]
fn lock_versions_only_touch_named_packages() {
    let text = "[[package]]\nname = \"other\"\nversion = \"9.9.9\"\n\n[[package]]\nname = \"fcmd-core\"\nversion = \"0.4.2\"\n";
    let (updated, changed) = replace_lock_versions(text, &["fcmd-core"], "0.4.3");
    assert_eq!(changed, vec!["fcmd-core"]);
    assert!(updated.contains("name = \"other\"\nversion = \"9.9.9\""));
    assert!(updated.contains("name = \"fcmd-core\"\nversion = \"0.4.3\""));
}

#[test]
fn lock_reader_ignores_dependency_entries() {
    let text = "[[package]]\nname = \"fcmd-cli\"\nversion = \"0.4.2\"\ndependencies = [\n \"fcmd-core\",\n]\n";
    let found = lock_packages(text);
    assert_eq!(found.get("fcmd-cli").map(String::as_str), Some("0.4.2"));
    assert!(!found.contains_key("fcmd-core"));
}

#[test]
fn skeleton_is_marked_until_filled() {
    let text = skeleton("v0.5.0");
    assert!(text.contains("# v0.5.0"));
    assert!(text.contains("## 升级说明"));
    assert!(text.contains(SKELETON_MARKER));
}

#[test]
fn dist_packages_keeps_only_the_current_version() {
    let root = temp("dist-version");
    fs::write(
        root.join("Cargo.toml"),
        "[workspace.package]\nversion = \"0.5.0\"\n",
    )
    .expect("写 Cargo.toml");
    let dist = root.join("dist");
    fs::create_dir_all(&dist).expect("建 dist");
    for name in [
        "fcmd-0.5.0-cp310-abi3-win_amd64.whl",
        "fcmd-0.5.0-x86_64-pc-windows-msvc.zip",
        "fcmd-0.5.0.tar.gz",
        "fcmd-0.4.4-x86_64-pc-windows-msvc.zip",
        "SHA256SUMS.txt",
    ] {
        fs::write(dist.join(name), "x").expect("写产物");
    }

    let names: Vec<String> = dist_packages(&root)
        .expect("列产物")
        .iter()
        .map(|path| file_label(path))
        .collect();
    assert_eq!(
        names,
        vec![
            "fcmd-0.5.0-cp310-abi3-win_amd64.whl".to_string(),
            "fcmd-0.5.0-x86_64-pc-windows-msvc.zip".to_string(),
            "fcmd-0.5.0.tar.gz".to_string(),
        ]
    );

    // 只剩旧版本时必须报错：算出空清单会让签名步骤签一份没有内容的校验和。
    for name in [
        "fcmd-0.5.0-cp310-abi3-win_amd64.whl",
        "fcmd-0.5.0-x86_64-pc-windows-msvc.zip",
        "fcmd-0.5.0.tar.gz",
    ] {
        fs::remove_file(dist.join(name)).expect("删产物");
    }
    assert!(dist_packages(&root).is_err());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn stale_archives_of_the_same_triple_are_removed() {
    let dir = temp("dist-stale");
    for name in [
        "fcmd-0.5.0-x86_64-pc-windows-msvc.zip",
        "fcmd-0.4.4-x86_64-pc-windows-msvc.zip",
        "fcmd-0.4.4.tar.gz",
    ] {
        fs::write(dir.join(name), "x").expect("写产物");
    }

    remove_files_ending_with(&dir, "-x86_64-pc-windows-msvc.zip").expect("清旧归档");

    let left: Vec<String> = fs::read_dir(&dir)
        .expect("读目录")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .collect();
    // 同后缀的旧 zip 被清掉；sdist 与它格式不同，不能跟着删。
    assert_eq!(left, vec!["fcmd-0.4.4.tar.gz".to_string()]);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn status_rows_mark_three_places_independently() {
    let version = Version::parse("0.5.2").expect("版本");
    let expected = expected_release_assets(&version);
    let pypi_expected = expected_pypi_files(&version);
    let local = vec!["fcmd-0.5.2-cp310-abi3-win_amd64.whl".to_string()];
    let release = vec![
        "fcmd-0.5.2-cp310-abi3-musllinux_1_2_x86_64.whl".to_string(),
        "SHA256SUMS.txt".to_string(),
    ];
    let pypi = vec!["fcmd-0.5.2-cp310-abi3-musllinux_1_2_x86_64.whl".to_string()];

    let rows = build_status_rows(&expected, &pypi_expected, &local, &release, &pypi);
    assert_eq!(rows.len(), expected.len());

    let win = rows
        .iter()
        .find(|row| row.name.ends_with("win_amd64.whl"))
        .expect("有 win wheel");
    // 本机建过、Release 还没挂、PyPI 还没传：三列各算各的。
    assert!(win.local);
    assert!(!win.release);
    assert_eq!(win.pypi, Some(false));

    let musl = rows
        .iter()
        .find(|row| row.name.contains("musllinux"))
        .expect("有 musl wheel");
    assert!(!musl.local);
    assert!(musl.release);
    assert_eq!(musl.pypi, Some(true));

    // 校验和不上 PyPI：第三列是 None，不能用 false 冒充「缺」。
    let sums = rows
        .iter()
        .find(|row| row.name == "SHA256SUMS.txt")
        .expect("有校验和");
    assert_eq!(sums.pypi, None);
}

#[test]
fn status_table_lists_every_expected_artifact() {
    let version = Version::parse("0.5.2").expect("版本");
    let rows = build_status_rows(
        &expected_release_assets(&version),
        &expected_pypi_files(&version),
        &[],
        &[],
        &[],
    );
    let text = render_status("v0.5.2", "dist", &rows);
    assert!(text.contains("fcmd-0.5.2-cp310-abi3-manylinux_2_34_aarch64.whl"));
    assert!(text.contains("SHA256SUMS-windows.txt.minisig"));
    // 十五项一件不少，且每行都是三个格子（本地 / Release / PyPI）。
    assert_eq!(rows.len(), 15);
    assert_eq!(
        text.lines()
            .filter(|line| line.contains('✓') || line.contains('·'))
            .count(),
        15
    );
}

#[test]
fn local_dist_names_lists_every_file_in_dist() {
    let root = temp("status-local");
    let dist = root.join("dist");
    fs::create_dir_all(&dist).expect("建 dist");
    for name in [
        "fcmd-0.5.2-cp310-abi3-win_amd64.whl",
        "fcmd-0.5.2.tar.gz",
        "fcmd-0.5.1-cp310-abi3-win_amd64.whl",
        "SHA256SUMS-windows.txt",
    ] {
        fs::write(dist.join(name), "x").expect("写产物");
    }
    // 不做版本过滤：校验和没有版本前缀，按前缀筛会把它漏掉。
    let mut names = local_dist_names(&root);
    names.sort();
    assert_eq!(
        names,
        vec![
            "SHA256SUMS-windows.txt".to_string(),
            "fcmd-0.5.1-cp310-abi3-win_amd64.whl".to_string(),
            "fcmd-0.5.2-cp310-abi3-win_amd64.whl".to_string(),
            "fcmd-0.5.2.tar.gz".to_string(),
        ]
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn assets_to_fetch_refreshes_checksum_files_from_release() {
    let version = Version::parse("0.5.12").expect("版本");
    let expected = expected_release_assets(&version);
    let local = vec![
        "fcmd-0.5.12-cp310-abi3-win_amd64.whl".to_string(),
        "SHA256SUMS.txt".to_string(),
        "SHA256SUMS-windows.txt".to_string(),
        "SHA256SUMS-windows.txt.minisig".to_string(),
        "RELEASE_NOTES.md".to_string(),
    ];
    let fetch = assets_to_fetch(&expected, &local);
    // 本地已有的同名版本产物不重复下载。
    assert!(!fetch.contains(&"fcmd-0.5.12-cp310-abi3-win_amd64.whl".to_string()));
    // 上一版残留的同名校验和必须重新取回，避免拿旧清单校验新产物。
    assert!(fetch.contains(&"SHA256SUMS.txt".to_string()));
    assert!(fetch.contains(&"SHA256SUMS-windows.txt".to_string()));
    assert!(fetch.contains(&"SHA256SUMS-windows.txt.minisig".to_string()));
    // 说明文档不进入取回集合。
    assert!(!fetch.contains(&"RELEASE_NOTES.md".to_string()));
}

#[test]
fn publish_plan_waits_for_tag_pipelines_and_release_before_pypi() {
    let catalog = builtin_catalog();
    let version = Version::parse("1.2.3").expect("版本");
    let steps = publish_steps_planned(&active_for(&catalog, "fcmd"), &version);
    let ids = steps.iter().map(|step| step.id).collect::<Vec<_>>();
    // 顺序即契约：先等 4 条 tag 流水线全绿，再等/校验 Release 附件，最后一次性写 PyPI。
    assert_eq!(ids, vec!["release-ci", "collect", "pypi", "verify"]);
    let ci = steps
        .iter()
        .find(|step| step.id == "release-ci")
        .expect("release-ci 步");
    assert!(ci.detail.contains("release-linux"));
    assert!(ci.detail.contains("release-windows"));
    let collect = steps
        .iter()
        .find(|step| step.id == "collect")
        .expect("collect 步");
    assert!(collect.detail.contains("15 个附件"));
    let pypi = steps
        .iter()
        .find(|step| step.id == "pypi")
        .expect("pypi 步");
    assert!(pypi.detail.contains("5 个文件"));
}

#[test]
fn push_gate_passes_when_all_expected_contexts_succeed_or_skip() {
    let statuses = vec![
        serde_json::json!({"context":"cnb/push/pipeline-1(ci-governance)","state":"success","target_url":"u1","updated_at":"t1"}),
        serde_json::json!({"context":"cnb/push/pipeline-2(ci-static)","state":"success","target_url":"u2","updated_at":"t1"}),
        serde_json::json!({"context":"cnb/push/pipeline-3(ci-test)","state":"success","target_url":"u3","updated_at":"t1"}),
        serde_json::json!({"context":"cnb/push/pipeline-4(ci-python)","state":"skipped","target_url":"u4","updated_at":"t1"}),
        serde_json::json!({"context":"cnb/tag_push/pipeline-1(release-linux)","state":"failure","target_url":"x","updated_at":"t1"}),
    ];
    const FCMD_PUSH_GATES: &[&str] = &["ci-governance", "ci-static", "ci-test", "ci-python"];
    assert_eq!(
        gate_state(&statuses, PipelineKind::Push, FCMD_PUSH_GATES),
        GateState::Passed
    );
}

#[test]
fn push_gate_waits_for_pending_and_missing_contexts() {
    let statuses = vec![
        serde_json::json!({"context":"cnb/push/pipeline-1(ci-governance)","state":"success","updated_at":"t1"}),
        serde_json::json!({"context":"cnb/push/pipeline-2(ci-static)","state":"pending","updated_at":"t1"}),
    ];
    assert_eq!(
        gate_state(
            &statuses,
            PipelineKind::Push,
            &["ci-governance", "ci-static", "ci-test", "ci-python"]
        ),
        GateState::Pending(vec![
            "ci-static".to_string(),
            "ci-test".to_string(),
            "ci-python".to_string(),
        ])
    );
}

#[test]
fn failed_remote_gate_names_context_and_log_url() {
    let statuses = vec![
        serde_json::json!({"context":"cnb/push/pipeline-1(ci-governance)","state":"success","updated_at":"t1"}),
        serde_json::json!({"context":"cnb/push/pipeline-2(ci-static)","state":"success","updated_at":"t1"}),
        serde_json::json!({"context":"cnb/push/pipeline-3(ci-test)","state":"failure","target_url":"https://cnb.cool/log/3","updated_at":"t2"}),
        serde_json::json!({"context":"cnb/push/pipeline-4(ci-python)","state":"success","updated_at":"t1"}),
    ];
    match gate_state(
        &statuses,
        PipelineKind::Push,
        &["ci-governance", "ci-static", "ci-test", "ci-python"],
    ) {
        GateState::Failed(failed) => {
            assert_eq!(failed.len(), 1);
            assert_eq!(failed[0].name, "ci-test");
            assert_eq!(failed[0].state, "failure");
            assert_eq!(failed[0].url, "https://cnb.cool/log/3");
        }
        other => panic!("失败状态应被识别：{other:?}"),
    }
}

#[test]
fn tag_gate_requires_all_four_release_pipelines() {
    let statuses = vec![
        serde_json::json!({"context":"cnb/tag_push/pipeline-1(release-linux)","state":"success","updated_at":"t1"}),
        serde_json::json!({"context":"cnb/tag_push/pipeline-2(release-aarch64)","state":"success","updated_at":"t1"}),
        serde_json::json!({"context":"cnb/tag_push/pipeline-3(release-musllinux)","state":"success","updated_at":"t1"}),
        serde_json::json!({"context":"cnb/tag_push/pipeline-4(release-windows)","state":"error","target_url":"https://cnb.cool/log/4","updated_at":"t1"}),
    ];
    match gate_state(
        &statuses,
        PipelineKind::Tag,
        &[
            "release-linux",
            "release-aarch64",
            "release-musllinux",
            "release-windows",
        ],
    ) {
        GateState::Failed(failed) => {
            assert_eq!(failed[0].name, "release-windows");
            assert_eq!(failed[0].state, "error");
        }
        other => panic!("tag 流水线失败应被识别：{other:?}"),
    }
}

#[test]
fn cross_target_helpers_resolve_and_reject_unknown_triples() {
    let host = "x86_64-unknown-linux-gnu";
    assert_eq!(resolve_target(host, None), host);
    assert_eq!(resolve_target(host, Some(" ")), host);
    assert_eq!(
        resolve_target(host, Some("x86_64-pc-windows-msvc")),
        "x86_64-pc-windows-msvc"
    );
    assert!(!is_cross_compile(host, host));
    assert!(is_cross_compile(host, "x86_64-pc-windows-msvc"));
    assert_eq!(
        archive_spec("x86_64-pc-windows-msvc").expect("Windows 归档"),
        ("fcmd.exe", "zip")
    );
    assert_eq!(
        archive_spec("x86_64-unknown-linux-gnu").expect("Linux 归档"),
        ("fcmd", "tar.gz")
    );
    assert!(archive_spec("aarch64-unknown-linux-gnu").is_err());
}

#[test]
fn checksum_verification_catches_tampering() {
    let root = temp("checksum-verify");
    let dist = root.join("dist");
    fs::create_dir_all(&dist).expect("建 dist");
    let wheel = dist.join("fcmd-1.0.0-cp310-abi3-win_amd64.whl");
    fs::write(&wheel, b"hello").expect("写文件");
    let hash = sha256_file(&wheel).expect("算哈希");
    for name in [
        "SHA256SUMS.txt",
        "SHA256SUMS-aarch64.txt",
        "SHA256SUMS-musllinux.txt",
    ] {
        fs::write(dist.join(name), "").expect("写空清单");
    }
    fs::write(
        dist.join("SHA256SUMS-windows.txt"),
        format!("{hash}  fcmd-1.0.0-cp310-abi3-win_amd64.whl\n"),
    )
    .expect("写清单");

    let version = Version::parse("1.0.0").expect("版本");
    verify_checksums(&root, &version).expect("校验应通过");

    // 改一个字节就要挡住：PyPI 不允许覆盖同版本，坏字节发上去就收不回来了。
    fs::write(&wheel, b"hellO").expect("改文件");
    assert!(verify_checksums(&root, &version).is_err());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn checksum_parse_ignores_noise() {
    assert!(parse_checksums("# 注释\n\nnot-a-hash  file.whl\ntoo-short  x").is_empty());
    let line = format!("{}  fcmd-1.0.0.tar.gz\n", "a".repeat(64));
    assert_eq!(
        parse_checksums(&line),
        vec![("a".repeat(64), "fcmd-1.0.0.tar.gz".to_string())]
    );
}

fn commit(sha: &str, kind: &str, scope: Option<&str>, summary: &str, breaking: bool) -> CommitItem {
    CommitItem {
        sha: sha.to_string(),
        kind: kind.to_string(),
        scope: scope.map(str::to_string),
        summary: summary.to_string(),
        breaking,
    }
}

#[test]
fn conventional_subject_splits_scope_and_breaking() {
    let (kind, scope, summary, breaking) =
        split_subject("feat(cli)!: 移除 --old").expect("应识别约定式提交");
    assert_eq!(kind, "feat");
    assert_eq!(scope.as_deref(), Some("cli"));
    assert_eq!(summary, "移除 --old");
    assert!(breaking);

    let (kind, scope, _, breaking) = split_subject("docs: 补说明").expect("无 scope 也应识别");
    assert_eq!(kind, "docs");
    assert_eq!(scope, None);
    assert!(!breaking);

    assert!(split_subject("~ignore").is_none());
    assert!(split_subject("feat(): 空 scope").is_none());
    assert!(split_subject("feat: ").is_none());
    assert!(has_breaking_footer("正文\n\nBREAKING CHANGE: 改了契约\n"));
}

#[test]
fn draft_notes_groups_commits_and_marks_review() {
    let draft = Draft {
        range: "v0.4.2..HEAD".to_string(),
        shallow: false,
        items: vec![
            commit("aaaaaaa", "feat", Some("cli"), "新增 X", false),
            commit("bbbbbbb", "fix", Some("git"), "修 Y", false),
            commit("ccccccc", "docs", Some("adr"), "回填 Z", false),
            commit("ddddddd", "", None, "~ignore", false),
        ],
    };
    let text = draft_notes("v0.5.0", &draft);
    assert!(text.contains("# v0.5.0"));
    assert!(text.contains("共 4 条提交"));
    assert!(text.contains("- **cli**：新增 X（`aaaaaaa`）"));
    assert!(text.contains("- **git**：修 Y（`bbbbbbb`）"));
    assert!(text.contains("## 维护"));
    assert!(text.contains("共 1 项"));
    assert!(!text.contains("**adr**"));
    assert!(text.contains("## 其他改动"));
    assert!(text.contains("~ignore（`ddddddd`）"));
    assert!(text.contains("- 无破坏性变更。"));
    assert!(text.contains("fcmd:release-draft items=4 range=v0.4.2..HEAD"));
}

#[test]
fn draft_notes_lists_breaking_changes_separately() {
    let draft = Draft {
        range: "v0.4.2..HEAD".to_string(),
        shallow: false,
        items: vec![commit("aaaaaaa", "feat", Some("cli"), "移除 --old", true)],
    };
    let text = draft_notes("v0.5.0", &draft);
    let upgrade = text.split("## 升级说明").nth(1).expect("缺少升级说明段落");
    assert!(upgrade.contains("**cli**：移除 --old"));
    assert!(!upgrade.contains("无破坏性变更"));
}

#[test]
fn draft_file_is_reported_until_marker_removed() {
    let dir = temp("notes-draft-state");
    let path = dir.join("v0.5.0.md");
    let draft = Draft {
        range: "v0.4.2..HEAD".to_string(),
        shallow: false,
        items: vec![
            commit("aaaaaaa", "feat", None, "新增 X", false),
            commit("bbbbbbb", "fix", None, "修 Y", false),
        ],
    };
    fs::write(&path, draft_notes("v0.5.0", &draft)).expect("写草稿");
    assert_eq!(
        notes_state(&path).expect("读状态"),
        NotesState::Draft { items: 2 }
    );

    let text = fs::read_to_string(&path).expect("读草稿");
    fs::write(&path, text.replace(DRAFT_MARKER, "")).expect("去掉标记");
    assert_eq!(notes_state(&path).expect("读状态"), NotesState::Filled);
}

#[test]
fn release_commit_is_filtered_from_draft() {
    let item = parse_record("abc1234\u{1f}chore(release): v0.4.3\u{1f}").expect("解析记录");
    assert!(item.is_release_commit());
    let feat = parse_record("abc1234\u{1f}feat(cli): 新增 X\u{1f}\n").expect("解析记录");
    assert!(!feat.is_release_commit());
    assert_eq!(feat.section(), Section::Feature);
}

#[test]
fn detects_fcmd_layout() {
    let root = temp("detect-fcmd");
    fs::create_dir_all(root.join("crates/fcmd-core")).expect("建 crate 目录");
    fs::write(
        root.join("crates/fcmd-core/Cargo.toml"),
        "[package]\nname = \"fcmd-core\"\n",
    )
    .expect("写 crate");
    fs::write(root.join("pyproject.toml"), "[project]\nname = \"fcmd\"\n").expect("写 pyproject");
    fs::write(
        root.join("Cargo.toml"),
        "[workspace.package]\nversion = \"0.4.2\"\n",
    )
    .expect("写 Cargo.toml");
    let catalog = builtin_catalog();
    let detected = catalog.select(&root, None).expect("识别 fcmd");
    assert_eq!(detected.id, "fcmd");
}

#[test]
fn detects_speeda_layout() {
    let root = temp("detect-speeda");
    fs::create_dir_all(root.join("apps/desktop/src-tauri")).expect("建桌面目录");
    fs::create_dir_all(root.join("crates/core")).expect("建 core 目录");
    fs::write(root.join("apps/desktop/src-tauri/tauri.conf.json"), "{}\n").expect("写 tauri");
    fs::write(
        root.join("crates/core/Cargo.toml"),
        "[package]\nname = \"speeda-core\"\n",
    )
    .expect("写 core");
    let catalog = builtin_catalog();
    let detected = catalog.select(&root, None).expect("识别 speeda");
    assert_eq!(detected.id, "speeda");
}

#[test]
fn sync_updates_fcmd_versions_and_lock() {
    let root = temp("sync-fcmd");
    fs::write(
        root.join("Cargo.toml"),
        "[workspace.package]\nversion = \"0.4.2\"\n",
    )
    .expect("写 Cargo.toml");
    fs::write(
        root.join("Cargo.lock"),
        "[[package]]\nname = \"fcmd-core\"\nversion = \"0.4.2\"\n",
    )
    .expect("写 Cargo.lock");

    let current = Version::parse("0.4.2").expect("current");
    let next = Version::parse("0.4.3").expect("next");
    let profile = builtin_release("fcmd");
    for item in &profile.targets {
        assert!(sync_target(&root, item, &current, &next).expect("同步"));
    }
    verify_versions(&root, &profile, &next).expect("同步后一致");
    let lock = fs::read_to_string(root.join("Cargo.lock")).expect("读 Cargo.lock");
    assert!(lock.contains("version = \"0.4.3\""));
}

/// v0.5.0 的 musllinux 流水线在 wait-release 上红：Alpine 镜像里没有 git，
/// 而 `--ci wait` / `--ci verify-release` 每次都去 `git remote get-url`。
/// slug 与令牌都由平台注入时，一次 git 都不该调。
#[test]
fn cnb_context_skips_git_when_env_is_complete() {
    let env = CnbEnv::new(
        Some("gkzhou/fcmd".to_string()),
        Some("cnb-token".to_string()),
        Some("https://api.cnb.cool".to_string()),
    );
    let ctx = cnb_context_from(
        env,
        || panic!("环境变量齐备时不该读 git 远端"),
        |_| panic!("环境变量齐备时不该读 git 凭据"),
    )
    .expect("拼上下文");
    assert_eq!(ctx.slug, "gkzhou/fcmd");
    assert_eq!(ctx.api, "https://api.cnb.cool");
    assert_eq!(ctx.token.as_deref(), Some("cnb-token"));
}

/// 环境变量缺项时才回落到 git：这是本机 `--publish` 的路径，不能因为上面的捷径失效。
#[test]
fn cnb_context_falls_back_to_git_remote() {
    let env = CnbEnv::new(None, None, None);
    let ctx = cnb_context_from(
        env,
        || Ok("https://cnb.cool/gkzhou/fcmd.git".to_string()),
        |url| Some(format!("token-for-{url}")),
    )
    .expect("拼上下文");
    assert_eq!(ctx.slug, "gkzhou/fcmd");
    assert_eq!(ctx.api, "https://api.cnb.cool");
    assert_eq!(
        ctx.token.as_deref(),
        Some("token-for-https://cnb.cool/gkzhou/fcmd.git")
    );
}

#[test]
fn cnb_context_rejects_non_cnb_remote() {
    let env = CnbEnv::new(None, Some("cnb-token".to_string()), None);
    let err = cnb_context_from(
        env,
        || Ok("https://github.com/gkzhou/fcmd.git".to_string()),
        |_| None,
    )
    .expect_err("非 cnb.cool 远端应报前置条件失败");
    assert!(err.to_string().contains("不是 cnb.cool"), "{err}");
}

#[test]
fn cnb_context_local_rejects_non_cnb_remote_even_with_complete_env() {
    let env = CnbEnv::new(
        Some("gkzhou/fcmd".to_string()),
        Some("cnb-token".to_string()),
        None,
    );
    let err = cnb_context_local(
        env,
        || Ok("file:///tmp/not-cnb.git".to_string()),
        |_| panic!("非 cnb 远端不该再读凭据"),
    )
    .expect_err("本机发版不能被环境变量绕过远端校验");
    assert!(err.to_string().contains("不是 cnb.cool"), "{err}");
}

#[test]
fn cnb_context_local_rejects_env_slug_mismatch() {
    let env = CnbEnv::new(
        Some("other/repo".to_string()),
        Some("cnb-token".to_string()),
        None,
    );
    let err = cnb_context_local(
        env,
        || Ok("https://cnb.cool/gkzhou/fcmd.git".to_string()),
        |_| None,
    )
    .expect_err("环境变量指向别的仓库应报错");
    assert!(err.to_string().contains("不一致"), "{err}");
}

#[test]
fn cnb_context_local_uses_remote_slug_and_env_token_when_matching() {
    let env = CnbEnv::new(
        Some("gkzhou/fcmd".to_string()),
        Some("cnb-token".to_string()),
        None,
    );
    let ctx = cnb_context_local(
        env,
        || Ok("https://cnb.cool/gkzhou/fcmd.git".to_string()),
        |_| panic!("环境变量已有令牌时不该读 git 凭据"),
    )
    .expect("远端与环境变量一致");
    assert_eq!(ctx.slug, "gkzhou/fcmd");
    assert_eq!(ctx.token.as_deref(), Some("cnb-token"));
}

#[test]
fn cnb_env_drops_blank_values() {
    let env = CnbEnv::new(Some(" ".to_string()), Some(String::new()), None);
    assert!(env.slug.is_none(), "空白 slug 不能当成有效值");
    assert!(env.token.is_none(), "空令牌不能当成有效值");
}

#[test]
fn installer_asset_action_is_idempotent_and_conflicts_by_default() {
    let local = "ABCDEF0123456789";
    // 缺失：上传；同哈希（忽略大小写）：跳过。
    assert_eq!(
        decide_asset_action(local, None, false),
        AssetAction::Upload
    );
    assert_eq!(
        decide_asset_action(local, Some("abcdef0123456789"), false),
        AssetAction::Skip
    );
    // 同名异哈希：默认冲突，只有显式 replace 才替换。
    assert_eq!(
        decide_asset_action(local, Some("ffff"), false),
        AssetAction::Conflict
    );
    assert_eq!(
        decide_asset_action(local, Some("ffff"), true),
        AssetAction::Upload
    );
}

#[test]
fn release_asset_hashes_uses_sha256_values_only() {
    let release = serde_json::json!({
        "assets": [
            {"name": "a.exe", "hash_algo": "sha256", "hash_value": "aa"},
            {"name": "b.exe", "hash_algo": "md5", "hash_value": "bb"},
            {"name": "c.exe"}
        ]
    });
    let hashes = release_asset_hashes(&release);
    assert_eq!(hashes.get("a.exe").map(String::as_str), Some("aa"));
    // 非 sha256 / 没有哈希按空串处理，不会被误判成「同哈希」而跳过。
    assert_eq!(hashes.get("b.exe").map(String::as_str), Some(""));
    assert_eq!(hashes.get("c.exe").map(String::as_str), Some(""));
}

fn write_installer_fixture(root: &Path, version: &Version, installer: &InstallerDef) {
    let dir = root.join(&installer.dir);
    fs::create_dir_all(&dir).expect("建 release 目录");
    let files = expected_installer_files(version, installer);
    let mut lines = Vec::new();
    for name in &files {
        let path = dir.join(name);
        fs::write(&path, format!("payload {name}")).expect("写安装包");
        let hash = sha256_file(&path).expect("算哈希");
        lines.push(format!("{hash}  {name}"));
    }
    lines.sort();
    let manifest_name = installer_manifest_name(version, installer);
    fs::write(dir.join(&manifest_name), lines.join("\n") + "\n").expect("写清单");
}

#[test]
fn installer_artifacts_validate_names_order_and_hashes() {
    let wslman = builtin_release("wslman");
    let installer = wslman.installer.as_ref().expect("wslman 有 installer");
    let version = Version::parse("1.2.3").expect("版本");
    let root = temp("installer-ok");
    write_installer_fixture(&root, &version, installer);
    let verified = validate_installer_artifacts(&root, &version, installer).expect("应校验通过");
    let names: Vec<&str> = verified.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, expected_installer_files(&version, installer));
    assert!(expected_installer_assets(&version, installer).ends_with(&["SHA256SUMS.txt".to_string()]));
    let mut signed = installer.clone();
    signed.sign_manifest = true;
    assert!(expected_installer_assets(&version, &signed).ends_with(&[
        "SHA256SUMS.txt".to_string(),
        "SHA256SUMS.txt.minisig".to_string()
    ]));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn installer_artifacts_missing_is_precondition() {
    let wslman = builtin_release("wslman");
    let installer = wslman.installer.as_ref().expect("wslman 有 installer");
    let version = Version::parse("1.2.3").expect("版本");
    let root = temp("installer-missing");
    write_installer_fixture(&root, &version, installer);
    let setup = expected_installer_files(&version, installer)
        .into_iter()
        .find(|name| name.contains("-setup"))
        .expect("有 setup 名");
    fs::remove_file(root.join(&installer.dir).join(&setup)).expect("删 setup");
    let err = validate_installer_artifacts(&root, &version, installer).expect_err("缺产物应报错");
    assert_eq!(err.code(), Some("release.artifact-missing"));
    assert_eq!(err.exit_code().as_i32(), 3);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn installer_artifacts_hash_and_manifest_mismatch_are_check_failed() {
    let wslman = builtin_release("wslman");
    let installer = wslman.installer.as_ref().expect("wslman 有 installer");
    let version = Version::parse("1.2.3").expect("版本");
    // 篡改字节：清单与哈希对不上。
    let root = temp("installer-hash");
    write_installer_fixture(&root, &version, installer);
    let setup = expected_installer_files(&version, installer)
        .into_iter()
        .find(|name| name.contains("-setup"))
        .expect("有 setup 名");
    fs::write(root.join(&installer.dir).join(&setup), "tampered").expect("篡改");
    let err = validate_installer_artifacts(&root, &version, installer).expect_err("哈希不符应报错");
    assert_eq!(err.code(), Some("release.artifact-mismatch"));
    assert_eq!(err.exit_code().as_i32(), 5);
    let _ = fs::remove_dir_all(&root);

    // 清单多写一个不存在的文件：名称集合不一致。
    let root = temp("installer-manifest");
    write_installer_fixture(&root, &version, installer);
    let manifest_path = root.join(&installer.dir).join(installer_manifest_name(&version, installer));
    let mut text = fs::read_to_string(&manifest_path).expect("读清单");
    text.push_str(
        "0000000000000000000000000000000000000000000000000000000000000000  WSLMan_1.2.3_x64-extra.exe\n",
    );
    fs::write(&manifest_path, text).expect("写清单");
    let err = validate_installer_artifacts(&root, &version, installer).expect_err("清单多项应报错");
    assert_eq!(err.code(), Some("release.artifact-mismatch"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn installer_setup_over_size_limit_is_check_failed() {
    let version = Version::parse("1.2.3").expect("版本");
    let wslman = builtin_release("wslman");
    let tiny = InstallerDef {
        dir: "release".to_string(),
        manifest: "SHA256SUMS.txt".to_string(),
        max_size: 4,
        max_size_contains: "-setup".to_string(),
        files: wslman
            .installer
            .as_ref()
            .expect("installer")
            .files
            .clone(),
        package: vec!["pwsh".to_string()],
        artifacts: Vec::new(),
        sign_manifest: false,
    };
    let root = temp("installer-size");
    write_installer_fixture(&root, &version, &tiny);
    let err = validate_installer_artifacts(&root, &version, &tiny).expect_err("setup 超限应报错");
    assert_eq!(err.code(), Some("release.artifact-mismatch"));
    assert!(err.to_string().contains("体积超限"), "{err}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn wslman_publish_plan_waits_for_tag_gate_then_uploads_and_verifies() {
    let catalog = builtin_catalog();
    let version = Version::parse("1.2.3").expect("版本");
    let steps = publish_steps_planned(&active_for(&catalog, "wslman"), &version);
    let ids = steps.iter().map(|step| step.id).collect::<Vec<_>>();
    assert_eq!(ids, vec!["release-ci", "upload", "verify-assets"]);
    let ci = &steps[0];
    assert!(ci.detail.contains("release-check · 只读"), "{}", ci.detail);
    let upload = &steps[1];
    assert!(upload.detail.contains("3 个"), "{}", upload.detail);
    assert!(upload.detail.contains("SHA256SUMS.txt"), "{}", upload.detail);
}

#[test]
fn fcmd_asset_paths_prefers_dist_and_falls_back_to_root() {
    let version = Version::parse("0.1.0").expect("版本");
    let expected = expected_release_assets(&version);
    let root = temp("fcmd-assets-path");
    let dist = root.join("dist");
    fs::create_dir_all(&dist).expect("建 dist");
    fs::create_dir_all(root.join("docs/releases")).expect("建说明目录");
    fs::write(root.join("README.md"), "readme").expect("写 README");
    fs::write(root.join("docs/releases/v0.1.0.md"), "notes").expect("写说明");
    for name in &expected {
        if name == "README.md" || name == "RELEASE_NOTES.md" {
            continue;
        }
        if name == "SHA256SUMS-windows.txt.minisig" {
            // `--ci sign` 把签名写在仓库根，补发允许从根兜底。
            fs::write(root.join(name), name).expect("写根签名");
        } else {
            fs::write(dist.join(name), name).expect("写 dist 附件");
        }
    }
    let paths = fcmd_asset_paths(&root, "v0.1.0", &expected).expect("路径齐全");
    assert_eq!(paths.len(), expected.len());
    assert_eq!(
        paths.get("RELEASE_NOTES.md").map(PathBuf::as_path),
        Some(root.join("docs/releases/v0.1.0.md").as_path())
    );
    assert_eq!(
        paths.get("README.md").map(PathBuf::as_path),
        Some(root.join("README.md").as_path())
    );
    assert_eq!(
        paths
            .get("SHA256SUMS-windows.txt.minisig")
            .map(PathBuf::as_path),
        Some(root.join("SHA256SUMS-windows.txt.minisig").as_path())
    );
    assert_eq!(
        paths
            .get(&format!("fcmd-{version}-cp310-abi3-win_amd64.whl"))
            .map(PathBuf::as_path),
        Some(dist.join(format!("fcmd-{version}-cp310-abi3-win_amd64.whl")).as_path())
    );

    // 少任何一个期望附件都退 3（`release.artifact-missing`），不带着残缺集合去上传。
    fs::remove_file(root.join("README.md")).expect("删 README");
    let err = fcmd_asset_paths(&root, "v0.1.0", &expected).expect_err("缺 README 应报错");
    assert_eq!(err.code(), Some("release.artifact-missing"));
    assert_eq!(err.exit_code().as_i32(), 3);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn signed_installer_plan_counts_manifest_and_signature() {
    let catalog = builtin_catalog();
    let wslman = catalog.get("wslman").expect("wslman");
    let mut release = wslman.release().expect("release").clone();
    let mut installer = release.installer.clone().expect("installer");
    installer.sign_manifest = true;
    release.installer = Some(installer);
    let profile = ActiveProfile {
        id: &wslman.id,
        title: &wslman.title,
        release: &release,
    };
    let version = Version::parse("1.2.3").expect("版本");
    let steps = publish_steps_planned(&profile, &version);
    let upload = steps
        .iter()
        .find(|step| step.id == "upload")
        .expect("upload");
    assert!(upload.detail.contains("4 个"), "{}", upload.detail);
    assert!(upload.detail.contains("SHA256SUMS.txt.minisig"), "{}", upload.detail);
}

#[test]
fn installer_template_suffix_keeps_x64_manifest_and_splits_other_arches() {
    let version = Version::parse("1.2.3").expect("版本");
    assert_eq!(
        expand_installer_template("SHA256SUMS{arch_suffix}.txt", &version, "x64"),
        "SHA256SUMS.txt"
    );
    assert_eq!(
        expand_installer_template("SHA256SUMS{arch_suffix}.txt", &version, "arm64"),
        "SHA256SUMS-arm64.txt"
    );
    assert_eq!(
        expand_installer_template("App_{version}_{arch}{arch_suffix}.exe", &version, "x64"),
        "App_1.2.3_x64.exe"
    );
    assert_eq!(
        expand_installer_template("App_{version}_{arch}{arch_suffix}.exe", &version, "arm64"),
        "App_1.2.3_arm64-arm64.exe"
    );

    let wslman = builtin_release("wslman");
    let installer = wslman.installer.as_ref().expect("wslman installer");
    let arch = host_arch_label();
    let expected_manifest = if arch == "x64" {
        "SHA256SUMS.txt".to_string()
    } else {
        format!("SHA256SUMS-{arch}.txt")
    };
    assert_eq!(installer_manifest_name(&version, installer), expected_manifest);
    let assets = expected_installer_assets(&version, installer);
    assert_eq!(assets.last(), Some(&expected_manifest));
    assert!(assets.contains(&format!("WSLMan_{version}_{arch}-setup.exe")));
}

#[test]
fn upload_detail_names_added_replaced_and_skipped_assets() {
    let setup = "WSLMan_1.2.3_x64-setup.exe".to_string();
    let portable = "WSLMan_1.2.3_x64-portable.zip".to_string();
    let manifest = "SHA256SUMS.txt".to_string();
    let text = format_asset_upload_detail(
        std::slice::from_ref(&setup),
        std::slice::from_ref(&setup),
        &[portable.clone(), manifest.clone()],
    );
    assert_eq!(
        text,
        format!("替换 1 个（{setup}）；跳过 2 个同哈希（{portable}、{manifest}）")
    );
    assert_eq!(
        format_asset_upload_detail(&[], &[], &[setup.clone(), portable.clone()]),
        format!("全部跳过：2 个附件哈希一致（{setup}、{portable}）")
    );
    assert_eq!(
        format_asset_upload_detail(std::slice::from_ref(&setup), &[], &[]),
        format!("补传 1 个（{setup}）")
    );
}
