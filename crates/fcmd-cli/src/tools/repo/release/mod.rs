//! `fcmd release`：跨仓库的发版准备与端到端发布（ADR 0016 / ADR 0037）。
//!
//! `--apply` 走完整链路：预检 → 版本同步 → 说明 → 本地门禁 → 提交 → 推分支并等
//! CNB push 门禁全绿 → 打并推 tag → 等 4 条 tag 流水线全绿 → 取回校验 Release
//! 附件 → 一次性发 PyPI → 回查。`--publish` 只补后半场；`--no-publish` 只做本地
//! tag 与推送。构建、签名与附件上传仍归 CNB tag 流水线，本机只做汇总与 PyPI 单点写入。
//!
//! 默认入口是只读预演；只有 `--apply`（或 `--publish`）会写仓库、联网或推送。

use fcmd_core::paths::machine_path;
use fcmd_core::process::{
    CommandOutputExt, DEFAULT_TIMEOUT, ProcessOutput, decode_output, output_with_timeout,
};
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

use crate::tools::common;
use crate::tools::gitops;
use crate::tools::repo_profile::ProfileCatalog;
mod build;
mod ci;
mod cnb;
mod git;
mod installer;
mod marker;
mod notes;
mod publish;
mod status;
mod util;
mod version;

use build::*;
use ci::*;
use cnb::*;
use git::*;
use installer::*;
use marker::*;
use notes::*;
use publish::*;
use status::*;
use util::*;
pub(crate) use version::*;

#[cfg(test)]
mod tests;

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

    /// 仓库画像 id（默认按目录自动识别；可覆盖 `$FCMD_HOME/profiles/<id>.toml`）
    #[arg(long, value_name = "ID")]
    pub profile: Option<String>,

    /// 目标版本（默认在当前版本上 +1 patch；`--apply` 之后沿用同一版本）
    #[arg(long, value_name = "X.Y.Z")]
    pub version: Option<String>,

    /// 执行完整发版：版本同步 → 说明 → 门禁 → 提交 → 推分支等 CNB 门禁 → tag → 等发版流水线 → 发 PyPI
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

    /// 只发后半场：等已推送 tag 的 4 条流水线与附件 → 取回校验 → 发 PyPI
    #[arg(long)]
    pub publish: bool,

    /// `--apply` 只做到本地 tag 与推送（跳过远端门禁等待、发版流水线与 PyPI；本地 fixture / 离线预发用）
    #[arg(long, conflicts_with = "publish")]
    pub no_publish: bool,

    /// 允许替换 Release 上同名但哈希不同的已发布附件（默认报 release.asset-conflict）
    #[arg(long)]
    pub replace_assets: bool,

    /// 恢复分支：校验 dist/ 后比对 Release，只补传缺失附件（仅 fcmd 画像）
    #[arg(long, conflicts_with_all = ["apply", "publish", "check", "status", "dry_run", "ci", "no_publish", "version"])]
    pub republish_assets: bool,

    /// 只打印发布步骤，不取回、不联网、不写文件
    #[arg(long)]
    pub dry_run: bool,

    /// CI 专用：只跑某个发版阶段（wheel/sdist/binary/checksum/sign/notes/wait/verify-release/verify-windows/collect/publish-pypi/upload-assets）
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
    Republish,
}

impl Stage {
    fn from_args(args: &ReleaseArgs) -> Self {
        if args.republish_assets {
            Self::Republish
        } else if args.check {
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
            Self::Publish => "发布（等 tag 流水线全绿 → 取回校验 → 一次性发 PyPI）",
            Self::Apply => "执行（版本 → 说明 → 门禁 → 提交 → 推分支等 CNB 门禁 → tag → 等发版流水线 → PyPI）",
            Self::Republish => "补发（校验 dist/ → 比对 Release → 补传缺失附件 → 回查）",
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
            "package" => "安装包构建",
            "artifacts" => "制品自检",
            "tag" => "tag",
            "push" => "推送",
            "push-ci" => "远端门禁",
            "release-ci" => "发版流水线",
            "collect" => "取回校验",
            "upload" => "上传附件",
            "verify-assets" => "回查附件",
            "pypi" => "PyPI",
            "verify" => "回查",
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
    project: String,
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
    if matches!(stage, Stage::Publish | Stage::Republish) {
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

    let catalog = ProfileCatalog::load(&ctx.home)?;
    let profile = resolve_profile(&catalog, root, args.profile.as_deref())?;
    ensure_git_repo(root)?;
    if args.republish_assets {
        return run_republish_assets(&printer, args, root, &profile);
    }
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
    let end_to_end = profile.tag_supported && !args.no_publish;

    // `--apply` 会推送，先把远端状态拉下来；预演保持离线，不碰网络。
    // 注意 fetch 可能把远端已有 tag 带到本地，所以本地 tag 状态要在 fetch 之后再算。
    let remote_result = if stage == Stage::Apply && profile.tag_supported && !args.dry_run {
        Some(remote_snapshot(root, &remote, &branch, &tag))
    } else {
        None
    };
    let remote_tag = matches!(&remote_result, Some(Ok(state)) if state.tag_exists);
    let local_tag = tag_exists(root, &tag)?;
    let tag_at_head = local_tag && tag_points_head(root, &tag)?;

    let mut checks: Vec<Check> = Vec::new();
    let mut errors: Vec<Check> = Vec::new();

    push_check(
        &mut checks,
        &mut errors,
        Check::ok("project", format!("{}：{}", profile.id, profile.title)),
    );

    if branch == DEFAULT_BRANCH {
        push_check(&mut checks, &mut errors, Check::ok("branch", "分支 main"));
    } else if stage == Stage::Apply && end_to_end {
        push_check(
            &mut checks,
            &mut errors,
            Check::error(
                "branch",
                format!("当前分支 {branch}；端到端发版必须从 main 推送并等待 CNB 门禁"),
            ),
        );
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

    let version_problems = check_versions(root, &profile, &current);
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
        if local_tag && tag_at_head {
            push_check(
                &mut checks,
                &mut errors,
                Check::ok(
                    "tag",
                    format!("远端 {remote} 已有 tag {tag}（指向当前提交），继续后续步骤"),
                ),
            );
        } else {
            push_check(
                &mut checks,
                &mut errors,
                Check::error(
                    "tag",
                    format!("远端 {remote} 已有 tag {tag} 且未指向当前提交，换一个版本号（--version）"),
                ),
            );
        }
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

    if let Some(readme_rel) = profile.readme.as_deref() {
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
        let message = if let Some(installer) = &profile.installer {
            format!(
                "使用已有 tag {tag}：等 CNB tag 校验（{}）全绿后，从 {}/ 幂等补发安装包并回查",
                profile.tag_gates.join(" / "),
                installer.dir
            )
        } else {
            format!("使用已有 tag {tag}：等 4 条 tag 流水线全绿后取回校验并发布 PyPI")
        };
        push_check(&mut checks, &mut errors, Check::ok("tag-flow", message));
    } else if !profile.tag_supported {
        push_check(
            &mut checks,
            &mut errors,
            Check::ok(
                "tag-flow",
                "本命令只到提交；tag 由 make release 打（make push → make release）",
            ),
        );
    } else if end_to_end {
        let message = if profile.installer.is_some() {
            "先推分支等 CNB push 门禁全绿才打 tag；tag 后等 CNB tag 校验全绿，再幂等上传安装包并回查"
                .to_string()
        } else {
            "先推分支等 CNB push 门禁全绿才打 tag；tag 后等 4 条发版流水线并自动发 PyPI"
                .to_string()
        };
        push_check(&mut checks, &mut errors, Check::ok("tag-flow", message));
    } else {
        push_check(
            &mut checks,
            &mut errors,
            Check::ok(
                "tag-flow",
                "已指定 --no-publish：本地打 tag 并推送，不等远端流水线、不发 PyPI",
            ),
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
            Check::ok(
                "gates",
                format!("本地门禁 {gate_count} 条；远端 CNB push 门禁在打 tag 前必须全绿"),
            ),
        );
    } else {
        push_check(
            &mut checks,
            &mut errors,
            Check::ok("gates", format!("门禁 {gate_count} 条（--apply 时运行）")),
        );
    }

    // 端到端发版的前置依赖全部在预检里暴露：缺令牌、缺 PyPI 凭据、缺上传工具
    // 在改动任何文件之前就报错，而不是打完 tag、等了流水线才发现发不出去。
    let full_publish = end_to_end && matches!(stage, Stage::Apply | Stage::Publish);
    if full_publish && !args.dry_run {
        let cnb_check = match cnb_context(root, &remote) {
            Ok(cnb) => {
                let need = if profile.installer.is_some() {
                    "需要 Release 写权限，用于上传附件"
                } else {
                    "需要 Release 与提交状态读取权限"
                };
                if cnb.token.is_none() {
                    Check::error(
                        "cnb",
                        format!("缺少 CNB 令牌：设置 CNB_TOKEN（{need}）"),
                    )
                } else if !curl_ready() {
                    Check::error(
                        "cnb",
                        format!("找不到 curl（{}）：发布链路需要它调用 CNB API", curl_program()),
                    )
                } else if profile.installer.is_some() {
                    Check::ok(
                        "cnb",
                        format!("CNB {}：令牌与 curl 就绪（{need}，会校验门禁并上传安装包）", cnb.slug),
                    )
                } else {
                    Check::ok(
                        "cnb",
                        format!("CNB {}：令牌与 curl 就绪（会校验 push 门禁与 tag 流水线）", cnb.slug),
                    )
                }
            }
            Err(err) => Check::error("cnb", format!("CNB 配置不可用：{err}")),
        };
        push_check(&mut checks, &mut errors, cnb_check);

        if profile.publishes_pypi {
            let token_present = std::env::var("PYPI_TOKEN")
                .ok()
                .map(|value| !value.trim().is_empty())
                .unwrap_or(false);
            let uploader = if token_present && command_available("uv") {
                Some("uv publish")
            } else if command_available("uvx") {
                Some("uvx twine")
            } else {
                None
            };
            let pypi_check = if !token_present && !pypirc_exists() {
                Check::error(
                    "pypi",
                    "缺少 PyPI 凭据：设置 PYPI_TOKEN 或配置 ~/.pypirc（缺凭据会直接失败，不再静默跳过）",
                )
            } else if uploader.is_none() {
                Check::error(
                    "pypi",
                    "缺少上传工具：安装 uv（提供 uv/uvx），或设置 PYPI_TOKEN 后确保 uv 在 PATH",
                )
            } else {
                Check::ok(
                    "pypi",
                    format!(
                        "PyPI 凭据就绪，上传方式：{}",
                        uploader.unwrap_or("uvx twine")
                    ),
                )
            };
            push_check(&mut checks, &mut errors, pypi_check);
        }
    }

    if let Some(installer) = &profile.installer {
        let package_check = if stage == Stage::Apply && !args.dry_run {
            if !cfg!(windows) {
                Check::error(
                    "package",
                    format!(
                        "{} 的安装包只能在 Windows 上构建（{}）",
                        profile.id,
                        installer.package.join(" ")
                    ),
                )
            } else if !command_available("pwsh") {
                Check::error(
                    "package",
                    "找不到 pwsh：安装包构建 / 自检钩子需要 PowerShell 7（pwsh）",
                )
            } else {
                Check::ok(
                    "package",
                    format!(
                        "安装包钩子就绪：{}；{}",
                        installer.package.join(" "),
                        installer.artifacts.join(" ")
                    ),
                )
            }
        } else {
            Check::ok(
                "package",
                format!(
                    "安装包产物目录 {}/（--apply 时运行 package / artifacts）",
                    installer.dir
                ),
            )
        };
        push_check(&mut checks, &mut errors, package_check);
        if installer.sign_manifest {
            let sign_check = if matches!(stage, Stage::Apply | Stage::Publish) && !args.dry_run {
                if !command_available("minisign") {
                    Check::error(
                        "sign",
                        "找不到 minisign：安装包清单签名需要它（winget install --id jedisct1.minisign -e / apt-get install minisign）",
                    )
                } else {
                    match minisign_key() {
                        Ok(_) => Check::ok(
                            "sign",
                            format!("安装包清单签名就绪：上传前生成 {}.minisig", installer.manifest),
                        ),
                        Err(err) => Check::error("sign", err.to_string()),
                    }
                }
            } else {
                Check::ok(
                    "sign",
                    format!(
                        "安装包清单签名已启用：--apply/--publish 时生成 {}.minisig",
                        installer.manifest
                    ),
                )
            };
            push_check(&mut checks, &mut errors, sign_check);
        }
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
        project: profile.id.to_string(),
        root: machine_path(root),
        stage,
        version: VersionPair {
            from: current.to_string(),
            to: target.to_string(),
            tag: tag.clone(),
        },
        checks,
        steps: planned_steps(
            &profile,
            stage,
            &tag,
            &notes_detail,
            &remote,
            &branch,
            end_to_end,
        ),
        files: Vec::new(),
        next: next_steps(&profile, stage, &notes_rel),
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

    if stage == Stage::Apply && !args.dry_run {
        execute(
            ctx,
            &printer,
            root,
            &profile,
            &current,
            &target,
            &remote,
            args,
            &mut report,
        )?;
    }

    if full_publish && !args.dry_run {
        publish(
            ctx,
            &printer,
            root,
            &profile,
            &tag,
            &target,
            &remote,
            args,
            &mut report,
        )?;
    }

    if matches!(stage, Stage::Apply | Stage::Publish) && !args.dry_run {
        clear_marker(root);
    }

    if printer.is_json() {
        printer.data(&report);
    } else {
        printer.block(&render(&report, &printer));
    }
    Ok(())
}

/// `--republish-assets` 显式恢复分支：只校验 `dist/`、比对并补传 fcmd Release 附件。
fn run_republish_assets(
    printer: &Printer,
    args: &ReleaseArgs,
    root: &Path,
    profile: &ActiveProfile<'_>,
) -> ToolResult {
    if profile.id != "fcmd" || profile.installer.is_some() {
        return Err(FcmdError::precondition(format!(
            "--republish-assets 只支持 fcmd 画像（当前 {}）",
            profile.id
        ))
        .with_code("release.precondition-failed")
        .with_hint("安装包画像直接走 --publish 幂等上传；fcmd 用 --republish-assets 补发缺失附件"));
    }
    let version = read_current_version(root)?;
    let tag = format!("v{version}");
    let prepared = prepare_fcmd_assets(root, &tag, &version)?;
    let remote = match args.remote.clone().or_else(|| detect_remote(root)) {
        Some(name) => name,
        None => "origin".to_string(),
    };
    let cnb = cnb_context(root, &remote)?;
    if cnb.token.is_none() {
        return Err(FcmdError::precondition(
            "缺少 CNB 令牌：设置 CNB_TOKEN（需要 Release 写权限）",
        )
        .with_code("release.token-missing")
        .with_hint("设置 CNB_TOKEN 后重试"));
    }
    if !curl_ready() {
        return Err(FcmdError::precondition(format!(
            "找不到 curl（{}）：上传 Release 附件需要它",
            curl_program()
        )));
    }

    let outcome = sync_fcmd_assets(
        root,
        &cnb,
        &tag,
        &prepared,
        args.replace_assets,
        printer,
    )?;
    let upload_detail = if outcome.uploaded.is_empty() {
        format!("全部跳过：{} 个附件哈希一致", outcome.skipped)
    } else {
        format!(
            "补传 {} 个（{}）、跳过 {} 个",
            outcome.uploaded.len(),
            outcome.uploaded.join("、"),
            outcome.skipped
        )
    };
    let mut steps = vec![
        Step::planned("upload", "比对 Release 附件：缺失上传 / 同哈希跳过 / 异哈希冲突"),
        Step::planned("verify-assets", "重列 Release 附件并下载回算 SHA256"),
    ];
    set_step(&mut steps, "upload", StepStatus::Done, upload_detail);
    set_step(
        &mut steps,
        "verify-assets",
        StepStatus::Done,
        format!("{} 个附件回查哈希一致", outcome.total),
    );
    let report = Report {
        project: profile.id.to_string(),
        root: machine_path(root),
        stage: Stage::Republish,
        version: VersionPair {
            from: version.to_string(),
            to: version.to_string(),
            tag: tag.clone(),
        },
        checks: vec![
            Check::ok("project", format!("{}：{}", profile.id, profile.title)),
            Check::ok(
                "dist",
                format!("dist/ 校验和一致（{} 个 Release 附件）", outcome.total),
            ),
            Check::ok("release", format!("Release {tag} 附件已核验")),
        ],
        steps,
        files: outcome.uploaded,
        next: vec![format!("fcmd release --status 复核 {tag} 的 Release 附件")],
    };
    if printer.is_json() {
        printer.data(&report);
    } else {
        printer.block(&render(&report, printer));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn execute(
    ctx: &Ctx,
    printer: &Printer,
    root: &Path,
    profile: &ActiveProfile<'_>,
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
    for item in &profile.targets {
        if sync_target(root, item, current, target)? {
            push_unique(&mut changed, item.path().to_string());
        }
    }
    verify_versions(root, profile.release, target)?;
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
        for command in &profile.gates {
            let step_started = Instant::now();
            let output = run_command(root, command)?;
            if !output.success() {
                let stdout = decode_output(&output.stdout);
                let stderr = decode_output(&output.stderr);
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
    if let Some(readme) = profile.readme.as_deref() {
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

    // 4.5 安装包产物：必须在已提交的干净树上构建；构建窗口内 HEAD / 工作树变化就拒绝打 tag。
    if let Some(installer) = &profile.installer {
        if git_dirty(root)? != 0 {
            return Err(FcmdError::precondition(
                "工作区有未提交改动：安装包必须在已提交的干净树上构建",
            )
            .with_code("release.precondition-failed"));
        }
        let head_before = git_head_sha(root)?;
        let started = Instant::now();
        let mut command = Command::new(&installer.package[0]);
        command.args(&installer.package[1..]);
        run_checked_with_timeout(
            root,
            &mut command,
            &installer.package.join(" "),
            BUILD_TIMEOUT,
        )?;
        set_step(
            &mut report.steps,
            "package",
            StepStatus::Done,
            format!(
                "{}（{:.1}s）",
                installer.package.join(" "),
                started.elapsed().as_secs_f64()
            ),
        );

        let started = Instant::now();
        if !installer.artifacts.is_empty() {
            let mut command = Command::new(&installer.artifacts[0]);
            command.args(&installer.artifacts[1..]);
            run_checked_with_timeout(
                root,
                &mut command,
                &installer.artifacts.join(" "),
                BUILD_TIMEOUT,
            )?;
        }
        let checked = validate_installer_artifacts(root, target, installer)?;
        set_step(
            &mut report.steps,
            "artifacts",
            StepStatus::Done,
            format!(
                "{} 个产物哈希一致（{:.1}s）",
                checked.len(),
                started.elapsed().as_secs_f64()
            ),
        );

        if git_head_sha(root)? != head_before || git_dirty(root)? != 0 {
            return Err(FcmdError::precondition(
                "打包 / 自检期间 HEAD 或工作树发生变化：拒绝继续打 tag（产物与提交不同源）",
            )
            .with_code("release.precondition-failed"));
        }
    }

    // 5. 推送 / tag：默认端到端路径先推分支，等 CNB push 门禁全绿后才打 tag；
    //    `--no-publish` 走本地路径，tag 与分支一起推，不等远端流水线。
    if profile.tag_supported {
        let tag = report.version.tag.clone();
        let branch = git_branch(root)?;
        if args.no_publish {
            if tag_exists(root, &tag)? {
                set_step(
                    &mut report.steps,
                    "tag",
                    StepStatus::Skipped,
                    format!("复用已有 tag {tag}"),
                );
            } else {
                git_tag(root, &tag)?;
                set_step(&mut report.steps, "tag", StepStatus::Done, tag.clone());
            }
            git_push(root, remote, &branch, &tag)?;
            set_step(
                &mut report.steps,
                "push",
                StepStatus::Done,
                format!("{} 的分支与 {}", remote, tag),
            );
        } else {
            // 5.1 分支先到：CNB main 的 push 流水线在这个提交上跑完整门禁。
            git_push_branch(root, remote, &branch)?;
            set_step(
                &mut report.steps,
                "push",
                StepStatus::Done,
                format!("{} 的分支 {branch}", remote),
            );
            // 5.2 等 CNB push 门禁全绿：测试不过就停在这里，绝不创建/推送 tag。
            let cnb = cnb_context(root, remote)?;
            let sha = git_head_sha(root)?;
            let push_gates = profile.gate_names(PipelineKind::Push);
            wait_pipeline_gate(
                root,
                &cnb,
                &sha,
                PipelineKind::Push,
                &push_gates,
                1800,
                printer,
            )?;
            set_step(
                &mut report.steps,
                "push-ci",
                StepStatus::Done,
                format!("{} 全绿", push_gates.join(" / ")),
            );
            // 5.3 门禁通过后才打 tag 并推送。
            let short = &sha[..sha.len().min(8)];
            if tag_exists(root, &tag)? {
                if !tag_points_head(root, &tag)? {
                    return Err(FcmdError::precondition(format!(
                        "本地 tag {tag} 不指向当前提交 {short}，先处理旧 tag 或换一个版本号"
                    )));
                }
                git_push_tag(root, remote, &tag)?;
                set_step(
                    &mut report.steps,
                    "tag",
                    StepStatus::Skipped,
                    format!("复用已有 tag {tag}（已推送）"),
                );
            } else {
                git_tag(root, &tag)?;
                git_push_tag(root, remote, &tag)?;
                set_step(
                    &mut report.steps,
                    "tag",
                    StepStatus::Done,
                    format!("{tag} → {short}（已推送）"),
                );
            }
        }
    } else {
        set_step(
            &mut report.steps,
            "tag",
            StepStatus::Skipped,
            "由 make release 打".to_string(),
        );
        set_step(
            &mut report.steps,
            "push",
            StepStatus::Skipped,
            "由 make push 完成".to_string(),
        );
    }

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

// ---------------------------------------------------------------------------
// 版本解析与文本改写（不引入 regex：按行处理，保留原排版）
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// 发布说明
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// git
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// 版本准备状态（`.git/fcmd-release`）
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// 输出
// ---------------------------------------------------------------------------

fn planned_steps(
    profile: &ActiveProfile<'_>,
    stage: Stage,
    tag: &str,
    notes_detail: &str,
    remote: &str,
    branch: &str,
    end_to_end: bool,
) -> Vec<Step> {
    if stage == Stage::Check {
        return Vec::new();
    }
    if stage == Stage::Publish {
        return publish_steps_planned(profile);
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
        .map(|command| command.get(1).map(String::as_str).unwrap_or(command[0].as_str()))
        .collect::<Vec<_>>()
        .join(" / ");
    let mut steps = vec![
        Step::planned("bump", paths),
        Step::planned("notes", notes_detail.to_string()),
        Step::planned("gates", gate_names),
        Step::planned("commit", format!("chore(release): {tag}")),
    ];
    if let Some(installer) = &profile.installer {
        steps.push(Step::planned("package", installer.package.join(" ")));
        steps.push(Step::planned(
            "artifacts",
            format!(
                "{}；校验 {}/{} 与产物哈希",
                installer.artifacts.join(" "),
                installer.dir,
                installer.manifest
            ),
        ));
    }
    if profile.tag_supported && end_to_end {
        steps.push(Step::planned(
            "push",
            format!("{remote} 的 {branch}（先推分支触发 CNB 门禁）"),
        ));
        steps.push(Step::planned(
            "push-ci",
            format!("等 CNB push 门禁：{}", profile.push_gates.join(" / ")),
        ));
        steps.push(Step::planned("tag", format!("{tag}（门禁通过后打 tag 并推送）")));
        steps.extend(publish_steps_planned(profile));
    } else if profile.tag_supported {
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

fn next_steps(profile: &ActiveProfile<'_>, stage: Stage, notes_rel: &str) -> Vec<String> {
    let configured = match stage {
        Stage::Check | Stage::Republish => return Vec::new(),
        Stage::Plan => profile.next_steps.plan.as_ref(),
        Stage::Publish => profile.next_steps.publish.as_ref(),
        Stage::Apply => profile.next_steps.apply.as_ref(),
    };
    if let Some(items) = configured {
        return items
            .iter()
            .map(|item| item.replace("{notes_rel}", notes_rel))
            .collect();
    }
    match stage {
        Stage::Check | Stage::Republish => Vec::new(),
        Stage::Plan => vec!["fcmd release --apply".to_string()],
        Stage::Publish => vec![
            format!("若 {notes_rel} 有改动，按发布说明补一次提交"),
            "按 docs/releasing.md §5 核对 CNB Release 与 PyPI 文件".to_string(),
        ],
        Stage::Apply => vec![
            format!("若 {notes_rel} 还是草稿或骨架，按需补写后再提交"),
            "fcmd release --status 复核 CNB Release 与 PyPI 产物".to_string(),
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

// ---------------------------------------------------------------------------
// 发布与 CI 阶段
//
// 这一段是发版的「后半场」：构建、校验和、签名、上传、回查都在 Rust 里做，
// 只调用 maturin / cargo / curl / minisign 这些工具本身，不再执行 scripts/ci。
// Windows 产物由 CNB release-windows 在 Linux 上交叉编译（ADR 0022）；
// 本机 `--publish` 只等附件、校验并写 PyPI，不再编译。
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// 发版自查（`--status`）
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// 构建
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// 校验和与签名
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// PyPI
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// CNB Release
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// HTTP（curl）
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// CI 阶段
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// 小工具
// ---------------------------------------------------------------------------
