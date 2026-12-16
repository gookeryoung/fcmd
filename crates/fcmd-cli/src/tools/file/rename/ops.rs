//! 改名落地：候选名生成、冲突处理、提交与失败回滚。

use super::*;

pub(super) fn sorted_files(files: &[PathBuf]) -> Vec<PathBuf> {
    let mut sorted = files.to_vec();
    sorted.sort_by_key(|path| {
        path.file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    });
    sorted
}

pub(super) fn sequence_positions(files: &[PathBuf]) -> HashMap<PathBuf, usize> {
    let mut positions = HashMap::new();
    let mut next = 0usize;
    for file in files {
        if !file.is_file() {
            continue;
        }
        let key = lookup_key(file);
        positions.entry(key).or_insert_with(|| {
            next += 1;
            next
        });
    }
    positions
}

pub(super) fn build_outcomes(
    files: &[PathBuf],
    preview: bool,
    compute: &dyn Fn(&Path) -> Result<ComputedName, FcmdError>,
) -> (Vec<Outcome>, Vec<Op>) {
    let mut outcomes = Vec::new();
    let mut candidates = Vec::new();
    let mut seen_sources = HashSet::new();
    let mut seen_targets = HashSet::new();

    for file in files {
        let source_key = lookup_key(file);
        if !seen_sources.insert(source_key) {
            outcomes.push(Outcome {
                from: file.clone(),
                to: None,
                status: "skipped",
                detail: Some("重复文件".to_string()),
            });
            continue;
        }
        if !file.exists() {
            outcomes.push(Outcome {
                from: file.clone(),
                to: None,
                status: "missing",
                detail: None,
            });
            continue;
        }
        if !file.is_file() {
            outcomes.push(Outcome {
                from: file.clone(),
                to: None,
                status: "skipped",
                detail: Some("不是普通文件".to_string()),
            });
            continue;
        }

        let computed = match compute(file) {
            Ok(value) => value,
            Err(err) => {
                outcomes.push(Outcome {
                    from: file.clone(),
                    to: None,
                    status: "skipped",
                    detail: Some(err.to_string()),
                });
                continue;
            }
        };

        let target_name = match computed {
            ComputedName::Stem(new_stem) => {
                let old_stem = stem_of(file);
                if new_stem == old_stem {
                    continue;
                }
                if new_stem.is_empty() {
                    outcomes.push(Outcome {
                        from: file.clone(),
                        to: None,
                        status: "skipped",
                        detail: Some("新名称为空".to_string()),
                    });
                    continue;
                }
                if new_stem == "." || new_stem == ".." {
                    outcomes.push(Outcome {
                        from: file.clone(),
                        to: None,
                        status: "skipped",
                        detail: Some("新名称无效".to_string()),
                    });
                    continue;
                }
                if new_stem.contains('/') || new_stem.contains('\\') {
                    outcomes.push(Outcome {
                        from: file.clone(),
                        to: None,
                        status: "skipped",
                        detail: Some("新名称包含路径分隔符".to_string()),
                    });
                    continue;
                }
                match file
                    .extension()
                    .map(|value| value.to_string_lossy().into_owned())
                {
                    Some(suffix) => format!("{new_stem}.{suffix}"),
                    None => new_stem,
                }
            }
            ComputedName::Full(new_name) => {
                if new_name == name_of(file) {
                    continue;
                }
                if new_name.is_empty() {
                    outcomes.push(Outcome {
                        from: file.clone(),
                        to: None,
                        status: "skipped",
                        detail: Some("新名称为空".to_string()),
                    });
                    continue;
                }
                if new_name == "." || new_name == ".." {
                    outcomes.push(Outcome {
                        from: file.clone(),
                        to: None,
                        status: "skipped",
                        detail: Some("新名称无效".to_string()),
                    });
                    continue;
                }
                if new_name.contains('/') || new_name.contains('\\') {
                    outcomes.push(Outcome {
                        from: file.clone(),
                        to: None,
                        status: "skipped",
                        detail: Some("新名称包含路径分隔符".to_string()),
                    });
                    continue;
                }
                new_name
            }
        };

        let target = file.with_file_name(target_name);
        let target_key = lookup_key(&target);
        if !seen_targets.insert(target_key) {
            outcomes.push(Outcome {
                from: file.clone(),
                to: Some(target),
                status: "skipped",
                detail: Some("目标名称重复".to_string()),
            });
            continue;
        }

        let outcome = outcomes.len();
        outcomes.push(Outcome {
            from: file.clone(),
            to: Some(target.clone()),
            status: if preview { "preview" } else { "pending" },
            detail: None,
        });
        candidates.push(Candidate {
            file: file.clone(),
            target,
            outcome,
        });
    }

    // 冲突检测按不动点迭代：只有本批中仍处于可执行状态的源文件，才能被其他项作为目标复用。
    // 若目标被未改名 / 已跳过的源占用，占用方先跳过，依赖它的项下一轮也会跳过。
    let mut active = vec![true; candidates.len()];
    loop {
        let active_sources: HashSet<PathBuf> = candidates
            .iter()
            .enumerate()
            .filter(|(index, _)| active[*index])
            .map(|(_, candidate)| lookup_key(&candidate.file))
            .collect();
        let mut changed = false;
        for (index, candidate) in candidates.iter().enumerate() {
            if !active[index] {
                continue;
            }
            if same_file(&candidate.file, &candidate.target) {
                continue;
            }
            if fs::symlink_metadata(&candidate.target).is_ok()
                && !active_sources.contains(&lookup_key(&candidate.target))
            {
                active[index] = false;
                changed = true;
                let outcome = &mut outcomes[candidate.outcome];
                outcome.status = "skipped";
                outcome.detail = Some("目标已存在".to_string());
            }
        }
        if !changed {
            break;
        }
    }

    let mut ops = Vec::new();
    if !preview {
        for (index, candidate) in candidates.iter().enumerate() {
            if active[index] {
                ops.push(Op {
                    source: candidate.file.clone(),
                    target: candidate.target.clone(),
                    outcome: candidate.outcome,
                });
            }
        }
    }

    (outcomes, ops)
}

pub(super) fn apply_ops(ops: &[Op], outcomes: &mut [Outcome]) {
    let mut temps = Vec::with_capacity(ops.len());
    for (index, op) in ops.iter().enumerate() {
        let Some(temp) = temporary_path(&op.source, index) else {
            outcomes[op.outcome].status = "failed";
            outcomes[op.outcome].detail = Some("无法生成临时文件名".to_string());
            rollback(ops, &temps, 0);
            finish_aborted(ops, outcomes);
            return;
        };
        if let Err(err) = fs::rename(&op.source, &temp) {
            outcomes[op.outcome].status = "failed";
            outcomes[op.outcome].detail = Some(format!("移动到临时名失败：{err}"));
            rollback(ops, &temps, 0);
            finish_aborted(ops, outcomes);
            return;
        }
        temps.push(temp);
    }

    for (index, op) in ops.iter().enumerate() {
        if let Err(err) = fs::rename(&temps[index], &op.target) {
            outcomes[op.outcome].status = "failed";
            outcomes[op.outcome].detail = Some(format!("落盘失败：{err}"));
            rollback(ops, &temps, index);
            finish_aborted(ops, outcomes);
            return;
        }
        outcomes[op.outcome].status = "renamed";
    }
}

pub(super) fn rollback(ops: &[Op], temps: &[PathBuf], finalized: usize) {
    for index in (0..finalized).rev() {
        if temps[index].exists() {
            continue;
        }
        let _ = fs::rename(&ops[index].target, &temps[index]);
    }
    for (op, temp) in ops.iter().zip(temps).rev() {
        if temp.exists() {
            let _ = fs::rename(temp, &op.source);
        }
    }
}

pub(super) fn finish_aborted(ops: &[Op], outcomes: &mut [Outcome]) {
    for op in ops {
        let outcome = &mut outcomes[op.outcome];
        if outcome.status == "pending" || outcome.status == "renamed" {
            outcome.status = "skipped";
            outcome.detail = Some("批次中止，已回滚".to_string());
        }
    }
}

pub(super) fn temporary_path(source: &Path, index: usize) -> Option<PathBuf> {
    let parent = source.parent().unwrap_or_else(|| Path::new("."));
    for attempt in 0..1000 {
        let candidate = parent.join(format!(
            ".fcmd-rename-{}-{index}-{attempt}",
            std::process::id()
        ));
        if !candidate.exists() {
            return Some(candidate);
        }
    }
    None
}

pub(super) fn case_insensitive_platform() -> bool {
    cfg!(any(windows, target_os = "macos"))
}

pub(super) fn normalize_component(name: &str) -> String {
    if case_insensitive_platform() {
        name.to_lowercase()
    } else {
        name.to_string()
    }
}

pub(super) fn lookup_key(path: &Path) -> PathBuf {
    if let Ok(canonical) = fs::canonicalize(path) {
        let text = canonical.to_string_lossy();
        return PathBuf::from(normalize_component(&text));
    }
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => {
            fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf())
        }
        _ => fs::canonicalize(".").unwrap_or_default(),
    };
    let name = path
        .file_name()
        .map(|name| normalize_component(&name.to_string_lossy()))
        .unwrap_or_default();
    parent.join(name)
}

pub(super) fn same_file(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    if left.exists() && right.exists() {
        return lookup_key(left) == lookup_key(right);
    }
    false
}
