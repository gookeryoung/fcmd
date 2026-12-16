use super::*;

const SAMPLE: &str = "# ADR 0001: 示例决策\n\nStatus: Accepted\n\n## 落地状态\n\n| 期 | 状态 | 代码落点 | 测试 | 提交 |\n| --- | --- | --- | --- | --- |\n| P0 | 已落地 | `src/lib.rs` | `tests/a.rs` | `abc1234` |\n| P1 | 未开始 | `src/lib.rs` | — | — |\n\n## 交接\n\n- 当前阶段：P1\n- 下一步：实现\n";

fn temp_root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("fcmd-adr-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).expect("建目录");
    std::fs::write(root.join("src/lib.rs"), "").expect("写文件");
    root
}

fn source(name: &str, text: &str) -> Source {
    Source {
        name: name.to_string(),
        text: text.to_string(),
    }
}

#[test]
fn parses_phases_and_title() {
    let adr = parse_adr("0001-demo.md", SAMPLE).expect("应能解析");
    assert_eq!(adr.number, "0001");
    assert_eq!(adr.title, "示例决策");
    assert_eq!(adr.status, "Accepted");
    assert_eq!(adr.phases.len(), 2);
    assert_eq!(adr.phases[0].state, PhaseState::Landed);
    assert_eq!(adr.phases[1].state, PhaseState::NotStarted);
}

#[test]
fn tolerates_bom_and_crlf() {
    let text = format!("\u{feff}{}", SAMPLE.replace('\n', "\r\n"));
    assert!(parse_adr("0001-demo.md", &text).is_some());
}

#[test]
fn section_stops_at_next_h2() {
    // 三级标题属于当前二级小节，只有下一个 `##` 才结束。
    let text = "## 落地状态\n\n| 期 | 状态 |\n\n### 子节\n\n## 交接\n";
    let body = section(text, LANDING).expect("应找到小节");
    assert!(body.contains("| 期 | 状态 |"));
    assert!(body.contains("### 子节"));
    assert!(!body.contains("交接"));
}

#[test]
fn missing_landing_is_skipped_in_view() {
    assert!(parse_adr("0001-demo.md", "# ADR 0001: x\n\nStatus: Proposed\n").is_none());
}

#[test]
fn clean_adr_has_no_findings() {
    let root = temp_root("clean");
    let sources = vec![source("0001-demo.md", SAMPLE)];
    let (problems, warnings, checked) = check_sources(&root, &root.join("docs/adr"), &sources);
    assert!(problems.is_empty(), "问题：{problems:?}");
    assert!(warnings.is_empty());
    assert_eq!(checked.phases, 2);
    assert_eq!(checked.landed, 1);
}

fn check_ctx(root: &Path) -> Ctx {
    Ctx::without_config_in(
        root.join("home"),
        true,
        false,
        0,
        Some(fcmd_core::ColorMode::Never),
    )
}

#[test]
fn check_reports_check_failed_when_problems_found() {
    let root = temp_root("check-failed");
    let dir = root.join("docs/adr");
    std::fs::create_dir_all(&dir).expect("建 ADR 目录");
    // 两条错误：代码落点不存在、已落地但提交为空。
    std::fs::write(
        dir.join("0001-demo.md"),
        "# ADR 0001: 示例\n\nStatus: Accepted\n\n## 落地状态\n\n\
         | 期 | 状态 | 代码落点 | 测试 | 提交 |\n| --- | --- | --- | --- | --- |\n\
         | P0 | 已落地 | `src/missing.rs` | — | — |\n\n## 交接\n\n- 当前阶段：P0\n- 下一步：修\n",
    )
    .expect("写 ADR");

    let err = run_check(&check_ctx(&root), &root, None).expect_err("有 error 级问题应失败");
    assert_eq!(err.exit_code(), fcmd_core::ExitCode::CheckFailed);
    assert_eq!(err.kind(), "check_failed");
    assert!(
        err.details().is_some_and(|details| details.is_array()),
        "明细应是数组"
    );
}

#[test]
fn check_passes_when_only_warnings() {
    let root = temp_root("check-warn");
    let dir = root.join("docs/adr");
    std::fs::create_dir_all(&dir).expect("建 ADR 目录");
    // 全部期未开始但 Status 已是 Accepted：只有一条 warning，不改变退出码。
    std::fs::write(
        dir.join("0002-warn.md"),
        "# ADR 0002: 只有警告\n\nStatus: Accepted\n\n## 落地状态\n\n\
         | 期 | 状态 | 代码落点 | 测试 | 提交 |\n| --- | --- | --- | --- | --- |\n\
         | P0 | 未开始 | — | — | — |\n\n## 交接\n\n- 当前阶段：P0\n- 下一步：实现\n",
    )
    .expect("写 ADR");

    run_check(&check_ctx(&root), &root, None).expect("只有警告应通过");
}

#[test]
fn missing_anchor_and_commit_are_reported() {
    let root = temp_root("broken");
    let text = SAMPLE
        .replace("`src/lib.rs`", "`src/missing.rs`")
        .replace("| `abc1234` |", "| — |");
    let sources = vec![source("0001-demo.md", &text)];
    let (problems, _, _) = check_sources(&root, &root.join("docs/adr"), &sources);
    let rules: Vec<&str> = problems.iter().map(|finding| finding.rule).collect();
    assert!(rules.contains(&"code-path-missing"), "实际：{rules:?}");
    assert!(rules.contains(&"commit-empty"), "实际：{rules:?}");
}

#[test]
fn file_name_and_number_rules() {
    let root = temp_root("names");
    let first = SAMPLE.replace("ADR 0001", "ADR 0002");
    let second = first.clone();
    let sources = vec![
        source("demo.md", SAMPLE),
        source("0002-first.md", &first),
        source("0002-second.md", &second),
    ];
    let (problems, _, _) = check_sources(&root, &root.join("docs/adr"), &sources);
    let rules: Vec<&str> = problems.iter().map(|finding| finding.rule).collect();
    assert!(rules.contains(&"file-name"), "实际：{rules:?}");
    assert!(rules.contains(&"number-duplicate"), "实际：{rules:?}");
}

#[test]
fn implemented_with_in_progress_is_error() {
    let root = temp_root("implemented");
    let text = SAMPLE
        .replace("Status: Accepted", "Status: Implemented")
        .replace("| P1 | 未开始 |", "| P1 | 进行中 |");
    let sources = vec![source("0001-demo.md", &text)];
    let (problems, _, _) = check_sources(&root, &root.join("docs/adr"), &sources);
    assert!(
        problems
            .iter()
            .any(|finding| finding.rule == "implemented-in-progress")
    );
}

#[test]
fn missing_handover_is_error() {
    let root = temp_root("handover");
    let text = SAMPLE.replace("## 交接", "## 备注");
    let sources = vec![source("0001-demo.md", &text)];
    let (problems, _, _) = check_sources(&root, &root.join("docs/adr"), &sources);
    assert!(
        problems
            .iter()
            .any(|finding| finding.rule == "handover-missing")
    );
}

#[test]
fn title_number_mismatch_is_error() {
    let root = temp_root("title");
    let text = SAMPLE.replace("ADR 0001", "ADR 0002");
    let sources = vec![source("0001-demo.md", &text)];
    let (problems, _, _) = check_sources(&root, &root.join("docs/adr"), &sources);
    assert!(
        problems
            .iter()
            .any(|finding| finding.rule == "title-number-mismatch")
    );
}

#[test]
fn code_paths_ignore_prose_and_directories() {
    let paths = code_paths("`crates/fcmd-cli/src/tools/adr.rs`、`docs/adr` 与说明");
    assert_eq!(paths, vec!["crates/fcmd-cli/src/tools/adr.rs"]);
}

#[test]
fn code_paths_accept_root_files() {
    // 根目录文件没有 `/`，但仍是可校验的落点（P1 只改 `.cnb.yml`）。
    let paths = code_paths("`.cnb.yml`、`Cargo.toml` 与说明");
    assert_eq!(paths, vec![".cnb.yml", "Cargo.toml"]);
}

#[test]
fn view_text_has_summary_status_and_aligned_phase_rows() {
    let ctx = Ctx {
        home: PathBuf::from("."),
        json: false,
        quiet: false,
        verbosity: 0,
        color: false,
    };
    let printer = Printer::new(&ctx, NAME);
    let report = ViewReport {
        adr_dir: "docs/adr".to_string(),
        summary: Summary {
            adrs: 1,
            phases: 2,
            landed: 1,
            dropped: 0,
            in_progress: 0,
            not_started: 1,
        },
        adrs: vec![AdrView {
            file: "0001-demo.md".to_string(),
            number: "0001".to_string(),
            title: "示例决策".to_string(),
            status: "Accepted".to_string(),
            counts: Counts {
                landed: 1,
                dropped: 0,
                in_progress: 0,
                not_started: 1,
            },
            phases: vec![
                Phase {
                    id: "P0".to_string(),
                    state: PhaseState::Landed,
                    code: "src/lib.rs".to_string(),
                    test: String::new(),
                    commit: "abc1234".to_string(),
                },
                Phase {
                    id: "P1".to_string(),
                    state: PhaseState::NotStarted,
                    code: "src/lib.rs".to_string(),
                    test: String::new(),
                    commit: String::new(),
                },
            ],
        }],
        skipped: Vec::new(),
    };

    let text = render_view(&report, false, &printer);
    assert!(text.starts_with("docs/adr  1 份 ADR · 2 期\n"));
    assert!(text.contains("✓ 已落地 1"));
    assert!(text.contains("○ 未开始 1"));
    assert!(text.contains("0001  示例决策"));
    assert!(text.contains("● Accepted  ·  已收口 1/2 期"));
    assert!(
        text.contains("        ○ 未开始  P1  src/lib.rs"),
        "期行未按预期对齐：\n{text}"
    );
    assert!(!text.contains('\u{1b}'));
}

#[test]
fn slug_rules_match_file_names() {
    for good in ["release-command", "adr", "p2", "x1-y2"] {
        assert!(valid_slug(good), "{good} 应合法");
    }
    for bad in ["", "-x", "x-", "a--b", "Release", "a_b", "中文", "a b"] {
        assert!(!valid_slug(bad), "{bad} 应不合法");
    }
}

#[test]
fn date_requires_strict_shape() {
    assert!(valid_date("2026-12-15"));
    for bad in [
        "2026-13-01",
        "2026-00-10",
        "2026-1-5",
        "2026/12/15",
        "２０２６-１２-１５",
        "",
    ] {
        assert!(!valid_date(bad), "{bad} 应不合法");
    }
}

#[test]
fn next_number_starts_at_one_and_ignores_other_docs() {
    let root = temp_root("number");
    let dir = root.join("docs/adr");
    std::fs::create_dir_all(&dir).expect("建 ADR 目录");
    assert_eq!(next_number(&dir).expect("空目录应从 1 起"), 1);

    std::fs::write(dir.join("0007-seven.md"), "").expect("写 ADR");
    std::fs::write(dir.join("README.md"), "").expect("写说明");
    std::fs::write(dir.join("notes.md"), "").expect("写笔记");
    assert_eq!(next_number(&dir).expect("应取最大编号 +1"), 8);
}

#[test]
fn init_writes_skeleton_and_keeps_existing_files() {
    let root = temp_root("skeleton");

    let first = prepare(&root, None, false).expect("应能建骨架");
    assert_eq!(
        first.created,
        vec!["docs/adr/TEMPLATE.md", "docs/adr/README.md"]
    );
    assert!(first.kept.is_empty());

    let second = prepare(&root, None, false).expect("重复 init 应成功");
    assert!(second.created.is_empty(), "第二次不应重写：{second:?}");
    assert_eq!(second.kept.len(), 2);

    let forced = prepare(&root, None, true).expect("--force 应成功");
    assert_eq!(forced.created.len(), 2);
}

#[test]
fn new_draft_is_check_clean_and_numbers_increment() {
    let root = temp_root("draft");
    prepare(&root, None, false).expect("建骨架");

    let first = create_draft(&root, None, "release-command", None, None).expect("应能落草稿");
    assert_eq!(first.number, "0001");
    assert_eq!(first.file, "docs/adr/0001-release-command.md");
    assert_eq!(first.title, "release command");
    assert_eq!(first.date, None);

    let path = root.join("docs/adr/0001-release-command.md");
    let text = std::fs::read_to_string(&path).expect("读草稿");
    assert!(text.starts_with("# ADR 0001: release command\n"), "{text}");
    assert!(!text.contains("Date:"), "没给 --date 不应写 Date：\n{text}");
    assert!(text.contains("Status: Proposed"));

    let dir = root.join("docs/adr");
    let sources = load(&dir).expect("读 ADR 目录");
    let (problems, warnings, checked) = check_sources(&root, &dir, &sources);
    assert!(problems.is_empty(), "新草稿应通过结构校验：{problems:?}");
    assert!(warnings.is_empty(), "警告：{warnings:?}");
    assert_eq!(checked.adrs, 1);

    let second = create_draft(
        &root,
        None,
        "next-one",
        Some("下一件事"),
        Some("2026-12-15"),
    )
    .expect("第二份");
    assert_eq!(second.number, "0002");
    assert_eq!(second.title, "下一件事");
    let text = std::fs::read_to_string(root.join("docs/adr/0002-next-one.md")).expect("读草稿");
    assert!(text.contains("# ADR 0002: 下一件事\n"));
    assert!(text.contains("Date: 2026-12-15\n"));
}

#[test]
fn new_rejects_bad_slug_and_date() {
    let root = temp_root("reject");
    prepare(&root, None, false).expect("建骨架");

    let slug = create_draft(&root, None, "Bad_Slug", None, None).expect_err("slug 应被拒");
    assert_eq!(slug.exit_code(), fcmd_core::ExitCode::Data);

    let date = create_draft(&root, None, "ok", None, Some("2026-13-01")).expect_err("日期应被拒");
    assert_eq!(date.exit_code(), fcmd_core::ExitCode::Data);
}

#[test]
fn new_requires_existing_directory() {
    let root = temp_root("no-dir");
    let err = create_draft(&root, None, "demo", None, None).expect_err("缺目录应失败");
    assert_eq!(err.exit_code(), fcmd_core::ExitCode::Precondition);
}

#[test]
fn render_template_adds_title_when_missing() {
    let text = render_template("Status: Proposed\n", "0009", "foo", None);
    assert!(
        text.starts_with("# ADR 0009: foo\n\nStatus: Proposed\n"),
        "{text}"
    );
}

#[test]
fn embedded_template_matches_repo_doc() {
    // 模板有两份（源码常量 + docs/adr/TEMPLATE.md）；这条测试防止它们漂移。
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/adr/TEMPLATE.md");
    let text = std::fs::read_to_string(&path).expect("读取 docs/adr/TEMPLATE.md");
    assert_eq!(text.replace("\r\n", "\n"), TEMPLATE_BODY);
}
