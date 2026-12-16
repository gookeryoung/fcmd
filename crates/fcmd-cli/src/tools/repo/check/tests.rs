use super::*;

fn render(problems: &[Problem]) -> Vec<String> {
    problems.iter().map(Problem::render).collect()
}

#[test]
fn headings_need_a_space_after_hashes() {
    assert_eq!(docs::heading_text("## 标题"), Some("标题"));
    assert_eq!(docs::heading_text("####### 七级"), None);
    assert_eq!(docs::heading_text("#标题"), None);
    assert_eq!(docs::heading_text("正文"), None);
}

#[test]
fn slugify_matches_github_style() {
    assert_eq!(docs::slugify("3. 命令分类与颜色"), "3-命令分类与颜色");
    assert_eq!(docs::slugify("`fcmd check` 与 CI"), "fcmd-check-与-ci");
    assert_eq!(docs::slugify("H5 / H6"), "h5-h6");
    assert_eq!(
        docs::slugify("落地状态（随实现更新）"),
        "落地状态随实现更新"
    );
}

#[test]
fn fences_keep_line_numbers_and_hide_tables() {
    let text = "| a | b |\n```\n| x |\n```\n| c |\n";
    let lines = docs::strip_fences(text);
    assert_eq!(lines.len(), 5);
    assert_eq!(lines[0], "| a | b |");
    assert_eq!(lines[1], "");
    assert_eq!(lines[2], "");
    assert_eq!(lines[3], "");
    assert_eq!(lines[4], "| c |");
}

#[test]
fn column_count_only_strips_one_leading_pipe() {
    assert_eq!(docs::columns("| a | b |"), 2);
    assert_eq!(docs::columns("| a | b"), 2);
    assert_eq!(docs::columns("||"), 1);
}

#[test]
fn links_skip_images_and_keep_nested_target() {
    let links = docs::links("见 [文档](../docs/guide.md#用法) 与 ![图](img/a.png)");
    let targets: Vec<&str> = links.iter().map(|(target, _)| target.as_str()).collect();
    assert_eq!(targets, vec!["../docs/guide.md#用法", "img/a.png"]);
}

#[test]
fn links_reject_spaces_in_target() {
    let links = docs::links("[a](bad target.md)");
    assert!(links.is_empty());
}

#[test]
fn external_links_are_ignored() {
    for target in [
        "https://example.com",
        "http://example.com",
        "mailto:a@b.c",
        "#anchor",
        "/abs/path",
        "<generated>",
    ] {
        assert!(docs::is_external(target), "{target}");
    }
    assert!(!docs::is_external("../docs/x.md"));
}

#[test]
fn h_refs_need_word_boundaries() {
    let refs: Vec<String> = scan_h_refs("H1、H12 与 xH3、H4a")
        .into_iter()
        .map(|(ident, _)| ident)
        .collect();
    assert_eq!(refs, vec!["H1", "H12"]);
}

#[test]
fn number_refs_accept_spaces_only_for_adr() {
    let adrs: Vec<String> = scan_number_refs("ADR 0012 与 ADR0013", "ADR", true)
        .into_iter()
        .map(|(number, _)| number)
        .collect();
    assert_eq!(adrs, vec!["0012", "0013"]);

    let specs: Vec<String> = scan_number_refs("S0001 与 S 0002", "S", false)
        .into_iter()
        .map(|(number, _)| number)
        .collect();
    assert_eq!(specs, vec!["0001"]);
}

#[test]
fn spec_and_adr_file_names_are_parsed() {
    assert_eq!(
        docs::adr_number("0015-adr-command.md").as_deref(),
        Some("0015")
    );
    assert_eq!(docs::adr_number("README.md"), None);
    assert_eq!(docs::adr_number("15-short.md"), None);

    assert_eq!(
        docs::spec_number("0001-cli-contract.md").as_deref(),
        Some("0001")
    );
    assert_eq!(docs::spec_number("0001-CLI.md"), None);
    assert_eq!(docs::spec_number("0001.md"), None);
}

#[test]
fn declared_spec_number_reads_the_label() {
    assert_eq!(
        docs::declared_spec_number("规格编号：S0005\n"),
        Some("0005".to_string())
    );
    assert_eq!(docs::declared_spec_number("没有这一行"), None);
}

#[test]
fn make_targets_reads_case_branches() {
    let script =
        "case \"$CMD\" in\n  help) cmd_help ;;\n  b|build) cmd_build ;;\n  *) exit 2 ;;\nesac\n";
    let targets = constraints::make_targets(script);
    assert!(targets.contains("help"));
    assert!(targets.contains("build"));
    assert!(targets.contains("b"));
    assert!(!targets.contains("*"));
}

#[test]
fn ledger_cells_strip_backticks() {
    assert_eq!(
        constraints::cells_of("| `H1` | 约束 | `make check` |"),
        vec!["H1", "约束", "make check"]
    );
    assert!(constraints::is_separator("---"));
    assert!(constraints::is_separator(":---:"));
    assert!(!constraints::is_separator("--"));
}

#[test]
fn make_refs_only_take_commands() {
    assert_eq!(
        constraints::make_refs("`make check` 与 `make wheel-smoke`"),
        vec!["check", "wheel-smoke"]
    );
    assert!(constraints::make_refs("人工:审查 diff").is_empty());
}

#[test]
fn doc_paths_stop_at_punctuation() {
    assert_eq!(
        constraints::doc_paths("ADR 0001、docs/adr/0001-x.md。"),
        vec!["docs/adr/0001-x.md"]
    );
    assert!(constraints::doc_paths("AGENTS.md §5").is_empty());
}

#[test]
fn problems_render_without_line_when_unknown() {
    let problem = Problem::new("docs", "link", "README.md", "链接目标不存在：x.md");
    assert_eq!(
        render(&[problem]),
        ["README.md  [link] 链接目标不存在：x.md"]
    );

    let problem = Problem::new("docs", "table", "docs/a.md", "有 3 列").at(7);
    assert_eq!(render(&[problem]), ["docs/a.md:7  [table] 有 3 列"]);
}

#[test]
fn adr_findings_keep_rule_phase_and_level() {
    let warning = adr_problem(&crate::tools::repo::adr::Finding {
        level: crate::tools::repo::adr::Level::Warn,
        rule: "commit-empty",
        file: "docs/adr/0010-x.md".to_string(),
        phase: Some("P1".to_string()),
        message: "已落地但提交列是空".to_string(),
    });
    assert_eq!(warning.check, "adr");
    assert_eq!(warning.level, "warn");
    assert_eq!(warning.phase.as_deref(), Some("P1"));
    assert_eq!(
        warning.render(),
        "docs/adr/0010-x.md P1  [commit-empty] 已落地但提交列是空"
    );

    let error = adr_problem(&crate::tools::repo::adr::Finding {
        level: crate::tools::repo::adr::Level::Error,
        rule: "status-missing",
        file: "docs/adr/0011-y.md".to_string(),
        phase: None,
        message: "缺少 `Status:` 行".to_string(),
    });
    assert_eq!(error.level, "error");
    assert!(error.phase.is_none());
}

#[test]
fn adr_scope_reports_problems_from_the_shared_rules() {
    let root = temp_root("adr-broken");
    fs::create_dir_all(root.join("docs/adr")).expect("建 ADR 目录");
    fs::write(
        root.join("docs/adr/0001-demo.md"),
        "# ADR 0001: demo\n\n## 背景\n",
    )
    .expect("写 ADR");

    let outcome = adr_scope(&root).expect("ADR 目录存在，不该是前置条件失败");
    assert_eq!(outcome.scope.id(), "adr");
    assert_eq!(outcome.checked, 1);
    assert!(
        outcome
            .problems
            .iter()
            .any(|problem| problem.rule == "status-missing"),
        "缺 Status 要报 status-missing：{:?}",
        render(&outcome.problems)
    );
    assert!(
        outcome
            .problems
            .iter()
            .all(|problem| problem.check == "adr")
    );
    fs::remove_dir_all(&root).ok();
}

#[test]
fn adr_scope_without_directory_is_a_precondition() {
    let root = temp_root("adr-missing");
    fs::create_dir_all(&root).expect("建临时目录");
    let error = adr_scope(&root).expect_err("没有 docs/adr 应当是前置条件失败");
    assert_eq!(error.kind(), "precondition");
    assert!(error.to_string().contains("docs/adr"), "{error}");
    fs::remove_dir_all(&root).ok();
}

#[test]
fn version_scope_passes_on_inherited_versions() {
    let root = version_fixture("version-ok");
    let outcome = version::check(&root).expect("版本文件齐全，不该是前置条件失败");
    assert_eq!(outcome.scope.id(), "version");
    assert_eq!(outcome.checked, 5);
    assert!(
        outcome.problems.is_empty(),
        "{:?}",
        render(&outcome.problems)
    );
    assert!(
        outcome.detail.contains("workspace = 0.1.0"),
        "{}",
        outcome.detail
    );
    fs::remove_dir_all(&root).ok();
}

#[test]
fn version_scope_reports_manual_and_static_versions() {
    let root = version_fixture("version-broken");
    fs::write(
        root.join("crates/fcmd-cli/Cargo.toml"),
        "[package]\nname = \"fcmd-cli\"\nversion = \"0.1.0\"\n",
    )
    .expect("写 crate 清单");
    fs::write(
        root.join("pyproject.toml"),
        "[project]\nname = \"fcmd\"\nversion = \"0.1.0\"\n",
    )
    .expect("写 pyproject");

    let outcome = version::check(&root).expect("文件存在，不该是前置条件失败");
    let rules: Vec<&str> = outcome.problems.iter().map(|p| p.rule).collect();
    assert!(rules.contains(&"inherit"), "{rules:?}");
    assert!(rules.contains(&"dynamic-version"), "{rules:?}");
    assert!(rules.contains(&"static-version"), "{rules:?}");
    assert!(
        outcome
            .problems
            .iter()
            .all(|problem| problem.check == "version")
    );
    fs::remove_dir_all(&root).ok();
}

#[test]
fn version_scope_without_pyproject_is_a_precondition() {
    let root = temp_root("version-no-pyproject");
    fs::create_dir_all(&root).expect("建临时目录");
    fs::write(
        root.join("Cargo.toml"),
        "[workspace.package]\nversion = \"0.1.0\"\n",
    )
    .expect("写 Cargo.toml");
    let error = version::check(&root).expect_err("缺 pyproject 应当是前置条件失败");
    assert_eq!(error.kind(), "precondition");
    assert!(error.to_string().contains("pyproject.toml"), "{error}");
    fs::remove_dir_all(&root).ok();
}

fn version_fixture(name: &str) -> PathBuf {
    let root = temp_root(name);
    fs::create_dir_all(root.join("crates/fcmd-core")).expect("建 crate 目录");
    fs::create_dir_all(root.join("crates/fcmd-cli")).expect("建 crate 目录");
    fs::create_dir_all(root.join("crates/fcmd-py")).expect("建 crate 目录");
    fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"0.1.0\"\n",
    )
    .expect("写 Cargo.toml");
    for crate_name in ["fcmd-core", "fcmd-cli", "fcmd-py"] {
        fs::write(
            root.join("crates").join(crate_name).join("Cargo.toml"),
            format!("[package]\nname = \"{crate_name}\"\nversion.workspace = true\n"),
        )
        .expect("写 crate 清单");
    }
    fs::write(
        root.join("pyproject.toml"),
        "[project]\nname = \"fcmd\"\ndynamic = [\"version\"]\n",
    )
    .expect("写 pyproject.toml");
    root
}

/// 每个用例独占的临时根目录：名字带 pid，避免并发测试互相踩。
fn temp_root(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("fcmd-check-{name}-{}", std::process::id()))
}
