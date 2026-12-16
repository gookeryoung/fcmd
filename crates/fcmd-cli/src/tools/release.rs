//! `fcmd release`：跨仓库的发版准备（ADR 0016）。
//!
//! 只做「发版前可判定」的那一段：预检 → 版本同步 → 说明骨架 → 门禁 → 提交 →
//! tag → 推送。构建、签名与上传仍归各仓库的流水线，命令只把下一步写清楚。
//!
//! 只有两个入口：默认预演（只读），`--apply` 顺序跑完全部步骤。
#![allow(clippy::items_after_test_module)]

use fcmd_core::paths::machine_path;
use fcmd_core::process::{CommandOutputExt, DEFAULT_TIMEOUT, ProcessOutput, output_with_timeout};
use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use clap::Args;
use fcmd_core::style::Style;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::Serialize;
use sha2::{Digest, Sha256};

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
/// 构建类命令（maturin / cargo 交叉编译）的上限，避免 Windows SDK 首次下载
/// 和完整编译被默认的 5 分钟进程超时误杀。
const BUILD_TIMEOUT: Duration = Duration::from_secs(30 * 60);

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

    /// 只跑预检：不列步骤、不写文件、不跑门禁（供 CI 判断现在能不能发版）
    #[arg(long, conflicts_with_all = ["apply", "publish", "dry_run", "ci", "status"])]
    pub check: bool,

    /// 只读自查：把当前版本的产物在「本地 dist / CNB Release / PyPI」三处的状态打成表
    #[arg(long, conflicts_with_all = ["apply", "publish", "dry_run", "ci", "check"])]
    pub status: bool,

    /// 发版后继续发布：等 CNB Release 附件齐 → 取回校验 → 一次性发 PyPI（不在本机编译）
    #[arg(long)]
    pub publish: bool,

    /// 只打印发布步骤，不取回、不联网、不写文件
    #[arg(long)]
    pub dry_run: bool,

    /// CI 专用：只跑某个发版阶段（wheel/sdist/binary/checksum/sign/notes/wait/verify-release/verify-windows/collect/publish-pypi）
    #[arg(long, value_name = "STAGE", hide = true)]
    pub ci: Option<String>,

    /// CI 专用：期望的 wheel 平台标签（配 --ci wheel）
    #[arg(long, value_name = "TAG", hide = true)]
    pub expected: Option<String>,

    /// CI 专用：传给 maturin 的兼容性标签（配 --ci wheel，如 musllinux_1_2）
    #[arg(long, value_name = "TAG", hide = true)]
    pub compatibility: Option<String>,

    /// CI 专用：校验文件名（配 --ci checksum/verify-release）
    #[arg(long, value_name = "FILE", hide = true)]
    pub sums: Option<String>,

    /// CI 专用：交叉编译目标三元组（配 --ci wheel/binary；默认本机 host）
    #[arg(long, value_name = "TRIPLE", hide = true)]
    pub target: Option<String>,
}

pub fn run(ctx: &Ctx, args: &ReleaseArgs) -> ToolResult {
    run_release(ctx, args)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Plan,
    Check,
    Publish,
    Apply,
}

impl Stage {
    fn from_args(args: &ReleaseArgs) -> Self {
        if args.check {
            Self::Check
        } else if args.apply {
            Self::Apply
        } else if args.publish {
            Self::Publish
        } else {
            Self::Plan
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Plan => "预演（只读：不改文件、不跑门禁）",
            Self::Check => "检查（只读：不改文件、不跑门禁、不联网）",
            Self::Publish => "发布（等 Release 附件齐 → 取回校验 → 一次性发 PyPI）",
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

/// 这一轮要发的版本。
///
/// 发布（`--publish`）针对的是**已经打好的那个 tag**：版本文件里写着什么就发什么。
/// 若也按「下一个 patch」算，`--apply` 成功后会清掉版本标记，随后 `release --publish`
/// 就会去找 `v<current+1>`——一个还不存在的 tag，只能靠手写 `--version` 绕过。
fn pick_target(
    stage: Stage,
    explicit: Option<&str>,
    current: Version,
    marker: Option<Version>,
) -> Result<Version, FcmdError> {
    if let Some(raw) = explicit {
        return Version::parse(raw).ok_or_else(|| {
            FcmdError::data(format!("版本号不合法：{raw}（要 x.y.z）"))
                .with_code("release.invalid-version")
                .with_hint("版本号使用 X.Y.Z 格式（如 1.2.3）")
        });
    }
    if stage == Stage::Publish {
        return Ok(current);
    }
    Ok(match marker {
        Some(prepared) if prepared >= current => prepared,
        _ => current.next_patch(),
    })
}

fn run_release(ctx: &Ctx, args: &ReleaseArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let stage = Stage::from_args(args);
    let root = args.root.as_path();

    if !root.is_dir() {
        return Err(
            FcmdError::precondition(format!("目录不存在：{}", root.display()))
                .with_code("release.root-not-directory")
                .with_hint("用 --root 指向仓库根目录后重试"),
        );
    }

    if let Some(stage) = args.ci.as_deref() {
        return run_ci(ctx, args, stage);
    }

    if args.status {
        return run_status(ctx, args);
    }

    let profile = detect_profile(root)?;
    ensure_git_repo(root)?;
    let remote = match args.remote.clone().or_else(|| detect_remote(root)) {
        Some(name) => name,
        None => "origin".to_string(),
    };

    let current = read_current_version(root)?;
    let marker = read_marker(root);
    let target = pick_target(stage, args.version.as_deref(), current, marker)?;

    // 同版本是「从上次没跑完的地方继续」；降级需要显式改版本文件，不在这里支持。
    if target < current {
        return Err(
            FcmdError::data(format!("禁止降级：{current} -> {target}；版本号只增不减"))
                .with_code("release.version-downgrade")
                .with_hint("目标版本必须不低于当前版本"),
        );
    }

    let tag = format!("v{target}");
    let notes_rel = format!("docs/releases/{tag}.md");
    let notes_path = root.join(&notes_rel);
    let branch = git_branch(root)?;
    let dirty = git_dirty(root)?;
    let local_tag = tag_exists(root, &tag)?;

    // `--apply` 会推送，先把远端状态拉下来；预演保持离线，不碰网络。
    let remote_result = if stage == Stage::Apply && profile.tag_supported {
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
    if stage == Stage::Publish {
        if !local_tag {
            push_check(
                &mut checks,
                &mut errors,
                Check::error("tag", format!("发布需要已有 tag {tag}；先跑 --apply")),
            );
        } else if !tag_at_head {
            push_check(
                &mut checks,
                &mut errors,
                Check::error("tag", format!("tag {tag} 不指向当前提交，先切回发版提交")),
            );
        } else {
            push_check(
                &mut checks,
                &mut errors,
                Check::ok("tag", format!("发布 tag {tag}（指向当前提交）")),
            );
        }
    } else if remote_tag {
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
        NotesState::Missing if stage == Stage::Apply && draft.items.is_empty() => push_check(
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
        NotesState::Missing if stage == Stage::Apply => push_check(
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

    if stage == Stage::Publish {
        push_check(
            &mut checks,
            &mut errors,
            Check::ok(
                "tag-flow",
                format!("使用已有 tag {tag}：等 Release 附件齐后发布 PyPI"),
            ),
        );
    } else if !profile.tag_supported {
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
    if stage == Stage::Publish {
        push_check(
            &mut checks,
            &mut errors,
            Check::ok("gates", "发布不再跑门禁（tag 已由 CI 验过）"),
        );
    } else if stage == Stage::Apply && args.no_gates {
        push_check(
            &mut checks,
            &mut errors,
            Check::warn("gates", "门禁已跳过（--no-gates），CI 仍会跑全量"),
        );
    } else if stage == Stage::Apply {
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
        root: machine_path(root),
        stage,
        version: VersionPair {
            from: current.to_string(),
            to: target.to_string(),
            tag: tag.clone(),
        },
        checks,
        steps: planned_steps(profile, stage, &tag, &notes_detail, &remote, &branch),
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
        )
        .with_code("release.precondition-failed")
        .with_hint("按预检 error 项修复后重试"));
    }

    if stage == Stage::Apply {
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

    if args.publish {
        publish(
            ctx,
            &printer,
            root,
            &tag,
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
            if !output.success() {
                let stdout = String::from_utf8_lossy(&output.stdout);
                let stderr = String::from_utf8_lossy(&output.stderr);
                if !ctx.json {
                    printer.fail(format!("门禁失败：{}", command.join(" ")));
                }
                eprintln!("{stdout}{stderr}");
                return Err(FcmdError::failure(format!(
                    "门禁失败：{}（退出码 {}）",
                    command.join(" "),
                    output.code.unwrap_or(-1)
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

/// `fcmd bump` 的结果。`release --apply` 也用同一套落点逻辑，但额外负责
/// 说明、门禁、提交与 tag，所以这里单独暴露一个只改版本的入口。
#[derive(Debug, Clone, Serialize)]
pub(crate) struct BumpOutcome {
    pub(crate) project: &'static str,
    pub(crate) root: String,
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) dry_run: bool,
    pub(crate) files: Vec<String>,
}

/// 只同步版本落点，不碰说明、门禁、提交与 tag。
///
/// 默认在当前 workspace 版本上 +1 patch；`--force` 允许同版本重写或降级。
/// 写入后按仓库画像复核所有落点，避免「改了一半」留下不一致状态。
pub(crate) fn bump(
    root: &Path,
    requested: Option<&str>,
    dry_run: bool,
    force: bool,
) -> Result<BumpOutcome, FcmdError> {
    if !root.is_dir() {
        return Err(FcmdError::precondition(format!(
            "目录不存在：{}",
            root.display()
        )));
    }

    let profile = detect_profile(root)?;
    let current = read_current_version(root)?;
    let target = match requested {
        Some(raw) => Version::parse(raw)
            .ok_or_else(|| FcmdError::data(format!("版本号不合法：{raw}（要 x.y.z）")))?,
        None => current.next_patch(),
    };

    if target == current && !force {
        return Err(FcmdError::data(format!(
            "版本已经是 {current}；确需重写加 --force"
        )));
    }
    if target < current && !force {
        return Err(FcmdError::data(format!(
            "禁止降级：{current} -> {target}（确需降级加 --force）"
        )));
    }

    let files = if dry_run {
        planned_version_changes(root, profile, &target)?
    } else {
        let mut changed = Vec::new();
        for item in profile.targets {
            if sync_target(root, item, &current, &target)? {
                push_unique(&mut changed, item.path().to_string());
            }
        }
        verify_versions(root, profile, &target)?;
        changed
    };

    Ok(BumpOutcome {
        project: profile.id,
        root: machine_path(root),
        from: current.to_string(),
        to: target.to_string(),
        dry_run,
        files,
    })
}

fn planned_version_changes(
    root: &Path,
    profile: &ProfileDef,
    target: &Version,
) -> Result<Vec<String>, FcmdError> {
    let mut files = Vec::new();
    for item in profile.targets {
        let entries = target_versions(root, item)?;
        if entries
            .iter()
            .any(|(_, raw)| Version::parse(raw) != Some(*target))
        {
            push_unique(&mut files, item.path().to_string());
        }
    }
    Ok(files)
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
    fcmd_core::fsutil::write_atomic(&path, updated.as_bytes()).map_err(|err| {
        let message = format!("写不了 {rel}：{err}");
        if err.is_symlink_precondition() {
            FcmdError::precondition(message).with_hint("检查目标路径的符号链接后重试")
        } else {
            FcmdError::failure(message)
        }
    })?;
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
    if !output.success() {
        return None;
    }
    let tag = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (!tag.is_empty()).then_some(tag)
}

fn shallow_repo(root: &Path) -> bool {
    run_git(root, &["rev-parse", "--is-shallow-repository"])
        .ok()
        .filter(|output| output.success())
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
        Ok(output) if output.success() => output,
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
    fcmd_core::fsutil::write_atomic(path, body.as_bytes()).map_err(|err| {
        let message = format!("写不了 {notes_rel}：{err}");
        if err.is_symlink_precondition() {
            FcmdError::precondition(message).with_hint("检查目标路径的符号链接后重试")
        } else {
            FcmdError::failure(message)
        }
    })
}

// ---------------------------------------------------------------------------
// git
// ---------------------------------------------------------------------------

fn run_git(root: &Path, args: &[&str]) -> Result<ProcessOutput, FcmdError> {
    Command::new("git")
        .current_dir(root)
        .args(args)
        .fcmd_output()
        .map_err(|err| FcmdError::precondition(format!("无法执行 git：{err}（发版需要 git）")))
}

fn stderr_line(output: &ProcessOutput) -> String {
    let text = String::from_utf8_lossy(&output.stderr);
    let line = text.lines().next().unwrap_or("").trim();
    if line.is_empty() {
        format!("退出码 {}", output.code.unwrap_or(-1))
    } else {
        line.to_string()
    }
}

/// 未指定 `--remote` 时的默认远端：`cnb`（本仓库群的主远端）> `origin` > 唯一远端。
fn detect_remote(root: &Path) -> Option<String> {
    let output = run_git(root, &["remote"]).ok()?;
    if !output.success() {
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
    if output.success() && String::from_utf8_lossy(&output.stdout).trim() == "true" {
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
    if symbolic.success() {
        return Ok(String::from_utf8_lossy(&symbolic.stdout).trim().to_string());
    }
    let detached = run_git(root, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    if detached.success() {
        return Ok(String::from_utf8_lossy(&detached.stdout).trim().to_string());
    }
    Ok(DEFAULT_BRANCH.to_string())
}

fn git_dirty(root: &Path) -> Result<usize, FcmdError> {
    let output = run_git(root, &["status", "--porcelain"])?;
    if !output.success() {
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
    if !output.success() {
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
    if !tag_commit.success() || !head.success() {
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
    if !fetch.success() {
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
    if !counts.success() {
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
    if !tags.success() {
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
    if !added.success() {
        return Err(FcmdError::failure(format!(
            "git add 失败：{}",
            stderr_line(&added)
        )));
    }
    let staged = run_git(root, &["diff", "--cached", "--quiet"])?;
    match staged.code {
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
    if !committed.success() {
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
    if !output.success() {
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
        if !output.success() {
            return Err(FcmdError::failure(format!(
                "git {} 失败：{}",
                args.join(" "),
                stderr_line(&output)
            )));
        }
    }
    Ok(())
}

fn run_command(root: &Path, command: &[&str]) -> Result<ProcessOutput, FcmdError> {
    let Some((program, args)) = command.split_first() else {
        return Err(FcmdError::internal("空的门禁命令"));
    };
    Command::new(program)
        .args(args)
        .current_dir(root)
        .fcmd_output()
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
    fcmd_core::fsutil::write_atomic(&path, format!("{version}\n").as_bytes()).map_err(|err| {
        let message = format!("写不了版本标记：{err}");
        if err.is_symlink_precondition() {
            FcmdError::precondition(message).with_hint("检查目标路径的符号链接后重试")
        } else {
            FcmdError::failure(message)
        }
    })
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
    stage: Stage,
    tag: &str,
    notes_detail: &str,
    remote: &str,
    branch: &str,
) -> Vec<Step> {
    if stage == Stage::Check {
        return Vec::new();
    }
    if stage == Stage::Publish {
        return publish_steps_planned();
    }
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
        (_, Stage::Check) => Vec::new(),
        ("speeda", Stage::Plan) => vec!["fcmd release --apply".to_string()],
        ("speeda", Stage::Publish) => {
            vec!["按 docs/releasing.md §5 核对 CNB Release 与 PyPI 文件".to_string()]
        }
        ("speeda", Stage::Apply) => vec![
            "make push（推 main）".to_string(),
            "make release（构建 Windows 包 → OCI → 校验 → tag）".to_string(),
        ],
        (_, Stage::Plan) => vec!["fcmd release --apply".to_string()],
        (_, Stage::Publish) => vec![
            format!("若 {notes_rel} 有改动，按发布说明补一次提交"),
            "按 docs/releasing.md §5 核对 CNB Release 与 PyPI 文件".to_string(),
        ],
        (_, Stage::Apply) => vec![
            format!("若 {notes_rel} 还是草稿或骨架，补写内容（可 git commit --amend）"),
            "等 CNB tag 流水线跑完（Windows 产物由 release-windows 交叉编译）".to_string(),
            "按 docs/releasing.md §5 核对 CNB Release 与 PyPI 文件".to_string(),
            "fcmd release --publish（等附件齐 → 取回校验 → 发 PyPI）".to_string(),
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

    if !report.steps.is_empty() {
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
        let text = render_status("v0.5.2", &rows);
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
    fn publish_plan_waits_for_release_before_touching_pypi() {
        let steps = publish_steps_planned();
        let ids = steps.iter().map(|step| step.id).collect::<Vec<_>>();
        // 顺序即契约：等 Release 附件齐并校验后才一次性写 PyPI；本机不再编译。
        assert_eq!(ids, vec!["collect", "pypi", "verify"]);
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
    fn publish_without_pypi_credentials_skips_collect_publish_and_verify() {
        let mut steps = publish_steps_planned();
        skip_pypi_steps(&mut steps);
        let status = |id: &str| {
            steps
                .iter()
                .find(|step| step.id == id)
                .map(|step| step.status)
        };
        // 没凭据 = 只核对 Release 附件：三步都跳过，不能有一处谎称「PyPI 已核对」。
        assert_eq!(status("collect"), Some(StepStatus::Skipped));
        assert_eq!(status("pypi"), Some(StepStatus::Skipped));
        assert_eq!(
            status("verify"),
            Some(StepStatus::Skipped),
            "没上传过就不能把 verify 标成功"
        );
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
    fn cnb_env_drops_blank_values() {
        let env = CnbEnv::new(Some(" ".to_string()), Some(String::new()), None);
        assert!(env.slug.is_none(), "空白 slug 不能当成有效值");
        assert!(env.token.is_none(), "空令牌不能当成有效值");
    }
}

// ---------------------------------------------------------------------------
// 发布与 CI 阶段
//
// 这一段是发版的「后半场」：构建、校验和、签名、上传、回查都在 Rust 里做，
// 只调用 maturin / cargo / curl / minisign 这些工具本身，不再执行 scripts/ci。
// Windows 产物由 CNB release-windows 在 Linux 上交叉编译（ADR 0022）；
// 本机 `--publish` 只等附件、校验并写 PyPI，不再编译。
// ---------------------------------------------------------------------------

fn publish_steps_planned() -> Vec<Step> {
    vec![
        Step::planned(
            "collect",
            "等 Release 15 个附件齐 → 取回 → 按四份 SHA256SUMS 自检",
        ),
        Step::planned("pypi", "5 个文件一次性上传 PyPI（--check-url 跳过已存在）"),
        Step::planned("verify", "回查 PyPI 5 个文件"),
    ]
}

#[allow(clippy::too_many_arguments)]
fn publish(
    _ctx: &Ctx,
    printer: &Printer,
    root: &Path,
    tag: &str,
    version: &Version,
    remote: &str,
    args: &ReleaseArgs,
    report: &mut Report,
) -> ToolResult {
    if report.stage == Stage::Publish {
        report.steps = publish_steps_planned();
    } else {
        report.steps.extend(publish_steps_planned());
    }

    if args.dry_run {
        return Ok(());
    }

    if git_dirty(root)? != 0 {
        return Err(FcmdError::precondition(
            "工作区有未提交改动：发布必须从发版提交开始",
        ));
    }
    if !tag_points_head(root, tag)? {
        return Err(FcmdError::precondition(format!(
            "tag {tag} 不指向当前提交，先切回发版提交"
        )));
    }
    if read_current_version(root)? != *version {
        return Err(FcmdError::precondition(format!(
            "Cargo.toml 版本不是 {version}，先同步版本"
        )));
    }
    let pypi_token = std::env::var("PYPI_TOKEN")
        .ok()
        .filter(|value| !value.trim().is_empty());
    let pypi_ready = pypi_token.is_some() || pypirc_exists();
    if !pypi_ready {
        printer.ok("未配置 PyPI 凭据，只核对 Release 附件，跳过取回与 PyPI 上传");
    }
    let cnb = cnb_context(root, remote)?;
    if cnb.token.is_none() {
        return Err(FcmdError::precondition(
            "缺少 CNB 令牌：设置 CNB_TOKEN（需要 repo-release:r），或先登录 git 凭据",
        )
        .with_code("release.token-missing")
        .with_hint("设置 CNB_TOKEN（需要 repo-release:r）后重试"));
    }

    printer.ok("发布预检通过");

    // PyPI 只在这里写一次：四条 tag 流水线只把产物挂到 Release，本机等它们齐了再
    // 一次性上传。任何一条流水线没跑完，PyPI 上就一个文件都不会有——不会留下
    // 「半个版本」（0.5.0 / 0.5.1 就是这么来的）。
    if !pypi_ready {
        // 没有凭据就只核对 Release 附件：不取回、不上传，也不去轮询一个注定不会出现的
        // PyPI 版本——否则命令会在末尾白等 15 分钟再报错，与「跳过」的承诺相反。
        let expected = expected_release_assets(version);
        wait_release_assets(root, &cnb, tag, &expected, 1800, printer)?;
        skip_pypi_steps(&mut report.steps);
        return Ok(());
    }

    let files = collect_remote_artifacts(root, &cnb, tag, version, printer)?;
    set_step(
        &mut report.steps,
        "collect",
        StepStatus::Done,
        format!("{} 个文件已取回并校验", files.len()),
    );
    publish_files_to_pypi(root, &files, pypi_token.as_deref())?;
    set_step(
        &mut report.steps,
        "pypi",
        StepStatus::Done,
        format!("{} 个文件一次性上传", files.len()),
    );

    wait_pypi_complete(root, version, 900, printer)?;
    set_step(
        &mut report.steps,
        "verify",
        StepStatus::Done,
        "PyPI 5 个文件".to_string(),
    );
    Ok(())
}

/// 没有 PyPI 凭据时的三步：取回、上传、PyPI 回查一起标 `Skipped`。
///
/// `verify` 不能漏：它标着 `Done` 就等于宣称「PyPI 5 个文件齐了」，而这条路根本没上传过
/// （ADR 0021「边界与例外」：只补 Release 附件，命令仍然成功）。
fn skip_pypi_steps(steps: &mut [Step]) {
    for (id, detail) in [
        ("collect", "未配置 PyPI 凭据"),
        ("pypi", "未配置 PyPI 凭据"),
        (
            "verify",
            "Release 附件已核对；未配置 PyPI 凭据，跳过 PyPI 回查",
        ),
    ] {
        set_step(steps, id, StepStatus::Skipped, detail.to_string());
    }
}

fn expected_windows_assets(version: &Version) -> Vec<String> {
    vec![
        format!("fcmd-{version}-x86_64-pc-windows-msvc.zip"),
        format!("fcmd-{version}-cp310-abi3-win_amd64.whl"),
        "SHA256SUMS-windows.txt".to_string(),
        "SHA256SUMS-windows.txt.minisig".to_string(),
    ]
}

fn expected_pypi_files(version: &Version) -> Vec<String> {
    vec![
        format!("fcmd-{version}-cp310-abi3-manylinux_2_34_x86_64.whl"),
        format!("fcmd-{version}-cp310-abi3-manylinux_2_34_aarch64.whl"),
        format!("fcmd-{version}-cp310-abi3-musllinux_1_2_x86_64.whl"),
        format!("fcmd-{version}-cp310-abi3-win_amd64.whl"),
        format!("fcmd-{version}.tar.gz"),
    ]
}

/// Release 上应该有的一整套：三平台 wheel + sdist + 两个二进制归档 + 四份校验和
/// （各带一份签名）+ 说明与 README。少任何一项都说明某条流水线没跑完。
fn expected_release_assets(version: &Version) -> Vec<String> {
    vec![
        format!("fcmd-{version}-cp310-abi3-manylinux_2_34_x86_64.whl"),
        format!("fcmd-{version}-cp310-abi3-manylinux_2_34_aarch64.whl"),
        format!("fcmd-{version}-cp310-abi3-musllinux_1_2_x86_64.whl"),
        format!("fcmd-{version}-cp310-abi3-win_amd64.whl"),
        format!("fcmd-{version}.tar.gz"),
        format!("fcmd-{version}-x86_64-unknown-linux-gnu.tar.gz"),
        format!("fcmd-{version}-x86_64-pc-windows-msvc.zip"),
        "SHA256SUMS.txt".to_string(),
        "SHA256SUMS.txt.minisig".to_string(),
        "SHA256SUMS-aarch64.txt".to_string(),
        "SHA256SUMS-musllinux.txt".to_string(),
        "SHA256SUMS-windows.txt".to_string(),
        "SHA256SUMS-windows.txt.minisig".to_string(),
        "RELEASE_NOTES.md".to_string(),
        "README.md".to_string(),
    ]
}

// ---------------------------------------------------------------------------
// 发版自查（`--status`）
// ---------------------------------------------------------------------------

/// 一个产物的三处状态。`pypi` 为 `None` 表示这个文件本来就不上 PyPI（校验和、签名、说明）。
#[derive(Debug, Clone, Serialize)]
struct StatusRow {
    name: String,
    local: bool,
    release: bool,
    pypi: Option<bool>,
}

fn build_status_rows(
    expected: &[String],
    pypi_expected: &[String],
    local: &[String],
    release: &[String],
    pypi: &[String],
) -> Vec<StatusRow> {
    let has = |names: &[String], name: &String| names.iter().any(|item| item == name);
    expected
        .iter()
        .map(|name| StatusRow {
            name: name.clone(),
            local: has(local, name),
            release: has(release, name),
            pypi: pypi_expected.contains(name).then(|| has(pypi, name)),
        })
        .collect()
}

fn render_status(tag: &str, rows: &[StatusRow]) -> String {
    let width = rows
        .iter()
        .map(|row| row.name.chars().count())
        .max()
        .unwrap_or(0);
    let mut out = format!("{tag}：本地 dist / CNB Release / PyPI\n\n");
    for row in rows {
        let mark = |present: bool| if present { "✓" } else { "·" };
        let pypi = match row.pypi {
            Some(present) => mark(present),
            None => "—",
        };
        out.push_str(&format!(
            "{:<width$}  {}  {}  {}\n",
            row.name,
            mark(row.local),
            mark(row.release),
            pypi,
            width = width
        ));
    }
    out
}

fn run_status(ctx: &Ctx, args: &ReleaseArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let root = args.root.as_path();
    let version = match args.version.as_deref() {
        Some(raw) => Version::parse(raw).ok_or_else(|| {
            FcmdError::data(format!("版本号不合法：{raw}（要 x.y.z）"))
                .with_code("release.invalid-version")
                .with_hint("版本号使用 X.Y.Z 格式（如 1.2.3）")
        })?,
        None => read_current_version(root)?,
    };
    let tag = format!("v{version}");
    let remote = args
        .remote
        .clone()
        .or_else(|| detect_remote(root))
        .unwrap_or_else(|| "origin".to_string());
    let cnb = cnb_context(root, &remote)?;
    let token = cnb.token.as_deref().ok_or_else(|| {
        FcmdError::precondition("自查要读 CNB Release：设置 CNB_TOKEN（有 repo-release:r 就够）")
            .with_code("release.token-missing")
            .with_hint("设置 CNB_TOKEN（需要 repo-release:r）后重试")
    })?;

    let url = format!("{}/{}/-/releases/tags/{}", cnb.api, cnb.slug, tag);
    let (status, release) = http_json(root, "GET", &url, Some(token), None)?;
    let release_names = match status {
        200 => asset_names(&release),
        // 还没建 Release 不是错误，是「一条流水线都还没跑完」的常态。
        404 => Vec::new(),
        other => {
            return Err(FcmdError::failure(format!(
                "读 CNB Release 失败：HTTP {other}"
            )));
        }
    };
    let pypi_names = pypi_names(root, &version)?.unwrap_or_default();
    let local_names = local_dist_names(root);

    let expected = expected_release_assets(&version);
    let pypi_expected = expected_pypi_files(&version);
    let rows = build_status_rows(
        &expected,
        &pypi_expected,
        &local_names,
        &release_names,
        &pypi_names,
    );
    let missing_release = rows
        .iter()
        .filter(|row| !row.release)
        .map(|row| row.name.clone())
        .collect::<Vec<_>>();
    let missing_pypi = rows
        .iter()
        .filter(|row| row.pypi == Some(false))
        .map(|row| row.name.clone())
        .collect::<Vec<_>>();
    let complete = missing_release.is_empty() && missing_pypi.is_empty();

    let value = serde_json::json!({
        "version": version.to_string(),
        "tag": tag,
        "complete": complete,
        "rows": rows,
        "missing": {
            "release": missing_release,
            "pypi": missing_pypi,
        },
    });

    // 先出表再决定成败：缺口在非 JSON 模式下要人眼能看见，JSON 模式下只留一个信封
    // （成功是 data，失败是 error.details）——两个信封叠着打会破坏 H5 的契约。
    if !printer.is_json() {
        let mut text = render_status(&tag, &rows);
        if !missing_release.is_empty() {
            text.push_str(&format!(
                "\nRelease 缺 {} 项：{}\n",
                missing_release.len(),
                missing_release.join("、")
            ));
        }
        if !missing_pypi.is_empty() {
            text.push_str(&format!(
                "\nPyPI 缺 {} 项：{}\n",
                missing_pypi.len(),
                missing_pypi.join("、")
            ));
        }
        printer.block(&text);
    }

    if complete {
        if printer.is_json() {
            printer.data(&value);
        }
        printer.ok(format!("{tag} 已发全：Release 与 PyPI 都齐"));
        return Ok(());
    }
    Err(FcmdError::check_failed_with_details(
        format!(
            "{tag} 还没发完：Release 缺 {} 项、PyPI 缺 {} 项",
            missing_release.len(),
            missing_pypi.len()
        ),
        value,
    )
    .with_code("release.assets-missing")
    .with_hint("等待 Release 与 PyPI 附件补齐后重试 fcmd release --status"))
}

fn asset_names(release: &serde_json::Value) -> Vec<String> {
    release["assets"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item["name"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// PyPI 上这个版本的文件名。`None` 表示这个版本压根还没上传过（404）。
fn pypi_names(root: &Path, version: &Version) -> Result<Option<Vec<String>>, FcmdError> {
    let url = format!("https://pypi.org/pypi/fcmd/{version}/json");
    let (status, value) = http_json(root, "GET", &url, None, None)?;
    match status {
        200 => Ok(Some(
            value["urls"]
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item["filename"].as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
        )),
        404 => Ok(None),
        other => Err(FcmdError::failure(format!("PyPI 查询失败：HTTP {other}"))),
    }
}

/// 本机 `dist/` 里的文件名。不按版本过滤：校验和、签名没有版本前缀，
/// 按前缀筛会把它们一起筛掉；调用方只拿它做「这个期望文件名在不在」的查表。
fn local_dist_names(root: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(root.join("dist")) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect()
}

// ---------------------------------------------------------------------------
// 构建
// ---------------------------------------------------------------------------

fn build_wheel(
    root: &Path,
    expected: Option<&str>,
    compatibility: Option<&str>,
    target: Option<&str>,
) -> Result<PathBuf, FcmdError> {
    let dist = root.join("dist");
    fs::create_dir_all(&dist)
        .map_err(|err| FcmdError::failure(format!("创建 dist 失败：{err}")))?;
    remove_by_ext(&dist, "whl")?;

    let host = host_triple(root)?;
    let triple = resolve_target(&host, target);
    let cross = is_cross_compile(&host, &triple);

    let use_uv = command_available("uv");
    let python = if use_uv && !cross {
        Some(ensure_python_313(root)?)
    } else {
        None
    };
    let mut command = if use_uv {
        let mut command = Command::new("uvx");
        command.args([
            "--from",
            "maturin>=1.9,<2.0",
            "maturin",
            "build",
            "--release",
            "--features",
            "full",
            "--out",
            "dist",
        ]);
        command
    } else {
        let mut command = Command::new("maturin");
        command.args(["build", "--release", "--features", "full", "--out", "dist"]);
        command
    };
    if let Some(target) = target.filter(|value| !value.trim().is_empty()) {
        command.args(["--target", target]);
    }
    if let Some(compatibility) = compatibility {
        command.args(["--compatibility", compatibility]);
    }
    // 交叉编译到 Windows 时不注入宿主 PYO3_PYTHON：否则 pyo3-build-config 会把
    // Linux 解释器当成目标环境来查询。pyo3 0.30 在 Windows 用 raw-dylib 链接
    // python3.dll，不需要目标 Python 的导入库（ADR 0022）。
    if !cross && let Some(python) = python {
        command.env("PYO3_PYTHON", python);
    }
    run_checked_with_timeout(root, &mut command, "maturin build", BUILD_TIMEOUT)?;

    let wheels = files_with_ext(&dist, "whl")?;
    if wheels.len() != 1 {
        return Err(FcmdError::failure(format!(
            "dist 里应只有一个 wheel，实际 {} 个",
            wheels.len()
        )));
    }
    let wheel = wheels[0].clone();
    if let Some(expected) = expected {
        let name = file_label(&wheel);
        if !name.contains(expected) {
            return Err(FcmdError::failure(format!(
                "wheel 平台标签不符：期望含 {expected}，实际 {name}"
            )));
        }
    }
    Ok(wheel)
}

fn build_sdist(root: &Path) -> Result<PathBuf, FcmdError> {
    let dist = root.join("dist");
    fs::create_dir_all(&dist)
        .map_err(|err| FcmdError::failure(format!("创建 dist 失败：{err}")))?;
    remove_by_ext(&dist, "tar.gz")?;

    let use_uv = command_available("uv");
    let mut command = if use_uv {
        let mut command = Command::new("uvx");
        command.args([
            "--from",
            "maturin>=1.9,<2.0",
            "maturin",
            "sdist",
            "--out",
            "dist",
        ]);
        command
    } else {
        let mut command = Command::new("maturin");
        command.args(["sdist", "--out", "dist"]);
        command
    };
    run_checked_with_timeout(root, &mut command, "maturin sdist", BUILD_TIMEOUT)?;

    let tarballs = files_with_ext(&dist, "tar.gz")?;
    if tarballs.len() != 1 {
        return Err(FcmdError::failure(format!(
            "dist 里应只有一个 sdist，实际 {} 个",
            tarballs.len()
        )));
    }
    let tarball = tarballs[0].clone();
    validate_sdist(root, &tarball)?;
    Ok(tarball)
}

fn validate_sdist(root: &Path, tarball: &Path) -> Result<(), FcmdError> {
    let required = [
        "LICENSE",
        "README.md",
        "pyproject.toml",
        "Cargo.toml",
        "Cargo.lock",
        "python/fcmd/__init__.py",
        "python/fcmd/__main__.py",
        "crates/fcmd-py/src/lib.rs",
    ];
    let output = Command::new("tar")
        .arg("-tzf")
        .arg(tarball)
        .current_dir(root)
        .fcmd_output()
        .map_err(|err| FcmdError::precondition(format!("无法执行 tar：{err}")))?;
    if !output.success() {
        return Err(FcmdError::failure("sdist 不是可读的 tar.gz"));
    }
    let listing = String::from_utf8_lossy(&output.stdout);
    for item in required {
        let suffix = format!("/{item}");
        if !listing.lines().any(|line| line.ends_with(&suffix)) {
            return Err(FcmdError::failure(format!(
                "sdist 缺少 {item}：{}",
                file_label(tarball)
            )));
        }
    }
    Ok(())
}

fn build_binary(
    root: &Path,
    version: &Version,
    target: Option<&str>,
) -> Result<PathBuf, FcmdError> {
    let host = host_triple(root)?;
    let triple = resolve_target(&host, target);
    let cross = is_cross_compile(&host, &triple);
    let (exe_name, archive_ext) = archive_spec(&triple)?;
    if cross && triple != "x86_64-pc-windows-msvc" {
        return Err(FcmdError::precondition(format!(
            "只支持从 Linux 交叉编译 x86_64-pc-windows-msvc，不支持 {triple}"
        )));
    }

    let target_dir = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target"));
    let host_exe = target_dir.join("release").join(exe_name);
    // Windows 不能在进程运行期间覆盖自己的 exe。用 target 里的 fcmd 自举时必须换一个
    // target-dir，否则 cargo 会在链接后复制阶段报 os error 32。交叉编译的产物不在
    // host 的 release/ 下，不会和当前进程冲突。
    let current = std::env::current_exe()
        .ok()
        .and_then(|path| path.canonicalize().ok());
    let conflict = !cross && current.is_some() && current == host_exe.canonicalize().ok();
    let build_dir = if conflict {
        root.join("dist/.binary/target")
    } else {
        target_dir.clone()
    };

    if cross {
        // Windows MSVC 目标在 Linux 上由 cargo-xwin 提供 CRT / Windows SDK（ADR 0022）。
        let mut command = Command::new("cargo");
        command.args([
            "xwin",
            "build",
            "--release",
            "-p",
            "fcmd-cli",
            "--target",
            &triple,
        ]);
        if std::env::var_os("CARGO_TARGET_DIR").is_some() {
            command.arg("--target-dir").arg(&build_dir);
        }
        run_checked_with_timeout(root, &mut command, "cargo xwin build", BUILD_TIMEOUT)?;
    } else {
        let mut command = Command::new("cargo");
        command.args(["build", "--release", "-p", "fcmd-cli"]);
        if conflict {
            command.arg("--target-dir").arg(&build_dir);
        }
        run_checked_with_timeout(root, &mut command, "cargo build", BUILD_TIMEOUT)?;
    }

    let exe = if cross {
        build_dir.join(&triple).join("release").join(exe_name)
    } else {
        build_dir.join("release").join(exe_name)
    };
    if !exe.is_file() {
        return Err(FcmdError::failure(format!("找不到 {}", exe.display())));
    }

    let stage = root.join(format!("dist/.binary/fcmd-{version}-{triple}"));
    let _ = fs::remove_dir_all(&stage);
    fs::create_dir_all(&stage)
        .map_err(|err| FcmdError::failure(format!("创建归档目录失败：{err}")))?;
    copy_file(&exe, &stage.join(exe_name))?;
    copy_file(&root.join("README.md"), &stage.join("README.md"))?;
    copy_file(&root.join("LICENSE"), &stage.join("LICENSE"))?;

    let out = root.join(format!("dist/fcmd-{version}-{triple}.{archive_ext}"));
    // 先清掉同一目标三元组的旧归档：Release 的附件是 `./dist/*.zip` 这种通配，
    // 旧版本残留会被一并上传，校验和也会把它们算进去（v0.5.0 发版时踩到过）。
    remove_files_ending_with(&root.join("dist"), &format!("-{triple}.{archive_ext}"))?;
    let _ = fs::remove_file(&out);
    if archive_ext == "zip" {
        if cfg!(windows) {
            let script = format!(
                "Compress-Archive -Path '{}' -DestinationPath '{}' -Force",
                powershell_path(&stage.join("*")),
                powershell_path(&out)
            );
            let mut command = Command::new("powershell");
            command.args(["-NoProfile", "-Command", &script]);
            run_checked(root, &mut command, "Compress-Archive")?;
        } else {
            // Linux 交叉编译流水线没有 PowerShell：用 zip -j 把三个文件平铺在归档根，
            // 与 Windows 上 Compress-Archive 的布局一致（安装器按根目录找 fcmd.exe）。
            let mut command = Command::new("zip");
            command
                .arg("-q")
                .arg("-j")
                .arg(&out)
                .arg(stage.join(exe_name))
                .arg(stage.join("README.md"))
                .arg(stage.join("LICENSE"));
            run_checked(root, &mut command, "zip")?;
        }
    } else {
        let status = Command::new("tar")
            .arg("-czf")
            .arg(&out)
            .arg("-C")
            .arg(&stage)
            .arg(".")
            .current_dir(root)
            .status()
            .map_err(|err| FcmdError::precondition(format!("无法执行 tar：{err}")))?;
        if !status.success() {
            return Err(FcmdError::failure(format!("打包失败：{}", out.display())));
        }
    }
    let _ = fs::remove_dir_all(&stage);
    if !out.is_file() {
        return Err(FcmdError::failure(format!(
            "二进制归档没有生成：{}",
            out.display()
        )));
    }
    if conflict {
        let _ = fs::remove_dir_all(&build_dir);
    }
    Ok(out)
}

fn resolve_target(host: &str, requested: Option<&str>) -> String {
    requested
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(host)
        .to_string()
}

fn is_cross_compile(host: &str, target: &str) -> bool {
    host != target
}

fn archive_spec(triple: &str) -> Result<(&'static str, &'static str), FcmdError> {
    match triple {
        "x86_64-pc-windows-msvc" => Ok(("fcmd.exe", "zip")),
        "x86_64-unknown-linux-gnu" => Ok(("fcmd", "tar.gz")),
        _ => Err(FcmdError::failure(format!(
            "二进制归档只支持 x86_64-pc-windows-msvc / x86_64-unknown-linux-gnu，当前 {triple}"
        ))),
    }
}

fn host_triple(root: &Path) -> Result<String, FcmdError> {
    let output = Command::new("rustc")
        .arg("-vV")
        .current_dir(root)
        .fcmd_output()
        .map_err(|err| FcmdError::precondition(format!("无法执行 rustc：{err}")))?;
    if !output.success() {
        return Err(FcmdError::failure("rustc -vV 失败"));
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("host: ").map(str::to_string))
        .ok_or_else(|| FcmdError::failure("rustc -vV 里没有 host"))
}

fn ensure_python_313(root: &Path) -> Result<PathBuf, FcmdError> {
    if let Ok(output) = Command::new("uv")
        .args(["python", "find", "3.13"])
        .current_dir(root)
        .fcmd_output()
    {
        let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if output.success() && !path.is_empty() {
            return Ok(PathBuf::from(path));
        }
    }
    let mut command = Command::new("uv");
    command.args(["python", "install", "3.13"]);
    run_checked(root, &mut command, "uv python install 3.13")?;

    let output = Command::new("uv")
        .args(["python", "find", "3.13"])
        .current_dir(root)
        .fcmd_output()
        .map_err(|err| FcmdError::precondition(format!("无法执行 uv：{err}")))?;
    let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if output.success() && !path.is_empty() {
        Ok(PathBuf::from(path))
    } else {
        Err(FcmdError::failure("uv 找不到 Python 3.13"))
    }
}

// ---------------------------------------------------------------------------
// 校验和与签名
// ---------------------------------------------------------------------------

fn write_checksums(root: &Path, out_name: &str, files: &[PathBuf]) -> Result<PathBuf, FcmdError> {
    if files.is_empty() {
        return Err(FcmdError::failure("没有可写入校验和的文件"));
    }
    let mut rows = Vec::new();
    for path in files {
        let name = file_label(path);
        let hash = sha256_file(path)?;
        rows.push((name, hash));
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    let text = rows
        .iter()
        .map(|(name, hash)| format!("{hash}  {name}"))
        .collect::<Vec<_>>()
        .join("\n");
    let out = root.join(out_name);
    fs::write(&out, format!("{text}\n"))
        .map_err(|err| FcmdError::failure(format!("写不了 {out_name}：{err}")))?;
    Ok(out)
}

fn sha256_file(path: &Path) -> Result<String, FcmdError> {
    let mut file = fs::File::open(path)
        .map_err(|err| FcmdError::failure(format!("读不了 {}：{err}", path.display())))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = std::io::Read::read(&mut file, &mut buffer)
            .map_err(|err| FcmdError::failure(format!("读不了 {}：{err}", path.display())))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn minisign_key() -> Result<PathBuf, FcmdError> {
    if let Ok(value) = std::env::var("MINISIGN_SECRET_KEY") {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            let path = PathBuf::from(trimmed);
            if path.is_file() {
                return Ok(path);
            }
            let dir = std::env::temp_dir().join(format!("fcmd-minisign-{}", std::process::id()));
            fs::create_dir_all(&dir)
                .map_err(|err| FcmdError::failure(format!("创建临时目录失败：{err}")))?;
            let key = dir.join("minisign.key");
            let normalized = trimmed.replace("\r\n", "\n");
            fs::write(&key, format!("{normalized}\n"))
                .map_err(|err| FcmdError::failure(format!("写临时私钥失败：{err}")))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&key, fs::Permissions::from_mode(0o600));
            }
            return Ok(key);
        }
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .ok_or_else(|| FcmdError::precondition("找不到用户目录，无法定位 minisign 私钥"))?;
    let key = home.join(".fcmd-release").join("minisign.key");
    if key.is_file() {
        Ok(key)
    } else {
        Err(FcmdError::precondition(format!(
            "找不到签名私钥 {}：设置 MINISIGN_SECRET_KEY 指向密钥文件",
            key.display()
        )))
    }
}

fn sign_checksums(root: &Path, file: &Path, key: &Path) -> Result<PathBuf, FcmdError> {
    let sig = PathBuf::from(format!("{}.minisig", file.display()));
    let _ = fs::remove_file(&sig);
    let mut command = Command::new("minisign");
    command
        .arg("-S")
        .arg("-s")
        .arg(key)
        .arg("-m")
        .arg(file)
        .arg("-x")
        .arg(&sig)
        .arg("-t")
        .arg(format!("fcmd release {}", file_label(file)));
    run_checked(root, &mut command, "minisign")?;
    if key.starts_with(std::env::temp_dir()) {
        let _ = fs::remove_file(key);
        if let Some(dir) = key.parent() {
            let _ = fs::remove_dir(dir);
        }
    }
    Ok(sig)
}

// ---------------------------------------------------------------------------
// PyPI
// ---------------------------------------------------------------------------

fn pypirc_exists() -> bool {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .map(|home| home.join(".pypirc").is_file())
        .unwrap_or(false)
}

/// 一次性把一批文件推上 PyPI。`--check-url` / `--skip-existing` 让重跑幂等：
/// 已经存在的文件跳过，缺的补上——半个版本重发时不会因为「文件已存在」整条失败。
fn publish_files_to_pypi(
    root: &Path,
    files: &[PathBuf],
    token: Option<&str>,
) -> Result<(), FcmdError> {
    if files.is_empty() {
        return Err(FcmdError::precondition("没有可发布的文件"));
    }
    if let Some(token) = token {
        if command_available("uv") {
            let mut command = Command::new("uv");
            command
                .args(["publish", "--check-url", "https://pypi.org/simple/fcmd/"])
                .args(files)
                .env("UV_PUBLISH_TOKEN", token);
            run_checked(root, &mut command, "uv publish")?;
        } else {
            let mut command = Command::new("uvx");
            command
                .args(["twine", "upload", "--skip-existing"])
                .args(files)
                .env("TWINE_USERNAME", "__token__")
                .env("TWINE_PASSWORD", token);
            run_checked(root, &mut command, "twine upload")?;
        }
        return Ok(());
    }
    if !pypirc_exists() {
        return Err(FcmdError::precondition(
            "缺少 PyPI 凭据：设置 PYPI_TOKEN，或配置 ~/.pypirc",
        ));
    }
    let mut command = Command::new("uvx");
    command
        .args(["twine", "upload", "--skip-existing"])
        .args(files);
    run_checked(root, &mut command, "twine upload")?;
    Ok(())
}

fn pypi_filenames(root: &Path, version: &Version) -> Result<Vec<String>, FcmdError> {
    Ok(pypi_names(root, version)?.unwrap_or_default())
}

fn wait_pypi_complete(
    root: &Path,
    version: &Version,
    timeout_secs: u64,
    printer: &Printer,
) -> Result<(), FcmdError> {
    let expected = expected_pypi_files(version);
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    printer.ok("等待 PyPI 文件齐全");
    loop {
        let names = pypi_filenames(root, version)?;
        let missing = expected
            .iter()
            .filter(|item| !names.contains(item))
            .cloned()
            .collect::<Vec<_>>();
        if missing.is_empty() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(FcmdError::failure(format!(
                "PyPI 文件不齐，超时（{}s）：{}",
                timeout_secs,
                missing.join("、")
            )));
        }
        std::thread::sleep(Duration::from_secs(15));
    }
}

// ---------------------------------------------------------------------------
// CNB Release
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct CnbContext {
    api: String,
    slug: String,
    token: Option<String>,
}

/// CNB 侧的环境变量：CI 里 slug / 令牌 / API 地址都由平台注入，
/// 只有本机 `--publish` 才需要读 git 远端做兜底。
struct CnbEnv {
    slug: Option<String>,
    token: Option<String>,
    api: Option<String>,
}

impl CnbEnv {
    fn from_process() -> Self {
        Self::new(
            env_value("CNB_REPO_SLUG_LOWERCASE").or_else(|| env_value("CNB_REPO_SLUG")),
            env_value("CNB_TOKEN"),
            env_value("CNB_API_ENDPOINT"),
        )
    }

    fn new(slug: Option<String>, token: Option<String>, api: Option<String>) -> Self {
        let clean = |value: Option<String>| value.filter(|text| !text.trim().is_empty());
        Self {
            slug: clean(slug),
            token: clean(token),
            api: clean(api),
        }
    }
}

fn cnb_context(root: &Path, remote: &str) -> Result<CnbContext, FcmdError> {
    cnb_context_from(
        CnbEnv::from_process(),
        || git_remote_url(root, remote),
        |url| git_credential_token(root, url),
    )
}

/// 拼出调用 CNB Release API 的上下文。
///
/// slug 与令牌都由平台注入时**完全不碰 git**：musllinux 流水线跑在 Alpine 镜像上，
/// 那里没有 git，而 `--ci wait` / `--ci verify-release` 只需要环境变量加 curl。
/// 缺任一项才回落到读 git 远端，那是本机 `--publish` 的路径。
fn cnb_context_from(
    env: CnbEnv,
    remote_url: impl FnOnce() -> Result<String, FcmdError>,
    credential_token: impl FnOnce(&str) -> Option<String>,
) -> Result<CnbContext, FcmdError> {
    let CnbEnv { slug, token, api } = env;
    let api = api.unwrap_or_else(|| "https://api.cnb.cool".to_string());
    if let (Some(slug), Some(token)) = (slug.as_ref(), token.as_ref()) {
        return Ok(CnbContext {
            api,
            slug: slug.clone(),
            token: Some(token.clone()),
        });
    }
    let url = match remote_url() {
        Ok(url) => Some(url),
        // 没有环境变量时无从推断仓库，只能把 git 的失败原样报出来；
        // slug 已有则只是少了令牌兜底，让调用方报「缺少 CNB 令牌」更好懂。
        Err(err) if slug.is_none() => return Err(err),
        Err(_) => None,
    };
    let slug = match slug {
        Some(slug) => slug,
        None => parse_cnb_slug(url.as_deref().unwrap_or_default()).ok_or_else(|| {
            FcmdError::precondition(format!(
                "远端 {} 不是 cnb.cool，无法上传 CNB Release",
                url.as_deref().unwrap_or_default()
            ))
        })?,
    };
    let token = token.or_else(|| url.as_deref().and_then(credential_token));
    Ok(CnbContext { api, slug, token })
}

fn env_value(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
}

fn git_remote_url(root: &Path, remote: &str) -> Result<String, FcmdError> {
    let output = run_git(root, &["remote", "get-url", remote])?;
    if !output.success() {
        return Err(FcmdError::precondition(format!(
            "读不到远端 {remote}：{}",
            stderr_line(&output)
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn parse_cnb_slug(url: &str) -> Option<String> {
    let url = url.trim().trim_end_matches('/');
    let rest = url
        .strip_prefix("https://cnb.cool/")
        .or_else(|| url.strip_prefix("http://cnb.cool/"))
        .or_else(|| url.strip_prefix("git@cnb.cool:"))
        .or_else(|| url.strip_prefix("ssh://git@cnb.cool/"))?;
    let slug = rest.strip_suffix(".git").unwrap_or(rest);
    if slug.split('/').count() >= 2 {
        Some(slug.to_string())
    } else {
        None
    }
}

fn git_credential_token(root: &Path, url: &str) -> Option<String> {
    let mut child = Command::new("git")
        .args(["credential", "fill"])
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if let Some(stdin) = child.stdin.as_mut()
        && stdin
            .write_all(format!("url={url}\n\n").as_bytes())
            .is_err()
    {
        return None;
    }
    let output = child.wait_with_output().ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("password=").map(str::to_string))
}

fn wait_release(
    root: &Path,
    cnb: &CnbContext,
    tag: &str,
    timeout_secs: u64,
    printer: &Printer,
) -> Result<serde_json::Value, FcmdError> {
    let token = cnb
        .token
        .as_deref()
        .ok_or_else(|| FcmdError::precondition("缺少 CNB 令牌"))?;
    let url = format!("{}/{}/-/releases/tags/{}", cnb.api, cnb.slug, tag);
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    printer.ok(format!("等待 CNB Release {tag} 就绪"));
    loop {
        let (status, value) = http_json(root, "GET", &url, Some(token), None)?;
        if status == 200 {
            return Ok(value);
        }
        if status != 404 {
            return Err(FcmdError::failure(format!(
                "查询 CNB Release 失败：HTTP {status}"
            )));
        }
        if Instant::now() >= deadline {
            return Err(FcmdError::failure(format!(
                "等待 Release {tag} 超时（{timeout_secs}s）：先确认 release-linux 流水线是绿的"
            )));
        }
        std::thread::sleep(Duration::from_secs(15));
    }
}

fn verify_release_assets(
    release: &serde_json::Value,
    expected: &[String],
) -> Result<(), FcmdError> {
    let names = release["assets"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item["name"].as_str().map(str::to_string))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let missing = expected
        .iter()
        .filter(|item| !names.contains(item))
        .cloned()
        .collect::<Vec<_>>();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(FcmdError::failure(format!(
            "Release 缺附件：{}",
            missing.join("、")
        )))
    }
}

/// 等 Release 的附件齐——不是等 Release 存在。三条流水线并行，PyPI 要等它们都挂完
/// 才动手，否则会在「少一个平台」的状态下开写。
fn wait_release_assets(
    root: &Path,
    cnb: &CnbContext,
    tag: &str,
    expected: &[String],
    timeout_secs: u64,
    printer: &Printer,
) -> Result<serde_json::Value, FcmdError> {
    let token = cnb
        .token
        .as_deref()
        .ok_or_else(|| FcmdError::precondition("缺少 CNB 令牌"))?;
    let url = format!("{}/{}/-/releases/tags/{}", cnb.api, cnb.slug, tag);
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    printer.ok(format!("等待 {tag} 的 {} 个附件齐", expected.len()));
    loop {
        let (status, release) = http_json(root, "GET", &url, Some(token), None)?;
        // release-linux 还没跑完 create-release 时接口是 404；这里要等，不是报错。
        if status == 404 {
            if Instant::now() >= deadline {
                return Err(FcmdError::failure(format!(
                    "等 Release 创建超时（{timeout_secs}s）：{tag}"
                )));
            }
            std::thread::sleep(Duration::from_secs(15));
            continue;
        }
        if status != 200 {
            return Err(FcmdError::failure(format!(
                "读 CNB Release 失败：HTTP {status}"
            )));
        }
        let names = asset_names(&release);
        let missing = expected
            .iter()
            .filter(|item| !names.contains(item))
            .cloned()
            .collect::<Vec<_>>();
        if missing.is_empty() {
            return Ok(release);
        }
        if Instant::now() >= deadline {
            return Err(FcmdError::failure(format!(
                "等附件齐超时（{timeout_secs}s）：还缺 {}",
                missing.join("、")
            )));
        }
        std::thread::sleep(Duration::from_secs(15));
    }
}

fn download_asset(
    root: &Path,
    cnb: &CnbContext,
    tag: &str,
    name: &str,
    dest: &Path,
) -> Result<(), FcmdError> {
    let token = cnb
        .token
        .as_deref()
        .ok_or_else(|| FcmdError::precondition("缺少 CNB 令牌"))?;
    let url = format!(
        "{}/{}/-/releases/download/{}/{}",
        cnb.api, cnb.slug, tag, name
    );
    let (status, redirect, bytes) = http_request_full(root, "GET", &url, Some(token), None, None)?;
    let body = if (300..400).contains(&status) {
        // 大文件走 302 跳到对象存储。第二次不带令牌：curl 会把自定义头原样带到跳转目标，
        // 那等于把 CNB 令牌交出去；签过名的临时地址本来就够用。
        if redirect.is_empty() {
            return Err(FcmdError::failure(format!(
                "下载 {name} 失败：HTTP {status} 没有跳转地址"
            )));
        }
        let (status, _, bytes) = http_request_full(root, "GET", &redirect, None, None, None)?;
        if status != 200 {
            return Err(FcmdError::failure(format!(
                "下载 {name} 失败：跳转后 HTTP {status}"
            )));
        }
        bytes
    } else if status == 200 {
        bytes
    } else {
        return Err(FcmdError::failure(format!(
            "下载 {name} 失败：HTTP {status}"
        )));
    };
    fs::write(dest, &body)
        .map_err(|err| FcmdError::failure(format!("写不了 {}：{err}", dest.display())))?;
    Ok(())
}

/// 把别的流水线的产物取回 `dist/`，返回 5 个该上 PyPI 的文件。
///
/// 顺序是「等齐 → 取回 → 按各平台校验和自检」：PyPI 一旦写了就不允许覆盖同版本，
/// 所以宁可在这里多花一次下载，也不要把没校验过的字节推上去。
fn collect_remote_artifacts(
    root: &Path,
    cnb: &CnbContext,
    tag: &str,
    version: &Version,
    printer: &Printer,
) -> Result<Vec<PathBuf>, FcmdError> {
    let expected = expected_release_assets(version);
    wait_release_assets(root, cnb, tag, &expected, 1800, printer)?;

    let dist = root.join("dist");
    fs::create_dir_all(&dist)
        .map_err(|err| FcmdError::failure(format!("创建 dist 失败：{err}")))?;
    let local = local_dist_names(root);
    let remote = expected
        .iter()
        .filter(|name| {
            !local.iter().any(|item| item == *name)
                && (name.ends_with(".whl")
                    || name.ends_with(".tar.gz")
                    || name.ends_with(".zip")
                    || name.starts_with("SHA256SUMS"))
        })
        .cloned()
        .collect::<Vec<_>>();
    for name in &remote {
        download_asset(root, cnb, tag, name, &dist.join(name))?;
    }
    printer.ok(format!("从 Release 取回 {} 个文件", remote.len()));

    verify_checksums(root, version)?;

    Ok(expected_pypi_files(version)
        .iter()
        .map(|name| dist.join(name))
        .collect())
}

/// 解一行 `SHA256SUMS`：`<64 位十六进制>␠␠<文件名>`。格式不对的行直接跳过，
/// 免得把注释或空行当成校验项。
fn parse_checksums(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            let (hash, name) = line.split_once("  ")?;
            let name = name.trim_start_matches('*').trim();
            let looks_like_hash = hash.len() == 64 && hash.chars().all(|ch| ch.is_ascii_hexdigit());
            (looks_like_hash && !name.is_empty())
                .then(|| (hash.to_ascii_lowercase(), name.to_string()))
        })
        .collect()
}

/// 用四份清单自检 `dist/`：任何一份对不上，说明取回的文件被截断或串了版本。
fn verify_checksums(root: &Path, _version: &Version) -> Result<(), FcmdError> {
    let dist = root.join("dist");
    let mut checked = 0;
    for name in [
        "SHA256SUMS.txt",
        "SHA256SUMS-aarch64.txt",
        "SHA256SUMS-musllinux.txt",
        "SHA256SUMS-windows.txt",
    ] {
        let path = dist.join(name);
        if !path.is_file() {
            return Err(FcmdError::precondition(format!("缺校验和 {name}")));
        }
        let text = fs::read_to_string(&path)
            .map_err(|err| FcmdError::failure(format!("读不了 {name}：{err}")))?;
        for (hash, file) in parse_checksums(&text) {
            let target = dist.join(&file);
            if !target.is_file() {
                return Err(FcmdError::failure(format!(
                    "{name} 里列了 {file}，但 dist/ 里没有"
                )));
            }
            let actual = sha256_file(&target)?;
            if actual != hash {
                return Err(FcmdError::failure(format!(
                    "{file} 校验和不符：{name} 记的是 {hash}，实际 {actual}"
                )));
            }
            checked += 1;
        }
    }
    if checked == 0 {
        return Err(FcmdError::failure("四份校验和都是空的，没法确认产物完整"));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// HTTP（curl）
// ---------------------------------------------------------------------------

fn http_json(
    root: &Path,
    method: &str,
    url: &str,
    token: Option<&str>,
    body: Option<&serde_json::Value>,
) -> Result<(u16, serde_json::Value), FcmdError> {
    let (status, bytes) = http_request(root, method, url, token, body, None)?;
    let value = if bytes.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null)
    };
    Ok((status, value))
}

fn http_request(
    root: &Path,
    method: &str,
    url: &str,
    token: Option<&str>,
    body: Option<&serde_json::Value>,
    upload: Option<&Path>,
) -> Result<(u16, Vec<u8>), FcmdError> {
    let (status, _, bytes) = http_request_full(root, method, url, token, body, upload)?;
    Ok((status, bytes))
}

/// 同 [`http_request`]，额外带回 `Location`——下载附件时 CNB 会 302 到对象存储，
/// 调用方要能拿到跳转地址（并且换一次不带令牌的请求）。
fn http_request_full(
    root: &Path,
    method: &str,
    url: &str,
    token: Option<&str>,
    body: Option<&serde_json::Value>,
    upload: Option<&Path>,
) -> Result<(u16, String, Vec<u8>), FcmdError> {
    let sequence = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("fcmd-release-{}-{sequence}", std::process::id()));
    fs::create_dir_all(&dir)
        .map_err(|err| FcmdError::failure(format!("创建临时目录失败：{err}")))?;
    let out = dir.join("body.out");
    let config = dir.join("curl.conf");
    let mut text = String::new();
    text.push_str(&format!("url = \"{}\"\n", curl_escape(url)));
    text.push_str(&format!("request = \"{}\"\n", method));
    text.push_str("silent\nshow-error\n");
    text.push_str(&format!(
        "output = \"{}\"\n",
        curl_escape(&out.to_string_lossy())
    ));
    // 两个值用空格隔开：同一个 write-out 里同时取状态码与跳转地址。
    text.push_str("write-out = \"%{http_code} %{redirect_url}\"\n");
    text.push_str("header = \"Accept: application/json\"\n");
    if let Some(token) = token {
        text.push_str(&format!(
            "header = \"Authorization: Bearer {}\"\n",
            curl_escape(token)
        ));
    }
    if let Some(body) = body {
        let body_path = dir.join("body.json");
        let bytes = serde_json::to_vec(body)
            .map_err(|err| FcmdError::internal(format!("序列化请求失败：{err}")))?;
        fs::write(&body_path, bytes)
            .map_err(|err| FcmdError::failure(format!("写请求体失败：{err}")))?;
        text.push_str("header = \"Content-Type: application/json\"\n");
        text.push_str(&format!(
            "data-binary = \"@{}\"\n",
            curl_escape(&body_path.to_string_lossy())
        ));
    }
    if let Some(upload) = upload {
        text.push_str("header = \"Expect:\"\n");
        text.push_str(&format!(
            "upload-file = \"{}\"\n",
            curl_escape(&upload.to_string_lossy())
        ));
    }
    fs::write(&config, text)
        .map_err(|err| FcmdError::failure(format!("写 curl 配置失败：{err}")))?;

    let output = Command::new(curl_program())
        .arg("--config")
        .arg(&config)
        .current_dir(root)
        .fcmd_output()
        .map_err(|err| FcmdError::precondition(format!("无法执行 curl：{err}")))?;
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !output.success() {
        let _ = fs::remove_dir_all(&dir);
        return Err(FcmdError::failure(format!(
            "curl 失败（{}）：{stderr}",
            output.code.unwrap_or(-1)
        )));
    }
    let meta = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let (status_text, redirect) = meta.split_once(' ').unwrap_or((meta.as_str(), ""));
    let status = status_text
        .parse::<u16>()
        .map_err(|_| FcmdError::failure(format!("curl 没有返回状态码：{meta}")))?;
    let bytes = fs::read(&out).unwrap_or_default();
    let _ = fs::remove_dir_all(&dir);
    Ok((status, redirect.trim().to_string(), bytes))
}

fn curl_program() -> &'static str {
    if cfg!(windows) && Path::new(r"C:\Windows\System32\curl.exe").is_file() {
        r"C:\Windows\System32\curl.exe"
    } else {
        "curl"
    }
}

fn curl_escape(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace(&['\r', '\n'][..], "")
}

// ---------------------------------------------------------------------------
// CI 阶段
// ---------------------------------------------------------------------------

fn run_ci(ctx: &Ctx, args: &ReleaseArgs, stage: &str) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let root = args.root.as_path();
    match stage {
        "wheel" => {
            let wheel = build_wheel(
                root,
                args.expected.as_deref(),
                args.compatibility.as_deref(),
                args.target.as_deref(),
            )?;
            printer.ok(format!("wheel：{}", file_label(&wheel)));
        }
        "sdist" => {
            let tarball = build_sdist(root)?;
            printer.ok(format!("sdist：{}", file_label(&tarball)));
        }
        "binary" => {
            let version = read_current_version(root)?;
            let archive = build_binary(root, &version, args.target.as_deref())?;
            printer.ok(format!("binary：{}", file_label(&archive)));
        }
        "checksum" => {
            let out = args.sums.as_deref().unwrap_or("SHA256SUMS.txt");
            let files = dist_packages(root)?;
            write_checksums(root, out, &files)?;
            printer.ok(format!("校验和：{out}"));
        }
        "sign" => {
            let name = args.sums.as_deref().unwrap_or("SHA256SUMS.txt");
            let file = root.join(name);
            let key = minisign_key()?;
            let sig = sign_checksums(root, &file, &key)?;
            printer.ok(format!("签名：{}", file_label(&sig)));
        }
        "notes" => {
            let tag = cnb_tag()?;
            let notes = root.join(format!("docs/releases/{tag}.md"));
            if !notes.is_file() {
                return Err(FcmdError::precondition(format!(
                    "缺少发布说明 {}",
                    notes.display()
                )));
            }
            copy_file(&notes, &root.join("RELEASE_NOTES.md"))?;
            printer.ok(format!("发布说明：docs/releases/{tag}.md"));
        }
        "wait" => {
            let tag = cnb_tag()?;
            let remote = detect_remote(root).unwrap_or_else(|| "origin".to_string());
            let cnb = cnb_context(root, &remote)?;
            wait_release(root, &cnb, &tag, 1800, &printer)?;
            printer.ok(format!("Release {tag} 已就绪"));
        }
        "verify-release" => {
            let tag = cnb_tag()?;
            let remote = detect_remote(root).unwrap_or_else(|| "origin".to_string());
            let cnb = cnb_context(root, &remote)?;
            let token = cnb
                .token
                .as_deref()
                .ok_or_else(|| FcmdError::precondition("缺少 CNB 令牌"))?;
            let url = format!("{}/{}/-/releases/tags/{}", cnb.api, cnb.slug, tag);
            let (status, release) = http_json(root, "GET", &url, Some(token), None)?;
            if status != 200 {
                return Err(FcmdError::failure(format!(
                    "读 CNB Release 失败：HTTP {status}"
                )));
            }
            let mut expected = Vec::new();
            let names = release["assets"]
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item["name"].as_str())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            if args.expected.is_none() && args.sums.is_none() {
                // release-linux：Release 由这条流水线创建，要求 Linux 全套附件。
                expected.extend([
                    "SHA256SUMS.txt".to_string(),
                    "SHA256SUMS.txt.minisig".to_string(),
                    "RELEASE_NOTES.md".to_string(),
                ]);
                if !names.iter().any(|name| name.ends_with(".whl")) {
                    return Err(FcmdError::failure(format!("Release {tag} 缺 wheel")));
                }
                if !names
                    .iter()
                    .any(|name| name.contains("x86_64-unknown-linux-gnu.tar.gz"))
                {
                    return Err(FcmdError::failure(format!("Release {tag} 缺 Linux 二进制")));
                }
            }
            if let Some(sums) = args.sums.as_deref() {
                expected.push(sums.to_string());
            }
            if let Some(platform) = args.expected.as_deref()
                && !names.iter().any(|name| name.contains(platform))
            {
                return Err(FcmdError::failure(format!(
                    "Release {tag} 缺 *{platform}*.whl"
                )));
            }
            verify_release_assets(&release, &expected)?;
            printer.ok(format!("Release {tag} 附件核对通过"));
        }
        "verify-windows" => {
            let tag = cnb_tag()?;
            let version = read_current_version(root)?;
            let remote = detect_remote(root).unwrap_or_else(|| "origin".to_string());
            let cnb = cnb_context(root, &remote)?;
            let token = cnb
                .token
                .as_deref()
                .ok_or_else(|| FcmdError::precondition("缺少 CNB 令牌"))?;
            let url = format!("{}/{}/-/releases/tags/{}", cnb.api, cnb.slug, tag);
            let (status, release) = http_json(root, "GET", &url, Some(token), None)?;
            if status != 200 {
                return Err(FcmdError::failure(format!(
                    "读 CNB Release 失败：HTTP {status}"
                )));
            }
            verify_release_assets(&release, &expected_windows_assets(&version))?;
            printer.ok(format!("Release {tag} 的 Windows 附件核对通过"));
        }
        "collect" => {
            let tag = cnb_tag()?;
            let version = read_current_version(root)?;
            let remote = detect_remote(root).unwrap_or_else(|| "origin".to_string());
            let cnb = cnb_context(root, &remote)?;
            let files = collect_remote_artifacts(root, &cnb, &tag, &version, &printer)?;
            printer.ok(format!(
                "取回并校验 {} 个文件：{}",
                files.len(),
                files
                    .iter()
                    .map(|path| file_label(path))
                    .collect::<Vec<_>>()
                    .join("、")
            ));
        }
        "publish-pypi" => {
            let token = std::env::var("PYPI_TOKEN")
                .ok()
                .filter(|value| !value.trim().is_empty());
            let Some(token) = token else {
                printer.ok("未注入 PYPI_TOKEN，跳过 PyPI 发布");
                return Ok(());
            };
            let files: Vec<PathBuf> = dist_packages(root)?
                .into_iter()
                .filter(|path| {
                    let name = file_label(path);
                    name.ends_with(".whl") || name.ends_with(".tar.gz")
                })
                .collect();
            if files.is_empty() {
                return Err(FcmdError::precondition("dist 里没有可发布的文件"));
            }
            ensure_uv(root)?;
            let mut command = Command::new("uv");
            command
                .args(["publish", "--check-url", "https://pypi.org/simple/fcmd/"])
                .args(&files)
                .env("UV_PUBLISH_TOKEN", token);
            run_checked(root, &mut command, "uv publish")?;
            printer.ok("PyPI 发布完成");
        }
        other => {
            return Err(FcmdError::data(format!(
                "未知的 CI 阶段：{other}（wheel/sdist/binary/checksum/sign/notes/wait/verify-release/verify-windows/collect/publish-pypi）"
            )));
        }
    }
    Ok(())
}

fn cnb_tag() -> Result<String, FcmdError> {
    std::env::var("CNB_BRANCH")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| FcmdError::precondition("缺少 CNB_BRANCH（tag 名）"))
}

fn ensure_uv(root: &Path) -> Result<(), FcmdError> {
    if command_available("uv") {
        return Ok(());
    }
    let mut command = Command::new("python");
    command.args(["-m", "pip", "install", "--quiet", "uv"]);
    run_checked(root, &mut command, "pip install uv")?;
    Ok(())
}

fn dist_packages(root: &Path) -> Result<Vec<PathBuf>, FcmdError> {
    let dist = root.join("dist");
    if !dist.is_dir() {
        return Err(FcmdError::precondition("缺少 dist/"));
    }
    // 只算当前版本的产物：dist/ 是跨版本复用的目录，旧版本残留既不该进校验和，
    // 也不该跟着 Release 的 `dist/*.whl` 通配一起上传。
    let version = read_current_version(root)?;
    let dashed = format!("fcmd-{version}-");
    let dotted = format!("fcmd-{version}.");
    let mut files = Vec::new();
    for entry in
        fs::read_dir(&dist).map_err(|err| FcmdError::failure(format!("读不了 dist：{err}")))?
    {
        let entry = entry.map_err(|err| FcmdError::failure(format!("读不了 dist：{err}")))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = file_label(&path);
        if !name.starts_with(&dashed) && !name.starts_with(&dotted) {
            continue;
        }
        if name.ends_with(".whl") || name.ends_with(".tar.gz") || name.ends_with(".zip") {
            files.push(path);
        }
    }
    if files.is_empty() {
        return Err(FcmdError::precondition(format!(
            "dist/ 里没有 {version} 的产物：先跑 release --ci wheel / sdist / binary"
        )));
    }
    files.sort();
    Ok(files)
}

// ---------------------------------------------------------------------------
// 小工具
// ---------------------------------------------------------------------------

fn command_available(name: &str) -> bool {
    Command::new(name)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
        || Command::new(name)
            .arg("-v")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
}

fn run_checked(
    root: &Path,
    command: &mut Command,
    label: &str,
) -> Result<ProcessOutput, FcmdError> {
    run_checked_with_timeout(root, command, label, DEFAULT_TIMEOUT)
}

fn run_checked_with_timeout(
    root: &Path,
    command: &mut Command,
    label: &str,
    timeout: Duration,
) -> Result<ProcessOutput, FcmdError> {
    let output = output_with_timeout(command.current_dir(root), timeout)
        .map_err(|err| FcmdError::precondition(format!("无法执行 {label}：{err}")))?;
    if output.success() {
        return Ok(output);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let text = if stderr.trim().is_empty() {
        stdout.trim().to_string()
    } else {
        stderr.trim().to_string()
    };
    let tail = text
        .lines()
        .rev()
        .take(8)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join("\n");
    let reason = if output.timed_out {
        format!("{label} 超时（{}s）", timeout.as_secs())
    } else {
        format!("{label} 失败（退出码 {}）", output.code.unwrap_or(-1))
    };
    Err(FcmdError::failure(format!("{reason}\n{tail}")))
}

fn files_with_ext(dir: &Path, ext: &str) -> Result<Vec<PathBuf>, FcmdError> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)
        .map_err(|err| FcmdError::failure(format!("读不了 {}：{err}", dir.display())))?
    {
        let entry = entry.map_err(|err| FcmdError::failure(format!("读不了目录：{err}")))?;
        let path = entry.path();
        if path.is_file() && file_label(&path).ends_with(&format!(".{ext}")) {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

fn remove_by_ext(dir: &Path, ext: &str) -> Result<(), FcmdError> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)
        .map_err(|err| FcmdError::failure(format!("读不了 {}：{err}", dir.display())))?
    {
        let entry = entry.map_err(|err| FcmdError::failure(format!("读不了目录：{err}")))?;
        let path = entry.path();
        if path.is_file() && file_label(&path).ends_with(&format!(".{ext}")) {
            fs::remove_file(&path)
                .map_err(|err| FcmdError::failure(format!("删不掉 {}：{err}", path.display())))?;
        }
    }
    Ok(())
}

/// 按文件名尾部删文件：用于清掉同一目标三元组的旧版本归档，
/// 与压缩格式绑定的 `remove_by_ext` 互补（`.tar.gz` 同时是 sdist 的后缀）。
fn remove_files_ending_with(dir: &Path, suffix: &str) -> Result<(), FcmdError> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)
        .map_err(|err| FcmdError::failure(format!("读不了 {}：{err}", dir.display())))?
    {
        let entry = entry.map_err(|err| FcmdError::failure(format!("读不了目录：{err}")))?;
        let path = entry.path();
        if path.is_file() && file_label(&path).ends_with(suffix) {
            fs::remove_file(&path)
                .map_err(|err| FcmdError::failure(format!("删不掉 {}：{err}", path.display())))?;
        }
    }
    Ok(())
}

fn copy_file(from: &Path, to: &Path) -> Result<(), FcmdError> {
    fs::copy(from, to)
        .map(|_| ())
        .map_err(|err| FcmdError::failure(format!("复制 {} 失败：{err}", from.display())))
}

fn file_label(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string())
}

fn powershell_path(path: &Path) -> String {
    path.to_string_lossy().replace('\'', "''")
}
