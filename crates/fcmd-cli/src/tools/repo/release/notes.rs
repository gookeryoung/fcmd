//! 发布说明：骨架、草稿标记与从 git 记录汇总的草稿内容。

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NotesState {
    Filled,
    Draft { items: usize },
    Skeleton,
    Missing,
}

/// 一个待写入说明的提交条目。
#[derive(Debug, Clone)]
pub(super) struct CommitItem {
    pub(super) sha: String,
    pub(super) kind: String,
    pub(super) scope: Option<String>,
    pub(super) summary: String,
    pub(super) breaking: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Section {
    Feature,
    Change,
    Maintenance,
    Other,
}

impl CommitItem {
    pub(super) fn section(&self) -> Section {
        match self.kind.as_str() {
            "feat" => Section::Feature,
            "fix" | "perf" | "refactor" | "revert" => Section::Change,
            "docs" | "test" | "style" | "build" | "ci" | "chore" => Section::Maintenance,
            _ => Section::Other,
        }
    }

    /// 发版提交本身不进说明：重跑时它已经在历史里。
    pub(super) fn is_release_commit(&self) -> bool {
        self.kind == "chore" && self.scope.as_deref() == Some("release")
    }

    pub(super) fn bullet(&self) -> String {
        match &self.scope {
            Some(scope) => format!("**{scope}**：{}（`{}`）", self.summary, self.sha),
            None => format!("{}（`{}`）", self.summary, self.sha),
        }
    }
}

/// 从上一个 tag 到 HEAD 的提交汇总。
#[derive(Debug, Clone)]
pub(super) struct Draft {
    pub(super) range: String,
    pub(super) shallow: bool,
    pub(super) items: Vec<CommitItem>,
}

pub(super) fn notes_state(path: &Path) -> Result<NotesState, FcmdError> {
    match std::fs::read_to_string(path) {
        Ok(text) if text.contains(DRAFT_MARKER) => Ok(NotesState::Draft {
            items: draft_items(&text),
        }),
        Ok(text) if text.contains(SKELETON_MARKER) || text.trim().is_empty() => {
            Ok(NotesState::Skeleton)
        }
        Ok(_) => Ok(NotesState::Filled),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(NotesState::Missing),
        Err(err) => Err(FcmdError::failure(format!(
            "读不了 {}：{err}",
            path.display()
        ))),
    }
}

pub(super) fn draft_items(text: &str) -> usize {
    text.lines()
        .find(|line| line.contains(DRAFT_MARKER))
        .and_then(|line| line.split("items=").nth(1))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|value| value.parse().ok())
        .unwrap_or(0)
}

/// 上一个版本 tag：只认 `v` 开头的版本号，避免被别的 tag 干扰。
pub(super) fn last_release_tag(root: &Path) -> Option<String> {
    let output = gitops::run_git(
        root,
        &["describe", "--tags", "--abbrev=0", "--match", "v[0-9]*"],
    )
    .ok()?;
    if !output.success() {
        return None;
    }
    let tag = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (!tag.is_empty()).then_some(tag)
}

pub(super) fn shallow_repo(root: &Path) -> bool {
    gitops::run_git(root, &["rev-parse", "--is-shallow-repository"])
        .ok()
        .filter(|output| output.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim() == "true")
        .unwrap_or(false)
}

pub(super) fn collect_draft(root: &Path) -> Draft {
    let baseline = last_release_tag(root);
    let range = match baseline.as_deref() {
        Some(tag) => format!("{tag}..HEAD"),
        None => "全部历史".to_string(),
    };
    let mut items = collect_commits(root, baseline.as_deref());
    items.reverse();
    Draft {
        range,
        shallow: shallow_repo(root),
        items,
    }
}

pub(super) fn collect_commits(root: &Path, baseline: Option<&str>) -> Vec<CommitItem> {
    let range = baseline
        .map(|tag| format!("{tag}..HEAD"))
        .unwrap_or_else(|| "HEAD".to_string());
    let output = match gitops::run_git(
        root,
        &["log", "--no-merges", "--format=%h%x1f%s%x1f%b%x1e", &range],
    ) {
        Ok(output) if output.success() => output,
        _ => return Vec::new(),
    };
    let text = String::from_utf8_lossy(&output.stdout);
    text.split('\u{1e}')
        .filter_map(parse_record)
        .filter(|item| !item.is_release_commit())
        .collect()
}

pub(super) fn parse_record(record: &str) -> Option<CommitItem> {
    let record = record.trim_matches('\n');
    if record.trim().is_empty() {
        return None;
    }
    let mut parts = record.splitn(3, '\u{1f}');
    let sha = parts.next()?.trim().to_string();
    let subject = parts.next()?.trim().to_string();
    let body = parts.next().unwrap_or("");
    if sha.is_empty() || subject.is_empty() {
        return None;
    }
    let (kind, scope, summary, mut breaking) = match split_subject(&subject) {
        Some((kind, scope, summary, breaking)) => (kind, scope, summary, breaking),
        None => (String::new(), None, subject, false),
    };
    breaking = breaking || has_breaking_footer(body);
    Some(CommitItem {
        sha,
        kind,
        scope,
        summary,
        breaking,
    })
}

/// `type(scope)!: 摘要`；不符合约定式的返回 `None`，由调用方原样保留。
pub(super) fn split_subject(subject: &str) -> Option<(String, Option<String>, String, bool)> {
    let colon = subject.find(": ")?;
    let head = subject[..colon].trim();
    let summary = subject[colon + 2..].trim();
    if summary.is_empty() {
        return None;
    }
    let (head, breaking) = match head.strip_suffix('!') {
        Some(rest) => (rest, true),
        None => (head, false),
    };
    let (kind, scope) = match head.find('(') {
        Some(open) if head.ends_with(')') && open + 1 < head.len() - 1 => (
            &head[..open],
            Some(head[open + 1..head.len() - 1].to_string()),
        ),
        Some(_) => return None,
        None => (head, None),
    };
    if kind.is_empty() || !kind.chars().all(|ch| ch.is_ascii_lowercase()) {
        return None;
    }
    Some((kind.to_string(), scope, summary.to_string(), breaking))
}

pub(super) fn has_breaking_footer(body: &str) -> bool {
    body.lines().any(|line| {
        let line = line.trim_start();
        line.starts_with("BREAKING CHANGE:") || line.starts_with("BREAKING-CHANGE:")
    })
}

pub(super) fn draft_notes(tag: &str, draft: &Draft) -> String {
    let total = draft.items.len();
    let shallow = if draft.shallow {
        "（浅克隆，历史可能不全）"
    } else {
        ""
    };
    let mut out = String::new();
    out.push_str(&format!("# {tag}\n\n"));
    out.push_str(&format!(
        "> 自动汇总自 {}，共 {total} 条提交{shallow}；请补一句概括，并删掉本行。\n\n",
        draft.range
    ));

    out.push_str("## 包含\n\n");
    let feature: Vec<&CommitItem> = draft
        .items
        .iter()
        .filter(|item| item.section() == Section::Feature)
        .collect();
    push_items(&mut out, &feature, &draft.range);

    out.push_str("## 这一版改了什么\n\n");
    let changed: Vec<&CommitItem> = draft
        .items
        .iter()
        .filter(|item| item.section() == Section::Change)
        .collect();
    push_items(&mut out, &changed, &draft.range);

    out.push_str("## 升级说明\n\n");
    let breaking: Vec<&CommitItem> = draft.items.iter().filter(|item| item.breaking).collect();
    if breaking.is_empty() {
        out.push_str("- 无破坏性变更。\n\n");
    } else {
        for item in breaking.iter().take(MAX_ITEMS) {
            out.push_str(&format!("- {}\n", item.bullet()));
        }
        out.push('\n');
    }

    let maintenance: Vec<&CommitItem> = draft
        .items
        .iter()
        .filter(|item| item.section() == Section::Maintenance)
        .collect();
    if !maintenance.is_empty() {
        out.push_str("## 维护\n\n");
        out.push_str(&format!(
            "- 文档 / 测试 / 样式 / 构建 / CI / 杂项共 {} 项；完整列表见 `git log {}`。\n\n",
            maintenance.len(),
            draft.range
        ));
    }

    let other: Vec<&CommitItem> = draft
        .items
        .iter()
        .filter(|item| item.section() == Section::Other)
        .collect();
    if !other.is_empty() {
        out.push_str("## 其他改动\n\n");
        push_items(&mut out, &other, &draft.range);
    }

    out.push_str(&format!(
        "{DRAFT_MARKER} items={total} range={}：审阅后删掉本行 -->\n",
        draft.range
    ));
    out
}

pub(super) fn push_items(out: &mut String, items: &[&CommitItem], range: &str) {
    if items.is_empty() {
        out.push_str("- 无。\n\n");
        return;
    }
    for item in items.iter().take(MAX_ITEMS) {
        out.push_str(&format!("- {}\n", item.bullet()));
    }
    if items.len() > MAX_ITEMS {
        out.push_str(&format!(
            "- …另有 {} 条，见 `git log {range}`\n",
            items.len() - MAX_ITEMS
        ));
    }
    out.push('\n');
}

pub(super) fn skeleton(tag: &str) -> String {
    format!(
        "# {tag}\n\n一句话概括这个版本。\n\n## 包含\n\n- \n\n## 这一版改了什么\n\n- \n\n## 升级说明\n\n- 无破坏性变更。\n\n\
         {SKELETON_MARKER} 写完删掉本行；留着会在预检里提示「还是骨架」。-->\n"
    )
}

pub(super) fn write_notes(
    path: &Path,
    notes_rel: &str,
    tag: &str,
    draft: &Draft,
) -> Result<(), FcmdError> {
    // 老仓库没有 docs/releases 也能建。
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| FcmdError::failure(format!("建不了 {notes_rel} 的目录：{err}")))?;
    }
    let body = if draft.items.is_empty() {
        skeleton(tag)
    } else {
        draft_notes(tag, draft)
    };
    fcmd_core::fsutil::write_atomic(path, body.as_bytes()).map_err(|err| {
        let message = format!("写不了 {notes_rel}：{err}");
        if err.is_symlink_precondition() {
            FcmdError::precondition(message).with_hint("检查目标路径的符号链接后重试")
        } else {
            FcmdError::failure(message)
        }
    })
}
