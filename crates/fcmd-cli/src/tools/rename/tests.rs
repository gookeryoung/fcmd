use super::*;

#[test]
fn insert_clamps_position() {
    assert_eq!(insert_text("abcd", "X", 0), "Xabcd");
    assert_eq!(insert_text("abcd", "X", 99), "abcdX");
    assert_eq!(insert_text("abcd", "X", -1), "abcXd");
    assert_eq!(insert_text("abcd", "X", -99), "Xabcd");
    assert_eq!(insert_text("abcd", "X", i64::MIN), "Xabcd");
    assert_eq!(insert_text("abcd", "X", i64::MAX), "abcdX");
}

#[test]
fn case_modes_cover_all_modes() {
    assert_eq!(change_case("Hello World", CaseMode::Keep), "Hello World");
    assert_eq!(change_case("Hello World", CaseMode::Lower), "hello world");
    assert_eq!(change_case("Hello World", CaseMode::Upper), "HELLO WORLD");
    assert_eq!(change_case("hello world", CaseMode::Title), "Hello World");
    assert_eq!(change_case("v1beta", CaseMode::Title), "V1Beta");
    assert_eq!(change_case("helloWorld", CaseMode::Sentence), "HelloWorld");
    assert_eq!(change_case("", CaseMode::Sentence), "");
}

#[test]
fn replace_preserves_last_extension() {
    let path = Path::new("a.tar.gz");
    assert_eq!(stem_of(path), "a.tar");
    assert_eq!(path.extension().unwrap(), "gz");
}

#[test]
fn split_name_matches_legacy_rules() {
    assert_eq!(split_name("a.tar.gz"), ("a.tar", "gz"));
    assert_eq!(split_name(".gitignore"), (".gitignore", ""));
    assert_eq!(split_name("plain"), ("plain", ""));
    assert_eq!(split_name("trailing."), ("trailing", ""));
}

#[test]
fn reorder_template_supports_named_and_numbered_groups() {
    let regex = Regex::new(r"^(?P<show>.+?)\.(?P<season>\d{2})x(?P<episode>\d{2})\..*$").unwrap();
    let template = "{show} - S{season}E{episode}";
    validate_reorder_template(&regex, template).unwrap();
    let result = apply_reorder(&regex, "Show.01x02.1080p.mkv", template, 0);
    assert_eq!(result, "Show - S01E02");

    let naive = Regex::new(r"^(\d{4})-(.+)$").unwrap();
    assert_eq!(
        apply_reorder(&naive, "2026-title", "{2}-{1}", 0),
        "title-2026"
    );
    assert_eq!(
        apply_reorder(&naive, "2026-title", "{{literal}} {1}", 0),
        "{literal} 2026"
    );
    assert_eq!(apply_reorder(&naive, "no-match", "{0}", 0), "no-match");
}

#[test]
fn reorder_occurrence_and_validation() {
    let regex = Regex::new(r"\d+").unwrap();
    assert_eq!(apply_reorder(&regex, "a1b2c3", "[{0}]", 2), "a1b[2]c3");
    assert_eq!(apply_reorder(&regex, "a1b2c3", "[{0}]", 9), "a1b2c3");
    assert_eq!(validate_reorder_template(&regex, "{0}").unwrap(), ());
    assert!(validate_reorder_template(&regex, "{1}").is_err());
    assert!(validate_reorder_template(&regex, "{missing}").is_err());
    assert!(validate_reorder_template(&regex, "{0").is_err());
    assert!(validate_reorder_template(&regex, "}").is_err());
}

#[test]
fn move_supports_anchors_and_occurrence() {
    let regex = Regex::new(r"\[(.+?)\]").unwrap();
    assert_eq!(
        apply_move(&regex, "title [tag]", Anchor::End, "", 0, 0).unwrap(),
        "title [tag]"
    );
    assert_eq!(
        apply_move(&regex, "[tag] title", Anchor::End, "", 0, 0).unwrap(),
        " title[tag]"
    );
    assert_eq!(
        apply_move(&regex, "a[tag]b", Anchor::Start, "", 0, 0).unwrap(),
        "[tag]ab"
    );
    assert_eq!(
        apply_move(&regex, "a[tag]b", Anchor::Index, "", 3, 0).unwrap(),
        "ab[tag]"
    );
    assert_eq!(
        apply_move(&regex, "a[tag]b", Anchor::Index, "", -1, 0).unwrap(),
        "a[tag]b"
    );
    let digits = Regex::new(r"\d").unwrap();
    assert_eq!(
        apply_move(&digits, "x1y2", Anchor::Before, "y", 0, 2).unwrap(),
        "x12y"
    );
    assert!(apply_move(&regex, "a[tag]b", Anchor::After, "missing", 0, 0).is_err());
}

#[test]
fn sequence_formats_counter() {
    assert_eq!(
        sequence_name("photo", Anchor::End, "_", 1, 1, 3, 2).unwrap(),
        "photo_002"
    );
    assert_eq!(
        sequence_name("photo", Anchor::Start, "", 10, 5, 2, 3).unwrap(),
        "20photo"
    );
    assert_eq!(
        sequence_name("photo", Anchor::End, "-", 1, 1, 3, 1).unwrap(),
        "photo-001"
    );
}

#[test]
fn rules_json_rejects_bad_rules() {
    let unknown = parse_rules_json(r#"[{"kind":"replace","pattern":"a","oops":1}]"#);
    assert!(unknown.is_err());
    let bad_type = parse_rules_json(r#"[{"kind":"replace","pattern":1}]"#);
    assert!(bad_type.is_err());
    let bad_mode = parse_rules_json(r#"[{"kind":"case","mode":"weird"}]"#);
    assert!(bad_mode.is_err());
    let bad_digits = parse_rules_json(r#"[{"kind":"sequence","digits":33}]"#);
    assert!(bad_digits.is_err());
    let wrapped = parse_rules_json(r#"{"rules":[{"kind":"case","mode":"upper"}]}"#).unwrap();
    assert_eq!(wrapped.len(), 1);
}

#[test]
fn rules_pipeline_transforms_stem_and_ext() {
    let rules = parse_rules_json(
        r#"[
            {"kind":"replace","pattern":"^IMG_","replacement":""},
            {"kind":"reorder","pattern":"^(\\d+)_(.+)$","replacement":"{2}-{1}"},
            {"kind":"case","mode":"lower"},
            {"kind":"case","field":"ext","mode":"lower"}
        ]"#,
    )
    .unwrap();
    let name = apply_rules(Path::new("IMG_42_Photo.TXT"), &rules, 1).unwrap();
    assert_eq!(name, "photo-42.txt");
}

#[test]
fn preview_plan_has_no_ops_and_keeps_files() {
    let dir = std::env::temp_dir().join(format!("fcmd-rename-plan-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("alpha.txt");
    fs::write(&file, "a").unwrap();

    let compute = |path: &Path| Ok(ComputedName::Stem(format!("{}-x", stem_of(path))));
    let (outcomes, ops) = build_outcomes(std::slice::from_ref(&file), true, &compute);

    assert!(ops.is_empty(), "预览不应产生改名操作");
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].status, "preview");
    assert_eq!(outcomes[0].to, Some(dir.join("alpha-x.txt")));
    assert!(file.exists(), "预览不得动文件");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn conflict_check_does_not_reuse_skipped_sources() {
    let dir = std::env::temp_dir().join(format!("fcmd-rename-conflict-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let a = dir.join("a.txt");
    let b = dir.join("b.txt");
    fs::write(&a, "A").unwrap();
    fs::write(&b, "B").unwrap();

    let compute = |_path: &Path| Ok(ComputedName::Stem("b".to_string()));
    let (outcomes, ops) = build_outcomes(&[a.clone(), b.clone()], false, &compute);

    assert!(
        ops.is_empty(),
        "a -> b 不应被允许，因为 b 自己不变、不会腾出位置"
    );
    let a_outcome = outcomes.iter().find(|item| item.from == a).unwrap();
    assert_eq!(a_outcome.status, "skipped");
    assert_eq!(a_outcome.detail.as_deref(), Some("目标已存在"));
    assert_eq!(fs::read_to_string(&a).unwrap(), "A");
    assert_eq!(fs::read_to_string(&b).unwrap(), "B");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn swap_candidates_are_allowed_and_two_phase_applies() {
    let dir = std::env::temp_dir().join(format!("fcmd-rename-swap-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let left = dir.join("left.txt");
    let right = dir.join("right.txt");
    fs::write(&left, "L").unwrap();
    fs::write(&right, "R").unwrap();

    let compute = |path: &Path| {
        let next = if path == left { "right" } else { "left" };
        Ok(ComputedName::Stem(next.to_string()))
    };
    let (mut outcomes, ops) = build_outcomes(&[left.clone(), right.clone()], false, &compute);
    assert_eq!(ops.len(), 2, "交换的两个文件应都进入执行计划");
    apply_ops(&ops, &mut outcomes);
    assert_eq!(fs::read_to_string(&left).unwrap(), "R");
    assert_eq!(fs::read_to_string(&right).unwrap(), "L");
    assert_eq!(outcomes[0].status, "renamed");
    assert_eq!(outcomes[1].status, "renamed");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn temporary_path_is_unique_and_hidden() {
    let source = std::env::temp_dir().join("fcmd-rename-test.txt");
    let path = temporary_path(&source, 0).unwrap();
    assert!(
        path.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with(".fcmd-rename-")
    );
    assert!(!path.exists());
}

#[test]
fn apply_ops_rolls_back_when_later_target_fails() {
    let dir = std::env::temp_dir().join(format!("fcmd-rename-fail-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let first = dir.join("first.txt");
    let second = dir.join("second.txt");
    fs::write(&first, "1").unwrap();
    fs::write(&second, "2").unwrap();
    let good_target = dir.join("good.txt");
    let bad_target = dir.join("missing-parent").join("bad.txt");

    let mut outcomes = vec![
        Outcome {
            from: first.clone(),
            to: Some(good_target.clone()),
            status: "pending",
            detail: None,
        },
        Outcome {
            from: second.clone(),
            to: Some(bad_target.clone()),
            status: "pending",
            detail: None,
        },
    ];
    let ops = vec![
        Op {
            source: first.clone(),
            target: good_target.clone(),
            outcome: 0,
        },
        Op {
            source: second.clone(),
            target: bad_target,
            outcome: 1,
        },
    ];
    apply_ops(&ops, &mut outcomes);
    assert_eq!(fs::read_to_string(&first).unwrap(), "1");
    assert_eq!(fs::read_to_string(&second).unwrap(), "2");
    assert!(!good_target.exists());
    assert_eq!(outcomes[0].status, "skipped");
    assert_eq!(outcomes[1].status, "failed");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn lookup_key_is_stable_for_existing_and_relative_paths() {
    let dir = std::env::temp_dir().join(format!("fcmd-rename-key-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("key.txt");
    fs::write(&file, "x").unwrap();
    assert_eq!(
        lookup_key(&file),
        lookup_key(&dir.join(".").join("key.txt"))
    );
    assert_eq!(
        lookup_key(Path::new("same.txt")),
        lookup_key(Path::new("./same.txt"))
    );
    let _ = fs::remove_dir_all(&dir);
}
