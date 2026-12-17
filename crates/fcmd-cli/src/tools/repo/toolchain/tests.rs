use super::*;
use crate::tools::repo_profile::RepoProfile;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fcmd-toolchain-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录");
    dir
}

#[test]
fn extracts_version_from_noisy_lines() {
    assert_eq!(
        first_version("git version 2.53.0.windows.2").as_deref(),
        Some("2.53.0")
    );
    assert_eq!(first_version("GNU Make 3.81").as_deref(), Some("3.81"));
    assert_eq!(first_version("v25.2.1").as_deref(), Some("25.2.1"));
    assert_eq!(
        first_version("5.1.26100.10248").as_deref(),
        Some("5.1.26100.10248")
    );
    assert_eq!(
        first_version("bash version 5.2.37(1)-release").as_deref(),
        Some("5.2.37")
    );
    assert_eq!(first_version("no digits here"), None);
}

#[test]
fn compares_versions_by_first_three_parts() {
    assert!(version_at_least("5.2.37", "4.0"));
    assert!(version_at_least("22.19.0", "22.19"));
    assert!(!version_at_least("3.80", "3.81"));
    assert!(version_at_least("3.81", "3.81"));
    assert!(!version_at_least("1.99", "1.100"));
    assert!(version_at_least("1.100.0", "1.90"));
}

#[test]
fn scope_covers_narrower_stages() {
    assert!(Scope::All.covers(Scope::Release));
    assert!(Scope::Release.covers(Scope::Build));
    assert!(Scope::Build.covers(Scope::Core));
    assert!(!Scope::Core.covers(Scope::Build));
    assert!(!Scope::Build.covers(Scope::Release));
}

#[test]
fn detects_speeda_before_fcmd() {
    let root = temp("detect-speeda");
    std::fs::create_dir_all(root.join("apps/desktop/src-tauri")).unwrap();
    std::fs::create_dir_all(root.join("crates/core")).unwrap();
    std::fs::write(root.join("apps/desktop/src-tauri/tauri.conf.json"), "{}").unwrap();
    std::fs::write(root.join("crates/core/Cargo.toml"), "[package]\n").unwrap();
    assert_eq!(RepoProfile::detect(&root), Some(RepoProfile::Speeda));
}

#[test]
fn detects_fcmd_layout() {
    let root = temp("detect-fcmd");
    std::fs::create_dir_all(root.join("crates/fcmd-core")).unwrap();
    std::fs::write(root.join("crates/fcmd-core/Cargo.toml"), "[package]\n").unwrap();
    std::fs::write(root.join("pyproject.toml"), "[project]\n").unwrap();
    assert_eq!(RepoProfile::detect(&root), Some(RepoProfile::Fcmd));
}

#[test]
fn unknown_layout_is_not_detected() {
    let root = temp("detect-unknown");
    assert_eq!(RepoProfile::detect(&root), None);
}

#[test]
fn spec_ids_are_unique_and_have_fixes() {
    let catalog = ProfileCatalog::builtins().expect("内置画像可解析");
    for id in ["fcmd", "speeda", "wslman"] {
        let profile = catalog.get(id).expect("内置画像存在");
        let mut seen = std::collections::BTreeSet::new();
        for tool in profile.tools().expect("内置画像有 [[tool]]") {
            let spec = spec_from_def(tool);
            assert!(!spec.id.is_empty());
            assert!(seen.insert(spec.id.clone()), "{} 里 {} 重复", id, spec.id);
            assert!(!spec.fix.is_empty(), "{} 缺少装法", spec.id);
            assert!(!spec.why.is_empty(), "{} 缺少缺了会怎样的说明", spec.id);
        }
    }
}

#[test]
fn windows_only_checks_are_marked_windows() {
    let catalog = ProfileCatalog::builtins().expect("内置画像可解析");
    let profile = catalog.get("speeda").expect("speeda 画像");
    for tool in profile.tools().expect("speeda 有 [[tool]]") {
        let spec = spec_from_def(tool);
        let windows_only = matches!(
            spec.check,
            CheckRt::Msvc | CheckRt::WebView2 | CheckRt::SevenZip | CheckRt::NsisCache
        );
        if windows_only {
            assert_eq!(
                spec.os,
                Some(Os::Windows),
                "{} 必须只在 Windows 检查",
                spec.id
            );
        }
    }
}

#[test]
fn env_check_reports_presence_only() {
    // 复用一定存在的 PATH：只断言「不回显值」，不去改进程环境（H7 与 §5.2 的无人值守原则）。
    let value = std::env::var("PATH").expect("PATH 一定存在");
    let spec = Spec {
        id: "PATH".to_string(),
        scope: Scope::Core,
        optional: false,
        os: None,
        why: "测试".to_string(),
        check: CheckRt::Env,
        fix: "export PATH=…".to_string(),
    };
    let outcome = evaluate(&spec, Path::new("."));
    assert_eq!(outcome.status, Status::Ok);
    assert!(outcome.detail.starts_with("已设置"));
    assert!(!outcome.detail.contains(&value));
}

#[test]
fn missing_optional_check_warns_instead_of_failing() {
    let spec = Spec {
        id: "definitely-not-a-real-command-fcmd".to_string(),
        scope: Scope::Core,
        optional: true,
        os: None,
        why: "测试".to_string(),
        check: CheckRt::Cmd {
            min: None,
            pin: None,
        },
        fix: "noop".to_string(),
    };
    let outcome = evaluate(&spec, Path::new("."));
    assert_eq!(outcome.status, Status::Warn);
}

#[test]
fn dir_check_uses_project_root() {
    let root = temp("dir-check");
    std::fs::create_dir_all(root.join("apps/desktop/node_modules")).unwrap();
    let spec = Spec {
        id: "ui-deps".to_string(),
        scope: Scope::Build,
        optional: true,
        os: None,
        why: "测试".to_string(),
        check: CheckRt::Dir {
            rel: "apps/desktop/node_modules".to_string(),
        },
        fix: "noop".to_string(),
    };
    assert_eq!(evaluate(&spec, &root).status, Status::Ok);
}

#[test]
fn manifest_supports_explicit_check_kinds() {
    let root = temp("manifest-kinds");
    let path = root.join("toolchain.toml");
    std::fs::write(
        &path,
        "[[tool]]\nid = \"clippy\"\nkind = \"cargo-clippy\"\nwhy = \"lint\"\nfix = \"rustup component add clippy\"\n\n\
         [[tool]]\nid = \"ui\"\nkind = \"dir\"\ndir = \"apps/desktop/node_modules\"\noptional = true\n",
    )
    .unwrap();
    let specs = load_manifest(&path).expect("新 kind 应能解析");
    assert!(matches!(&specs[0].check, CheckRt::CargoClippy));
    assert!(matches!(
        &specs[1].check,
        CheckRt::Dir { rel } if rel == "apps/desktop/node_modules"
    ));
}

#[test]
fn manifest_rejects_unknown_kind_and_empty_command() {
    let root = temp("manifest-kind-bad");
    let path = root.join("toolchain.toml");
    for bad in [
        "[[tool]]\nid = \"x\"\nkind = \"nope\"\n",
        "[[tool]]\nid = \"x\"\nkind = \"dir\"\n",
        "[[tool]]\nid = \"x\"\nkind = \"bash\"\nmin = \"1\"\n",
    ] {
        std::fs::write(&path, bad).unwrap();
        assert_eq!(load_manifest(&path).unwrap_err().kind(), "data");
    }
}

#[test]
fn manifest_builds_specs_from_toml() {
    let root = temp("manifest-ok");
    let path = root.join("toolchain.toml");
    std::fs::write(
        &path,
        "[[tool]]\nid = \"git\"\nmin = \"2.0\"\n\n[[tool]]\nid = \"SOME_ENV\"\nenv = true\noptional = true\n",
    )
    .unwrap();

    let specs = load_manifest(&path).expect("清单应能解析");
    assert_eq!(specs.len(), 2);
    assert_eq!(specs[0].id, "git");
    assert_eq!(specs[0].fix, "装好 git 后重试（按项目文档）");
    assert!(matches!(
        &specs[0].check,
        CheckRt::Cmd { min: Some(min), .. } if min == "2.0"
    ));
    assert!(matches!(&specs[1].check, CheckRt::Env));
    assert!(specs[1].optional);
}

#[test]
fn manifest_rejects_bad_input() {
    let root = temp("manifest-bad");
    let path = root.join("toolchain.toml");

    for bad in [
        "[[tool]]\nid = \"x\"\nscope = \"weird\"\n",
        "[[tool]]\nid = \"x\"\nos = \"beos\"\n",
        "[[tool]]\nid = \"x\"\nenv = true\ndir = \"src\"\n",
        "[[tool]]\nid = \"x\"\nmin = \"1\"\nenv = true\n",
        "[[tool]]\nid = \"git\"\nbogus = 1\n",
        "[[tool]]\nid = \"\"\n",
        "",
    ] {
        std::fs::write(&path, bad).unwrap();
        assert_eq!(
            load_manifest(&path).unwrap_err().kind(),
            "data",
            "该清单应被拒绝：{bad}"
        );
    }

    std::fs::write(&path, "[[tool]]\nid = \"git\"\n[[tool]]\nid = \"git\"\n").unwrap();
    assert_eq!(load_manifest(&path).unwrap_err().kind(), "data");
}
