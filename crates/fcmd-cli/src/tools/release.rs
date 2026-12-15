//! `fcmd release`：跨仓库的发版准备（ADR 0016）。
//!
//! 只做「发版前可判定」的那一段：预检 → 版本同步 → 说明骨架 → 门禁 → 提交 →
//! tag → 推送。构建、签名与上传仍归各仓库的流水线，命令只把下一步写清楚。
//!
//! 只有两个入口：默认预演（只读），`--apply` 顺序跑完全部步骤。

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Instant;

use clap::Args;
use fcmd_core::style::Style;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::Serialize;

pub const NAME: &str = "release";

/// 骨架里的标记：`SKELETON_MARKER` 出现说明说明还没写完。
const SKELETON_MARKER: &str = "<!-- fcmd:release-skeleton";
/// 草稿标记：由 `git log` 汇总生成，人没过一遍之前一直保留。
const DRAFT_MARKER: &str = "<!-- fcmd:release-draft";
/// 每个段落最多列出的条目数；超出只留一句「另有 N 条」。
const MAX_ITEMS: usize = 20;
/// 发版分支：两个仓库都只在 main 上打 tag。
const DEFAULT_BRANCH: &str = "main";
/// 版本准备状态：写在 `.git/` 里，不提交；让 `--apply` 重跑时沿用同一版本。
const MARKER: &str = "fcmd-release";

#[derive(Debug, Args)]
#[command(disable_version_flag = true)]
pub struct ReleaseArgs {
    /// 仓库根目录
    #[arg(long, value_name = "DIR", default_value = ".")]
    pub root: PathBuf,

    /// 目标版本（默认在当前版本上 +1 patch；`--apply` 之后沿用同一版本）
    #[arg(long, value_name = "X.Y.Z")]
    pub version: Option<String>,

    /// 执行：版本同步 → 说明骨架 → 门禁 → 提交 → tag → 推送
    #[arg(long)]
    pub apply: bool,

    /// 推送远端；默认优先 cnb，其次 origin
    #[arg(long, value_name = "NAME")]
    pub remote: Option<String>,

    /// 跳过 fmt / clippy / test（CI 仍会跑全量门禁）
    #[arg(long)]
    pub no_gates: bool,

    /// 重新生成发布说明草稿（只覆盖草稿或骨架，不覆盖已填写的内容）
    #[arg(long)]
    pub notes_refresh: bool,
}

pub fn run(ctx: &Ctx, args: &ReleaseArgs) -> ToolResult {
    run_release(ctx, args)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Plan,
    Apply,
}

impl Stage {
    fn from_args(args: &ReleaseArgs) -> Self {
        if args.apply { Self::Apply } else { Self::Plan }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Plan => "预演（只读：不改文件、不跑门禁）",
            Self::Apply => "执行（版本 → 说明 → 门禁 → 提交 → tag → 推送）",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Level {
    Ok,
    Warn,
    Error,
}

#[derive(Debug, Clone, Serialize)]
struct Check {
    id: &'static str,
    level: Level,
    message: String,
}

impl Check {
    fn ok(id: &'static str, message: impl Into<String>) -> Self {
        Self {
            id,
            level: Level::Ok,
            message: message.into(),
        }
    }

    fn warn(id: &'static str, message: impl Into<String>) -> Self {
        Self {
            id,
            level: Level::Warn,
            message: message.into(),
        }
    }

    fn error(id: &'static str, message: impl Into<String>) -> Self {
        Self {
            id,
            level: Level::Error,
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum StepStatus {
    Planned,
    Done,
    Skipped,
}

#[derive(Debug, Clone, Serialize)]
struct Step {
    id: &'static str,
    status: StepStatus,
    detail: String,
}

impl Step {
    fn planned(id: &'static str, detail: impl Into<String>) -> Self {
        Self {
            id,
            status: StepStatus::Planned,
            detail: detail.into(),
        }
    }

    fn label(&self) -> &'static str {
        match self.id {
            "bump" => "版本同步",
            "notes" => "发布说明",
            "gates" => "门禁",
            "commit" => "提交",
            "tag" => "tag",
            "push" => "推送",
            other => other,
        }
    }
}

#[derive(Debug, Serialize)]
struct VersionPair {
    from: String,
    to: String,
    tag: String,
}

#[derive(Debug, Serialize)]
struct Report {
    project: &'static str,
    root: String,
    stage: Stage,
    version: VersionPair,
    checks: Vec<Check>,
    steps: Vec<Step>,
    files: Vec<String>,
    next: Vec<String>,
}

fn run_release(ctx: &Ctx, args: &ReleaseArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let stage = Stage::from_args(args);
    let root = args.root.as_path();

    if !root.is_dir() {
        return Err(FcmdError::precondition(format!(
            "目录不存在：{}",
            root.display()
        )));
    }

    let profile = detect_profile(root)?;
    ensure_git_repo(root)?;
    let remote = match args.remote.clone().or_else(|| detect_remote(root)) {
        Some(name) => name,
        None => "origin".to_string(),
    };

    let current = read_current_version(root)?;
    let marker = read_marker(root);
    let target = match args.version.as_deref() {
        Some(raw) => Version::parse(raw)
            .ok_or_else(|| FcmdError::data(format!("版本号不合法：{raw}（要 x.y.z）")))?,
        None => match marker {
            Some(prepared) if prepared >= current => prepared,
            _ => current.next_patch(),
        },
    };

    // 同版本是「从上次没跑完的地方继续」；降级需要显式改版本文件，不在这里支持。
    if target < current {
        return Err(FcmdError::data(format!(
            "禁止降级：{current} -> {target}；版本号只增不减"
        )));
    }

    let tag = format!("v{target}");
    let notes_rel = format!("docs/releases/{tag}.md");
    let notes_path = root.join(&notes_rel);
    let branch = git_branch(root)?;
    let dirty = git_dirty(root)?;
    let local_tag = tag_exists(root, &tag)?;

    // `--apply` 会推送，先把远端状态拉下来；预演保持离线，不碰网络。
    let remote_result = if stage >= Stage::Apply && profile.tag_supported {
        Some(remote_snapshot(root, &remote, &branch, &tag))
    } else {
        None
    };
    let remote_tag = matches!(&remote_result, Some(Ok(state)) if state.tag_exists);

    let mut checks: Vec<Check> = Vec::new();
    let mut errors: Vec<Check> = Vec::new();

    push_check(
        &mut checks,
        &mut errors,
        Check::ok("project", format!("{}：{}", profile.id, profile.title)),
    );

    if branch == DEFAULT_BRANCH {
        push_check(&mut checks, &mut errors, Check::ok("branch", "分支 main"));
    } else {
        push_check(
            &mut checks,
            &mut errors,
            Check::warn("branch", format!("当前分支 {branch}，发版应从 main 开始")),
        );
    }

    if dirty == 0 {
        push_check(
            &mut checks,
            &mut errors,
            Check::ok("worktree", "工作区干净"),
        );
    } else {
        push_check(
            &mut checks,
            &mut errors,
            Check::warn(
                "worktree",
                format!("工作区还有 {dirty} 个未提交文件；提交时只暂存发版相关路径"),
            ),
        );
    }

    let version_problems = check_versions(root, profile, &current);
    if version_problems.is_empty() {
        push_check(
            &mut checks,
            &mut errors,
            Check::ok("version", format!("版本落点一致：{current} → {target}")),
        );
    } else {
        push_check(
            &mut checks,
            &mut errors,
            Check::error(
                "version",
                format!("版本落点不一致：{}", version_problems.join("；")),
            ),
        );
    }

    let tag_at_head = local_tag && tag_points_head(root, &tag)?;
    if remote_tag {
        push_check(
            &mut checks,
            &mut errors,
            Check::error("tag", format!("远端 {} 已有 tag {tag}", remote)),
        );
    } else if local_tag && !tag_at_head {
        push_check(
            &mut checks,
            &mut errors,
            Check::error("tag", format!("本地 tag {tag} 指向别的提交，换一个版本号")),
        );
    } else if local_tag {
        push_check(
            &mut checks,
            &mut errors,
            Check::warn(
                "tag",
                format!("本地已有 tag {tag}（指向当前提交），将直接推送"),
            ),
        );
    } else {
        push_check(
            &mut checks,
            &mut errors,
            Check::ok("tag", format!("tag {tag} 未被占用")),
        );
    }

    let draft = collect_draft(root);
    match notes_state(&notes_path)? {
        NotesState::Filled => push_check(
            &mut checks,
            &mut errors,
            Check::ok("notes", format!("发布说明 {notes_rel} 已填写")),
        ),
        NotesState::Draft { items } => push_check(
            &mut checks,
            &mut errors,
            Check::warn(
                "notes",
                format!("{notes_rel} 是自动草稿（{items} 条），发布前建议过一遍措辞"),
            ),
        ),
        NotesState::Skeleton => push_check(
            &mut checks,
            &mut errors,
            Check::warn(
                "notes",
                format!("{notes_rel} 还是骨架，发布前建议补写（--notes-refresh 可按历史汇总）"),
            ),
        ),
        NotesState::Missing if stage >= Stage::Apply && draft.items.is_empty() => push_check(
            &mut checks,
            &mut errors,
            Check::ok(
                "notes",
                format!(
                    "将创建 {notes_rel}（骨架：{} 没有可汇总的提交）",
                    draft.range
                ),
            ),
        ),
        NotesState::Missing if stage >= Stage::Apply => push_check(
            &mut checks,
            &mut errors,
            Check::ok(
                "notes",
                format!(
                    "将创建 {notes_rel}（自动汇总 {} 条，{}）",
                    draft.items.len(),
                    draft.range
                ),
            ),
        ),
        NotesState::Missing => push_check(
            &mut checks,
            &mut errors,
            Check::warn(
                "notes",
                format!(
                    "缺少 {notes_rel}（--apply 时按 {} 汇总 {} 条创建）",
                    draft.range,
                    draft.items.len()
                ),
            ),
        ),
    }

    if let Some(readme_rel) = profile.readme {
        let readme = std::fs::read_to_string(root.join(readme_rel));
        let wanted = format!("/-/releases/tag/{tag}");
        match readme {
            Ok(text) if text.contains(&wanted) => push_check(
                &mut checks,
                &mut errors,
                Check::ok("readme", format!("{readme_rel} 下载链接已指向 {tag}")),
            ),
            Ok(_) => push_check(
                &mut checks,
                &mut errors,
                Check::warn(
                    "readme",
                    format!("{readme_rel} 下载链接未指向 {tag}（发版前手改）"),
                ),
            ),
            Err(err) => push_check(
                &mut checks,
                &mut errors,
                Check::error("readme", format!("读不了 {readme_rel}：{err}")),
            ),
        }
    }

    if !profile.tag_supported {
        push_check(
            &mut checks,
            &mut errors,
            Check::ok(
                "tag-flow",
                "本命令只到提交；tag 由 make release 打（make push → make release）",
            ),
        );
    } else {
        push_check(
            &mut checks,
            &mut errors,
            Check::ok("tag-flow", "tag 触发 CI 构建与发布，本命令不打包"),
        );
    }

    match remote_result {
        None => {}
        Some(Ok(state)) if state.behind > 0 => push_check(
            &mut checks,
            &mut errors,
            Check::error(
                "remote",
                format!("落后 {} 个提交（{}），先 pull 再发版", state.behind, remote),
            ),
        ),
        Some(Ok(state)) if state.ahead > 0 => push_check(
            &mut checks,
            &mut errors,
            Check::ok(
                "remote",
                format!("与 {} 同步（本地领先 {} 个提交）", remote, state.ahead),
            ),
        ),
        Some(Ok(_)) => push_check(
            &mut checks,
            &mut errors,
            Check::ok("remote", format!("与 {} 同步", remote)),
        ),
        Some(Err(message)) => push_check(&mut checks, &mut errors, Check::error("remote", message)),
    }

    let gate_count = profile.gates.len();
    if stage >= Stage::Apply && args.no_gates {
        push_check(
            &mut checks,
            &mut errors,
            Check::warn("gates", "门禁已跳过（--no-gates），CI 仍会跑全量"),
        );
    } else if stage >= Stage::Apply {
        push_check(
            &mut checks,
            &mut errors,
            Check::ok("gates", format!("门禁 {gate_count} 条")),
        );
    } else {
        push_check(
            &mut checks,
            &mut errors,
            Check::ok("gates", format!("门禁 {gate_count} 条（--apply 时运行）")),
        );
    }

    let notes_detail = if draft.items.is_empty() {
        notes_rel.clone()
    } else {
        format!(
            "{notes_rel}（自动汇总 {} 条，{}）",
            draft.items.len(),
            draft.range
        )
    };

    let mut report = Report {
        project: profile.id,
        root: root.display().to_string(),
        stage,
        version: VersionPair {
            from: current.to_string(),
            to: target.to_string(),
            tag: tag.clone(),
        },
        checks,
        steps: planned_steps(profile, &tag, &notes_detail, &remote, &branch),
        files: Vec::new(),
        next: next_steps(profile, stage, &notes_rel),
    };

    if !errors.is_empty() {
        if !printer.is_json() {
            printer.block(&render(&report, &printer));
        }
        let details = serde_json::to_value(&errors)
            .map_err(|err| FcmdError::internal(format!("序列化预检明细失败：{err}")))?;
        return Err(FcmdError::precondition_with_details(
            format!("发版预检未通过：{} 项", errors.len()),
            details,
        ));
    }

    if stage >= Stage::Apply {
        execute(
            ctx,
            &printer,
            root,
            profile,
            &current,
            &target,
            &remote,
            args,
            &mut report,
        )?;
    }

    if printer.is_json() {
        printer.data(&report);
    } else {
        printer.block(&render(&report, &printer));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn execute(
    ctx: &Ctx,
    printer: &Printer,
    root: &Path,
    profile: &ProfileDef,
    current: &Version,
    target: &Version,
    remote: &str,
    args: &ReleaseArgs,
    report: &mut Report,
) -> ToolResult {
    let notes_rel = format!("docs/releases/{}.md", report.version.tag);
    let notes_path = root.join(&notes_rel);

    // 1. 版本同步
    let mut changed: Vec<String> = Vec::new();
    for item in profile.targets {
        if sync_target(root, item, current, target)? {
            push_unique(&mut changed, item.path().to_string());
        }
    }
    verify_versions(root, profile, target)?;
    if changed.is_empty() {
        set_step(
            &mut report.steps,
            "bump",
            StepStatus::Skipped,
            format!("版本已是 {target}"),
        );
    } else {
        set_step(
            &mut report.steps,
            "bump",
            StepStatus::Done,
            changed.join("、"),
        );
        report.files.extend(changed);
    }
    write_marker(root, target)?;

    // 2. 说明：缺失时按 git 历史生成草稿；已有草稿不自动覆盖
    let draft = collect_draft(root);
    let state = notes_state(&notes_path)?;
    let mut wrote = false;
    let detail = match state {
        NotesState::Missing => {
            write_notes(&notes_path, &notes_rel, &report.version.tag, &draft)?;
            wrote = true;
            if draft.items.is_empty() {
                format!("新建 {notes_rel}（骨架：{} 没有可汇总的提交）", draft.range)
            } else {
                format!(
                    "新建 {notes_rel}（自动汇总 {} 条，{}）",
                    draft.items.len(),
                    draft.range
                )
            }
        }
        NotesState::Filled => {
            if args.notes_refresh {
                format!("已填写，不覆盖（要重写请先删掉 {notes_rel}）")
            } else {
                "已填写".to_string()
            }
        }
        NotesState::Skeleton | NotesState::Draft { .. }
            if args.notes_refresh && draft.items.is_empty() =>
        {
            format!("没有可汇总的提交，保留原文（{}）", draft.range)
        }
        NotesState::Skeleton | NotesState::Draft { .. } if args.notes_refresh => {
            write_notes(&notes_path, &notes_rel, &report.version.tag, &draft)?;
            wrote = true;
            format!(
                "刷新 {notes_rel}（自动汇总 {} 条，{}）",
                draft.items.len(),
                draft.range
            )
        }
        NotesState::Skeleton => "已存在（骨架）".to_string(),
        NotesState::Draft { items } => format!("已存在（草稿 {items} 条）"),
    };
    set_step(
        &mut report.steps,
        "notes",
        if wrote {
            StepStatus::Done
        } else {
            StepStatus::Skipped
        },
        detail,
    );
    if wrote {
        push_unique(&mut report.files, notes_rel.clone());
    }

    // 3. 门禁
    if args.no_gates {
        set_step(
            &mut report.steps,
            "gates",
            StepStatus::Skipped,
            "已跳过（--no-gates）".to_string(),
        );
    } else {
        let started = Instant::now();
        for command in profile.gates {
            let step_started = Instant::now();
            let output = run_command(root, command)?;
            if !output.status.success() {
                let stdout = String::from_utf8_lossy(&output.stdout);
                let stderr = String::from_utf8_lossy(&output.stderr);
                if !ctx.json {
                    printer.fail(format!("门禁失败：{}", command.join(" ")));
                }
                eprintln!("{stdout}{stderr}");
                return Err(FcmdError::failure(format!(
                    "门禁失败：{}（退出码 {}）",
                    command.join(" "),
                    output.status.code().unwrap_or(-1)
                )));
            }
            printer.ok(format!(
                "{}  {:.1}s",
                command.join(" "),
                step_started.elapsed().as_secs_f64()
            ));
        }
        set_step(
            &mut report.steps,
            "gates",
            StepStatus::Done,
            format!(
                "{} 条通过（{:.1}s）",
                profile.gates.len(),
                started.elapsed().as_secs_f64()
            ),
        );
    }

    // 4. 提交：只暂存发版相关路径，不用 `git add -A`
    let message = format!("chore(release): {}", report.version.tag);
    let mut paths: Vec<String> = profile
        .targets
        .iter()
        .map(TargetDef::path)
        .filter(|path| root.join(path).exists())
        .map(str::to_string)
        .collect();
    paths.push(notes_rel.clone());
    if let Some(readme) = profile.readme {
        paths.push(readme.to_string());
    }
    if git_commit(root, &paths, &message)? {
        set_step(&mut report.steps, "commit", StepStatus::Done, message);
    } else {
        set_step(
            &mut report.steps,
            "commit",
            StepStatus::Skipped,
            "没有改动，跳过提交".to_string(),
        );
    }

    // 5. tag：只有 fcmd 由本命令打；已指向当前提交就复用
    if profile.tag_supported {
        let tag = report.version.tag.clone();
        if tag_exists(root, &tag)? {
            set_step(
                &mut report.steps,
                "tag",
                StepStatus::Skipped,
                format!("复用已有 tag {tag}"),
            );
        } else {
            git_tag(root, &tag)?;
            set_step(&mut report.steps, "tag", StepStatus::Done, tag);
        }
    } else {
        set_step(
            &mut report.steps,
            "tag",
            StepStatus::Skipped,
            "由 make release 打".to_string(),
        );
    }

    // 6. 推送：分支先到、tag 后到，避免 tag_push 拉到旧代码
    if profile.tag_supported {
        let branch = git_branch(root)?;
        git_push(root, remote, &branch, &report.version.tag)?;
        set_step(
            &mut report.steps,
            "push",
            StepStatus::Done,
            format!("{} 的分支与 {}", remote, report.version.tag),
        );
    } else {
        set_step(
            &mut report.steps,
            "push",
            StepStatus::Skipped,
            "由 make push 完成".to_string(),
        );
    }
    clear_marker(root);

    Ok(())
}

fn push_check(checks: &mut Vec<Check>, errors: &mut Vec<Check>, check: Check) {
    if check.level == Level::Error {
        errors.push(check.clone());
    }
    checks.push(check);
}

fn set_step(steps: &mut [Step], id: &str, status: StepStatus, detail: String) {
    if let Some(step) = steps.iter_mut().find(|step| step.id == id) {
        step.status = status;
        step.detail = detail;
    }
}

fn push_unique(items: &mut Vec<String>, value: String) {
    if !items.contains(&value) {
        items.push(value);
    }
}

// ---------------------------------------------------------------------------
// 项目识别与版本落点
// ---------------------------------------------------------------------------

struct ProfileDef {
    id: &'static str,
    title: &'static str,
    targets: &'static [TargetDef],
    gates: &'static [&'static [&'static str]],
    readme: Option<&'static str>,
    tag_supported: bool,
}

enum TargetDef {
    WorkspaceVersion(&'static str),
    PackageVersion(&'static str),
    JsonVersion(&'static str),
    LockPackages {
        path: &'static str,
        names: &'static [&'static str],
        optional: bool,
    },
    VersionTag(&'static str),
}

impl TargetDef {
    fn path(&self) -> &'static str {
        match self {
            Self::WorkspaceVersion(path)
            | Self::PackageVersion(path)
            | Self::JsonVersion(path)
            | Self::VersionTag(path) => path,
            Self::LockPackages { path, .. } => path,
        }
    }
}

const FCMD: ProfileDef = ProfileDef {
    id: "fcmd",
    title: "Cargo workspace + maturin wheel",
    targets: &[
        TargetDef::WorkspaceVersion("Cargo.toml"),
        TargetDef::LockPackages {
            path: "Cargo.lock",
            names: &["fcmd-core", "fcmd-cli", "fcmd-py"],
            optional: false,
        },
    ],
    gates: &[
        &["cargo", "fmt", "--all", "--", "--check"],
        &[
            "cargo",
            "clippy",
            "-p",
            "fcmd-core",
            "-p",
            "fcmd-cli",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
        &["cargo", "test", "-p", "fcmd-core", "-p", "fcmd-cli"],
    ],
    readme: None,
    tag_supported: true,
};

const SPEEDA: ProfileDef = ProfileDef {
    id: "speeda",
    title: "Tauri 桌面 + OCI Windows 制品",
    targets: &[
        TargetDef::WorkspaceVersion("Cargo.toml"),
        TargetDef::PackageVersion("apps/desktop/src-tauri/Cargo.toml"),
        TargetDef::JsonVersion("apps/desktop/package.json"),
        TargetDef::JsonVersion("apps/desktop/src-tauri/tauri.conf.json"),
        TargetDef::LockPackages {
            path: "Cargo.lock",
            names: &["speeda-core", "speeda-server", "speeda-cli"],
            optional: false,
        },
        TargetDef::LockPackages {
            path: "apps/desktop/src-tauri/Cargo.lock",
            names: &[
                "speeda-core",
                "speeda-server",
                "speeda-cli",
                "speeda-desktop",
            ],
            optional: true,
        },
        TargetDef::VersionTag("apps/desktop/src/App.svelte"),
    ],
    gates: &[
        &["cargo", "fmt", "--all", "--", "--check"],
        &[
            "cargo",
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
        &["cargo", "test", "--workspace"],
    ],
    readme: Some("README.md"),
    tag_supported: false,
};

fn detect_profile(root: &Path) -> Result<&'static ProfileDef, FcmdError> {
    let is_speeda = root
        .join("apps/desktop/src-tauri/tauri.conf.json")
        .is_file()
        && root.join("crates/core/Cargo.toml").is_file();
    if is_speeda {
        return Ok(&SPEEDA);
    }
    let is_fcmd =
        root.join("crates/fcmd-core/Cargo.toml").is_file() && root.join("pyproject.toml").is_file();
    if is_fcmd {
        return Ok(&FCMD);
    }
    Err(FcmdError::precondition(format!(
        "{} 既不是 fcmd 也不是 speeda 仓库：找不到 crates/fcmd-core 或 apps/desktop/src-tauri/tauri.conf.json",
        root.display()
    )))
}

fn read_current_version(root: &Path) -> Result<Version, FcmdError> {
    let text = std::fs::read_to_string(root.join("Cargo.toml"))
        .map_err(|err| FcmdError::precondition(format!("读不了 Cargo.toml：{err}")))?;
    let raw = find_section_version(&text, "[workspace.package]")
        .ok_or_else(|| FcmdError::precondition("Cargo.toml 缺少 [workspace.package] 的 version"))?;
    Version::parse(&raw).ok_or_else(|| FcmdError::data(format!("当前版本不是 x.y.z：{raw}")))
}

fn check_versions(root: &Path, profile: &ProfileDef, expected: &Version) -> Vec<String> {
    let mut problems = Vec::new();
    for item in profile.targets {
        match target_versions(root, item) {
            Ok(entries) => {
                for (label, raw) in entries {
                    match Version::parse(&raw) {
                        Some(version) if &version == expected => {}
                        Some(_) => problems.push(format!("{label} 是 {raw}")),
                        None => problems.push(format!("{label} 不是 x.y.z：{raw}")),
                    }
                }
            }
            Err(err) => problems.push(err.to_string()),
        }
    }
    problems
}

fn target_versions(root: &Path, item: &TargetDef) -> Result<Vec<(String, String)>, FcmdError> {
    match item {
        TargetDef::WorkspaceVersion(rel) => Ok(vec![(
            rel.to_string(),
            section_version(root, rel, "[workspace.package]")?,
        )]),
        TargetDef::PackageVersion(rel) => Ok(vec![(
            rel.to_string(),
            section_version(root, rel, "[package]")?,
        )]),
        TargetDef::JsonVersion(rel) => {
            let text = read_rel(root, rel)?;
            let value: serde_json::Value = serde_json::from_str(&text)
                .map_err(|err| FcmdError::data(format!("{rel} 不是合法 JSON：{err}")))?;
            let version = value
                .get("version")
                .and_then(|value| value.as_str())
                .ok_or_else(|| FcmdError::data(format!("{rel} 缺少 version 字段")))?;
            Ok(vec![(rel.to_string(), version.to_string())])
        }
        TargetDef::LockPackages {
            path,
            names,
            optional,
        } => {
            let full = root.join(path);
            if !full.exists() {
                return if *optional {
                    Ok(Vec::new())
                } else {
                    Err(FcmdError::precondition(format!("缺少 {path}")))
                };
            }
            let text = read_rel(root, path)?;
            let found = lock_packages(&text);
            Ok(names
                .iter()
                .filter_map(|name| {
                    found
                        .get(*name)
                        .map(|version| (format!("{path} 的 {name}"), version.clone()))
                })
                .collect())
        }
        TargetDef::VersionTag(_) => Ok(Vec::new()),
    }
}

fn section_version(root: &Path, rel: &str, section: &str) -> Result<String, FcmdError> {
    let text = read_rel(root, rel)?;
    find_section_version(&text, section)
        .ok_or_else(|| FcmdError::data(format!("{rel} 的 {section} 缺少 version")))
}

fn read_rel(root: &Path, rel: &str) -> Result<String, FcmdError> {
    std::fs::read_to_string(root.join(rel))
        .map_err(|err| FcmdError::precondition(format!("读不了 {rel}：{err}")))
}

fn verify_versions(root: &Path, profile: &ProfileDef, expected: &Version) -> Result<(), FcmdError> {
    let problems = check_versions(root, profile, expected);
    if problems.is_empty() {
        Ok(())
    } else {
        Err(FcmdError::internal(format!(
            "版本同步后仍不一致：{}",
            problems.join("；")
        )))
    }
}

fn sync_target(
    root: &Path,
    item: &TargetDef,
    current: &Version,
    target: &Version,
) -> Result<bool, FcmdError> {
    let next = target.to_string();
    match item {
        TargetDef::WorkspaceVersion(rel) => rewrite(root, rel, |text| {
            Ok(Some(replace_section_version(
                text,
                "[workspace.package]",
                &next,
            )))
        }),
        TargetDef::PackageVersion(rel) => rewrite(root, rel, |text| {
            Ok(Some(replace_section_version(text, "[package]", &next)))
        }),
        TargetDef::JsonVersion(rel) => rewrite(root, rel, |text| {
            let Some(updated) = replace_json_version(text, &next) else {
                return Ok(None);
            };
            let parsed: serde_json::Value = serde_json::from_str(&updated)
                .map_err(|err| FcmdError::internal(format!("改写 {rel} 后不是合法 JSON：{err}")))?;
            if parsed.get("version").and_then(|value| value.as_str()) != Some(next.as_str()) {
                return Err(FcmdError::internal(format!(
                    "改写 {rel} 后 version 字段不是 {next}"
                )));
            }
            Ok(Some(updated))
        }),
        TargetDef::LockPackages { path, names, .. } => {
            let full = root.join(path);
            if !full.exists() {
                return Ok(false);
            }
            rewrite(root, path, |text| {
                let (updated, changed) = replace_lock_versions(text, names, &next);
                if changed.is_empty() {
                    Ok(None)
                } else {
                    Ok(Some(updated))
                }
            })
        }
        TargetDef::VersionTag(rel) => {
            let from = format!("v{current}");
            let to = format!("v{target}");
            rewrite(root, rel, |text| {
                if !text.contains(&from) {
                    return Ok(None);
                }
                Ok(Some(text.replace(&from, &to)))
            })
        }
    }
}

fn rewrite<F>(root: &Path, rel: &str, edit: F) -> Result<bool, FcmdError>
where
    F: FnOnce(&str) -> Result<Option<String>, FcmdError>,
{
    let path = root.join(rel);
    let text = std::fs::read_to_string(&path)
        .map_err(|err| FcmdError::precondition(format!("读不了 {rel}：{err}")))?;
    let Some(updated) = edit(&text)? else {
        return Ok(false);
    };
    if updated == text {
        return Ok(false);
    }
    std::fs::write(&path, updated)
        .map_err(|err| FcmdError::failure(format!("写不了 {rel}：{err}")))?;
    Ok(true)
}

// ---------------------------------------------------------------------------
// 版本解析与文本改写（不引入 regex：按行处理，保留原排版）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Version {
    major: u64,
    minor: u64,
    patch: u64,
}

impl Version {
    fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.strip_prefix('v').unwrap_or(text);
        let mut parts = text.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
        })
    }

    fn next_patch(self) -> Self {
        Self {
            patch: self.patch + 1,
            ..self
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// 读 `[section]` 里第一行 `version = "x"`；`version.workspace = true` 不算。
fn find_section_version(text: &str, section: &str) -> Option<String> {
    let mut inside = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            inside = trimmed.trim_end() == section;
            continue;
        }
        if inside && let Some(version) = version_value(trimmed) {
            return Some(version);
        }
    }
    None
}

fn version_value(line: &str) -> Option<String> {
    let rest = line.strip_prefix("version")?;
    let rest = rest.trim_start().strip_prefix('=')?;
    let rest = rest.trim_start().strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn replace_section_version(text: &str, section: &str, next: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut inside = false;
    let mut replaced = false;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with('[') {
            inside = trimmed.trim_end() == section;
            out.push_str(line);
            continue;
        }
        if inside && !replaced && version_value(trimmed).is_some() {
            out.push_str(&replace_quoted(line, next));
            replaced = true;
            continue;
        }
        out.push_str(line);
    }
    out
}

fn replace_json_version(text: &str, next: &str) -> Option<String> {
    let key = text.find("\"version\"")?;
    let after_key = &text[key + "\"version\"".len()..];
    let colon = after_key.find(':')?;
    let after_colon = &after_key[colon + 1..];
    let quote = after_colon.find('"')?;
    let start = key + "\"version\"".len() + colon + 1 + quote + 1;
    let end = start + text[start..].find('"')?;
    Some(format!("{}{}{}", &text[..start], next, &text[end..]))
}

fn replace_quoted(line: &str, next: &str) -> String {
    let Some(start) = line.find('"') else {
        return line.to_string();
    };
    let Some(end_rel) = line[start + 1..].find('"') else {
        return line.to_string();
    };
    let end = start + 1 + end_rel;
    format!("{}{}{}", &line[..=start], next, &line[end..])
}

fn lock_packages(text: &str) -> HashMap<String, String> {
    let mut found = HashMap::new();
    let mut in_package = false;
    let mut current: Option<String> = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_package = trimmed == "[[package]]";
            current = None;
            continue;
        }
        if !in_package {
            continue;
        }
        if let Some(name) = key_value(trimmed, "name") {
            current = Some(name);
        } else if let Some(version) = key_value(trimmed, "version")
            && let Some(name) = &current
        {
            found.insert(name.clone(), version);
        }
    }
    found
}

fn replace_lock_versions(text: &str, names: &[&str], next: &str) -> (String, Vec<String>) {
    let mut out = String::with_capacity(text.len());
    let mut in_package = false;
    let mut current: Option<String> = None;
    let mut changed = Vec::new();
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_package = trimmed == "[[package]]";
            current = None;
            out.push_str(line);
            continue;
        }
        if in_package {
            if let Some(name) = key_value(trimmed, "name") {
                current = Some(name);
                out.push_str(line);
                continue;
            }
            if key_value(trimmed, "version").is_some()
                && let Some(name) = &current
                && names.contains(&name.as_str())
            {
                out.push_str(&replace_quoted(line, next));
                changed.push(name.clone());
                continue;
            }
        }
        out.push_str(line);
    }
    (out, changed)
}

fn key_value(line: &str, key: &str) -> Option<String> {
    let rest = line.strip_prefix(key)?;
    let rest = rest.trim_start().strip_prefix('=')?;
    let rest = rest.trim_start().strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

// ---------------------------------------------------------------------------
// 发布说明
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NotesState {
    Filled,
    Draft { items: usize },
    Skeleton,
    Missing,
}

/// 一个待写入说明的提交条目。
#[derive(Debug, Clone)]
struct CommitItem {
    sha: String,
    kind: String,
    scope: Option<String>,
    summary: String,
    breaking: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Feature,
    Change,
    Maintenance,
    Other,
}

impl CommitItem {
    fn section(&self) -> Section {
        match self.kind.as_str() {
            "feat" => Section::Feature,
            "fix" | "perf" | "refactor" | "revert" => Section::Change,
            "docs" | "test" | "style" | "build" | "ci" | "chore" => Section::Maintenance,
            _ => Section::Other,
        }
    }

    /// 发版提交本身不进说明：重跑时它已经在历史里。
    fn is_release_commit(&self) -> bool {
        self.kind == "chore" && self.scope.as_deref() == Some("release")
    }

    fn bullet(&self) -> String {
        match &self.scope {
            Some(scope) => format!("**{scope}**：{}（`{}`）", self.summary, self.sha),
            None => format!("{}（`{}`）", self.summary, self.sha),
        }
    }
}

/// 从上一个 tag 到 HEAD 的提交汇总。
#[derive(Debug, Clone)]
struct Draft {
    range: String,
    shallow: bool,
    items: Vec<CommitItem>,
}

fn notes_state(path: &Path) -> Result<NotesState, FcmdError> {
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

fn draft_items(text: &str) -> usize {
    text.lines()
        .find(|line| line.contains(DRAFT_MARKER))
        .and_then(|line| line.split("items=").nth(1))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|value| value.parse().ok())
        .unwrap_or(0)
}

/// 上一个版本 tag：只认 `v` 开头的版本号，避免被别的 tag 干扰。
fn last_release_tag(root: &Path) -> Option<String> {
    let output = run_git(
        root,
        &["describe", "--tags", "--abbrev=0", "--match", "v[0-9]*"],
    )
    .ok()?;
    if !output.status.success() {
        return None;
    }
    let tag = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (!tag.is_empty()).then_some(tag)
}

fn shallow_repo(root: &Path) -> bool {
    run_git(root, &["rev-parse", "--is-shallow-repository"])
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim() == "true")
        .unwrap_or(false)
}

fn collect_draft(root: &Path) -> Draft {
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

fn collect_commits(root: &Path, baseline: Option<&str>) -> Vec<CommitItem> {
    let range = baseline
        .map(|tag| format!("{tag}..HEAD"))
        .unwrap_or_else(|| "HEAD".to_string());
    let output = match run_git(
        root,
        &["log", "--no-merges", "--format=%h%x1f%s%x1f%b%x1e", &range],
    ) {
        Ok(output) if output.status.success() => output,
        _ => return Vec::new(),
    };
    let text = String::from_utf8_lossy(&output.stdout);
    text.split('\u{1e}')
        .filter_map(parse_record)
        .filter(|item| !item.is_release_commit())
        .collect()
}

fn parse_record(record: &str) -> Option<CommitItem> {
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
fn split_subject(subject: &str) -> Option<(String, Option<String>, String, bool)> {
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

fn has_breaking_footer(body: &str) -> bool {
    body.lines().any(|line| {
        let line = line.trim_start();
        line.starts_with("BREAKING CHANGE:") || line.starts_with("BREAKING-CHANGE:")
    })
}

fn draft_notes(tag: &str, draft: &Draft) -> String {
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

fn push_items(out: &mut String, items: &[&CommitItem], range: &str) {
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

fn skeleton(tag: &str) -> String {
    format!(
        "# {tag}\n\n一句话概括这个版本。\n\n## 包含\n\n- \n\n## 这一版改了什么\n\n- \n\n## 升级说明\n\n- 无破坏性变更。\n\n\
         {SKELETON_MARKER} 写完删掉本行；留着会在预检里提示「还是骨架」。-->\n"
    )
}

fn write_notes(path: &Path, notes_rel: &str, tag: &str, draft: &Draft) -> Result<(), FcmdError> {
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
    std::fs::write(path, body)
        .map_err(|err| FcmdError::failure(format!("写不了 {notes_rel}：{err}")))
}

// ---------------------------------------------------------------------------
// git
// ---------------------------------------------------------------------------

fn run_git(root: &Path, args: &[&str]) -> Result<Output, FcmdError> {
    Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .map_err(|err| FcmdError::precondition(format!("无法执行 git：{err}（发版需要 git）")))
}

fn stderr_line(output: &Output) -> String {
    let text = String::from_utf8_lossy(&output.stderr);
    let line = text.lines().next().unwrap_or("").trim();
    if line.is_empty() {
        format!("退出码 {}", output.status.code().unwrap_or(-1))
    } else {
        line.to_string()
    }
}

/// 未指定 `--remote` 时的默认远端：`cnb`（本仓库群的主远端）> `origin` > 唯一远端。
fn detect_remote(root: &Path) -> Option<String> {
    let output = run_git(root, &["remote"]).ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let remotes: Vec<&str> = stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let pick = |name: &str| remotes.contains(&name).then(|| name.to_string());
    pick("cnb")
        .or_else(|| pick("origin"))
        .or_else(|| (remotes.len() == 1).then(|| remotes[0].to_string()))
}

fn ensure_git_repo(root: &Path) -> Result<(), FcmdError> {
    let output = run_git(root, &["rev-parse", "--is-inside-work-tree"])?;
    if output.status.success() && String::from_utf8_lossy(&output.stdout).trim() == "true" {
        Ok(())
    } else {
        Err(FcmdError::precondition(format!(
            "{} 不是 git 仓库：发版要提交、打 tag 与推送",
            root.display()
        )))
    }
}

fn git_branch(root: &Path) -> Result<String, FcmdError> {
    let symbolic = run_git(root, &["symbolic-ref", "--short", "HEAD"])?;
    if symbolic.status.success() {
        return Ok(String::from_utf8_lossy(&symbolic.stdout).trim().to_string());
    }
    let detached = run_git(root, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    if detached.status.success() {
        return Ok(String::from_utf8_lossy(&detached.stdout).trim().to_string());
    }
    Ok(DEFAULT_BRANCH.to_string())
}

fn git_dirty(root: &Path) -> Result<usize, FcmdError> {
    let output = run_git(root, &["status", "--porcelain"])?;
    if !output.status.success() {
        return Err(FcmdError::precondition(format!(
            "git status 失败：{}",
            stderr_line(&output)
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| !line.trim().is_empty())
        .count())
}

fn tag_exists(root: &Path, tag: &str) -> Result<bool, FcmdError> {
    let output = run_git(root, &["tag", "-l", tag])?;
    if !output.status.success() {
        return Err(FcmdError::precondition(format!(
            "git tag -l 失败：{}",
            stderr_line(&output)
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim() == tag)
}

/// tag 是否已经指向当前提交：是的话 `--apply` 重跑可以直接复用，不重复打。
fn tag_points_head(root: &Path, tag: &str) -> Result<bool, FcmdError> {
    let tag_commit = run_git(root, &["rev-list", "-n", "1", tag])?;
    let head = run_git(root, &["rev-parse", "HEAD"])?;
    if !tag_commit.status.success() || !head.status.success() {
        return Ok(false);
    }
    Ok(String::from_utf8_lossy(&tag_commit.stdout).trim()
        == String::from_utf8_lossy(&head.stdout).trim())
}

struct RemoteState {
    ahead: u32,
    behind: u32,
    tag_exists: bool,
}

fn remote_snapshot(
    root: &Path,
    remote: &str,
    branch: &str,
    tag: &str,
) -> Result<RemoteState, String> {
    let fetch =
        run_git(root, &["fetch", remote, "--tags", "--quiet"]).map_err(|err| err.to_string())?;
    if !fetch.status.success() {
        return Err(format!(
            "无法从 {remote} 拉取：{}（离线时不要用 --apply）",
            stderr_line(&fetch)
        ));
    }

    let upstream = format!("{remote}/{branch}");
    let counts = run_git(
        root,
        &[
            "rev-list",
            "--left-right",
            "--count",
            &format!("HEAD...{upstream}"),
        ],
    )
    .map_err(|err| err.to_string())?;
    if !counts.status.success() {
        return Err(format!("远端没有 {upstream}，先把 {branch} 推上去"));
    }
    let text = String::from_utf8_lossy(&counts.stdout);
    let mut parts = text.split_whitespace();
    let ahead = parts
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let behind = parts
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);

    let tags =
        run_git(root, &["ls-remote", "--tags", remote, tag]).map_err(|err| err.to_string())?;
    if !tags.status.success() {
        return Err(format!("无法查询 {remote} 的 tag：{}", stderr_line(&tags)));
    }
    let wanted = format!("refs/tags/{tag}");
    let remote_tag = String::from_utf8_lossy(&tags.stdout)
        .lines()
        .any(|line| line.ends_with(&wanted));
    Ok(RemoteState {
        ahead,
        behind,
        tag_exists: remote_tag,
    })
}

fn git_commit(root: &Path, paths: &[String], message: &str) -> Result<bool, FcmdError> {
    let mut args: Vec<&str> = vec!["add", "--"];
    for path in paths {
        args.push(path.as_str());
    }
    let added = run_git(root, &args)?;
    if !added.status.success() {
        return Err(FcmdError::failure(format!(
            "git add 失败：{}",
            stderr_line(&added)
        )));
    }
    let staged = run_git(root, &["diff", "--cached", "--quiet"])?;
    match staged.status.code() {
        Some(0) => return Ok(false),
        Some(1) => {}
        _ => {
            return Err(FcmdError::failure(format!(
                "git diff --cached 失败：{}",
                stderr_line(&staged)
            )));
        }
    }
    let committed = run_git(root, &["commit", "-m", message])?;
    if !committed.status.success() {
        return Err(FcmdError::failure(format!(
            "git commit 失败：{}",
            stderr_line(&committed)
        )));
    }
    Ok(true)
}

fn git_tag(root: &Path, tag: &str) -> Result<(), FcmdError> {
    let message = format!("release {tag}");
    let output = run_git(root, &["tag", "-a", tag, "-m", &message])?;
    if !output.status.success() {
        return Err(FcmdError::failure(format!(
            "git tag 失败：{}",
            stderr_line(&output)
        )));
    }
    Ok(())
}

fn git_push(root: &Path, remote: &str, branch: &str, tag: &str) -> Result<(), FcmdError> {
    for args in [vec!["push", remote, branch], vec!["push", remote, tag]] {
        let output = run_git(root, &args)?;
        if !output.status.success() {
            return Err(FcmdError::failure(format!(
                "git {} 失败：{}",
                args.join(" "),
                stderr_line(&output)
            )));
        }
    }
    Ok(())
}

fn run_command(root: &Path, command: &[&str]) -> Result<Output, FcmdError> {
    let Some((program, args)) = command.split_first() else {
        return Err(FcmdError::internal("空的门禁命令"));
    };
    Command::new(program)
        .args(args)
        .current_dir(root)
        .output()
        .map_err(|err| FcmdError::precondition(format!("无法执行 {program}：{err}")))
}

// ---------------------------------------------------------------------------
// 版本准备状态（`.git/fcmd-release`）
// ---------------------------------------------------------------------------

fn marker_path(root: &Path) -> Option<PathBuf> {
    let git = root.join(".git");
    if git.is_dir() {
        Some(git.join(MARKER))
    } else {
        None
    }
}

fn read_marker(root: &Path) -> Option<Version> {
    let path = marker_path(root)?;
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| Version::parse(text.trim()))
}

fn write_marker(root: &Path, version: &Version) -> Result<(), FcmdError> {
    let Some(path) = marker_path(root) else {
        return Ok(());
    };
    std::fs::write(path, format!("{version}\n"))
        .map_err(|err| FcmdError::failure(format!("写不了版本标记：{err}")))
}

fn clear_marker(root: &Path) {
    if let Some(path) = marker_path(root) {
        let _ = std::fs::remove_file(path);
    }
}

// ---------------------------------------------------------------------------
// 输出
// ---------------------------------------------------------------------------

fn planned_steps(
    profile: &ProfileDef,
    tag: &str,
    notes_detail: &str,
    remote: &str,
    branch: &str,
) -> Vec<Step> {
    let paths = profile
        .targets
        .iter()
        .map(TargetDef::path)
        .collect::<Vec<_>>()
        .join("、");
    let gate_names = profile
        .gates
        .iter()
        .map(|command| command.get(1).copied().unwrap_or(command[0]))
        .collect::<Vec<_>>()
        .join(" / ");
    let mut steps = vec![
        Step::planned("bump", paths),
        Step::planned("notes", notes_detail.to_string()),
        Step::planned("gates", gate_names),
        Step::planned("commit", format!("chore(release): {tag}")),
    ];
    if profile.tag_supported {
        steps.push(Step::planned("tag", tag.to_string()));
        steps.push(Step::planned(
            "push",
            format!("{remote} 的 {branch} 与 {tag}"),
        ));
    } else {
        steps.push(Step::planned("tag", "由 make release 打"));
        steps.push(Step::planned("push", "由 make push 完成"));
    }
    steps
}

fn next_steps(profile: &ProfileDef, stage: Stage, notes_rel: &str) -> Vec<String> {
    match (profile.id, stage) {
        ("speeda", Stage::Plan) => vec!["fcmd release --apply".to_string()],
        ("speeda", Stage::Apply) => vec![
            "make push（推 main）".to_string(),
            "make release（构建 Windows 包 → OCI → 校验 → tag）".to_string(),
        ],
        (_, Stage::Plan) => vec!["fcmd release --apply".to_string()],
        (_, Stage::Apply) => vec![
            format!("若 {notes_rel} 还是草稿或骨架，补写内容（可 git commit --amend）"),
            "按 docs/releasing.md §5 核对 CNB Release 与 PyPI 文件".to_string(),
            "本机补发 win_amd64 wheel 与 Windows 二进制".to_string(),
        ],
    }
}

fn render(report: &Report, printer: &Printer) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "{} 发版：{} → {}（{}）\n",
        report.project, report.version.from, report.version.to, report.version.tag
    ));
    out.push_str(&format!("模式：{}\n\n", report.stage.label()));

    out.push_str("预检\n");
    for check in &report.checks {
        let (mark, style) = match check.level {
            Level::Ok => ("✓", Style::SUCCESS),
            Level::Warn => ("!", Style::fg(33)),
            Level::Error => ("✗", Style::FAILURE),
        };
        out.push_str(&format!(
            "  {} {}\n",
            printer.paint(style, mark),
            check.message
        ));
    }

    out.push_str("\n步骤\n");
    for step in &report.steps {
        let (mark, style) = match step.status {
            StepStatus::Done => ("✓", Style::SUCCESS),
            StepStatus::Planned => ("·", Style::MUTED),
            StepStatus::Skipped => ("–", Style::MUTED),
        };
        out.push_str(&format!(
            "  {} {}  {}\n",
            printer.paint(style, mark),
            step.label(),
            step.detail
        ));
    }

    if !report.next.is_empty() {
        out.push_str("\n下一步\n");
        for item in &report.next {
            out.push_str(&format!("  {item}\n"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fcmd-dev-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("建临时目录");
        dir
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
        let text = "{\n  \"name\": \"speeda-desktop\",\n  \"version\": \"0.1.12\",\n  \"scripts\": {}\n}\n";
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

    fn commit(
        sha: &str,
        kind: &str,
        scope: Option<&str>,
        summary: &str,
        breaking: bool,
    ) -> CommitItem {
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
        fs::write(root.join("pyproject.toml"), "[project]\nname = \"fcmd\"\n")
            .expect("写 pyproject");
        fs::write(
            root.join("Cargo.toml"),
            "[workspace.package]\nversion = \"0.4.2\"\n",
        )
        .expect("写 Cargo.toml");
        assert_eq!(detect_profile(&root).expect("识别 fcmd").id, "fcmd");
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
        assert_eq!(detect_profile(&root).expect("识别 speeda").id, "speeda");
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
        for item in FCMD.targets {
            assert!(sync_target(&root, item, &current, &next).expect("同步"));
        }
        verify_versions(&root, &FCMD, &next).expect("同步后一致");
        let lock = fs::read_to_string(root.join("Cargo.lock")).expect("读 Cargo.lock");
        assert!(lock.contains("version = \"0.4.3\""));
    }
}
