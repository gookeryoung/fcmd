//! `fcmd git`：仓库初始化、提交、清理、推送与拉取。
//!
//! 对标 fcmd-old 的 `gittool`：`init` / `commit` / `subrepos` / `clean` / `push` / `pull`
//! 覆盖旧版的 `i` / `a` / `isub` / `c` / `ca` / `p` / `pl`。默认只操作本机仓库，
//! 只有 `push` / `pull` 会联网：`push` 向每个已配置远端推送当前分支与全部 tags，
//! `pull` 拉取当前分支；网络与凭据都交给 git 自己处理。
//!
//! `--json` 的 `data` 固定含 `action` / `root` / `steps` / `summary`；`subrepos` 另给
//! `repos[]`，`clean` 另给 `removed` / `changes[]`（清理后的 `git status --porcelain`）与
//! 仅 `--dry-run` 出现的 `dry_run: true`。

use fcmd_core::paths::machine_path;
use fcmd_core::process::ProcessOutput;
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use fcmd_core::style::Style;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::Serialize;

use crate::tools::gitops::{failure_detail, git_failure, last_line, lines, run_git};

pub const NAME: &str = "git";

const INIT_MESSAGE: &str = "init commit";
const COMMIT_MESSAGE: &str = "chore: update";

/// `git add` 默认跳过办公文档临时产物：Word/Excel 的 `~$*`、LibreOffice 的
/// `.~lock.*#` 与通用 `*.tmp`。exclude pathspec 覆盖任意深度，不含这类文件时
/// 行为与 `git add .` 一致。
const ADD_ARGS: [&str; 5] = [
    "add",
    ".",
    ":(exclude,glob)**/~$*",
    ":(exclude,glob)**/.~lock.*#",
    ":(exclude,glob)**/*.tmp",
];

/// `git clean` 默认保留的编辑器 / 缓存目录；`--all` 时一并清理。
const CLEAN_EXCLUDES: [&str; 9] = [
    ".vscode",
    ".idea",
    ".editorconfig",
    ".trae",
    ".qoder",
    ".venv",
    ".ruff_cache",
    ".tox",
    "node_modules",
];

/// `fcmd` 自己的扩展模块：editable 安装把它放在源码树里（`python/fcmd/_fcmd.*`），
/// 而它正是执行清理的进程已经加载的镜像。删不掉——Windows 删不了映射中的 PE，
/// ReFS 上还会返回 `ERROR_INVALID_PARAMETER`，git 打印
/// `failed to remove ...: Invalid argument` 后非 0 退出，整条 `clean` 因此变红。
/// 默认一律保留，确实要清时用 `--all`。
const SELF_ARTIFACTS: [&str; 3] = ["_fcmd*.pyd", "_fcmd*.so", "_fcmd*.dylib"];

#[derive(Debug, Args)]
pub struct GitArgs {
    /// 仓库目录（默认当前目录）
    #[arg(long, value_name = "DIR", default_value = ".", global = true)]
    pub root: PathBuf,

    #[command(subcommand)]
    pub command: GitCommand,
}

#[derive(Debug, Subcommand)]
pub enum GitCommand {
    /// 初始化仓库并提交（已是仓库时只提交）
    #[command(visible_alias = "i")]
    Init(MessageArgs),
    /// 暂存全部更改并提交（要求已是仓库）
    #[command(visible_alias = "a")]
    Commit(MessageArgs),
    /// 为当前目录下每个子目录初始化仓库并提交
    #[command(visible_alias = "isub")]
    Subrepos(MessageArgs),
    /// 清理未跟踪文件并打印状态
    #[command(visible_alias = "c")]
    Clean(CleanArgs),
    /// 向所有远端推送当前分支与全部 tags
    #[command(visible_alias = "p")]
    Push,
    /// 拉取当前分支
    #[command(visible_alias = "pl")]
    Pull,
}

#[derive(Debug, Args)]
pub struct MessageArgs {
    /// 提交信息；init / subrepos 默认 “init commit”，commit 默认 “chore: update”
    #[arg(short, long, value_name = "TEXT")]
    pub message: Option<String>,
}

#[derive(Debug, Args)]
pub struct CleanArgs {
    /// 连 .venv / node_modules 与 fcmd 自身的扩展、可执行文件一起清理
    #[arg(long)]
    pub all: bool,
    /// 只打印将删除的路径，不实际删除
    #[arg(long)]
    pub dry_run: bool,
}

pub fn run(ctx: &Ctx, args: &GitArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let root = std::path::absolute(&args.root)
        .map_err(|err| FcmdError::data(format!("无法解析目录 {}：{err}", args.root.display())))?;
    let report = execute(&root, &args.command)?;

    // 部分子目录失败时，文本模式先把成功的部分打出来，JSON 模式只留一个错误信封。
    if report.summary.failed > 0 {
        if !printer.is_json() {
            render(&printer, &report);
        }
        return Err(report.into_error());
    }

    if printer.is_json() {
        printer.data(&report);
    } else {
        render(&printer, &report);
    }
    Ok(())
}

fn execute(root: &Path, command: &GitCommand) -> Result<Report, FcmdError> {
    if !root.is_dir() {
        return Err(FcmdError::data(format!("目录不存在：{}", root.display())));
    }

    match command {
        GitCommand::Init(args) => run_init(root, args),
        GitCommand::Commit(args) => run_commit(root, args),
        GitCommand::Subrepos(args) => run_subrepos(root, args),
        GitCommand::Clean(args) => run_clean(root, args),
        GitCommand::Push => run_push(root),
        GitCommand::Pull => run_remote(root, "pull"),
    }
}

fn run_init(root: &Path, args: &MessageArgs) -> Result<Report, FcmdError> {
    let message = resolve_message(args, INIT_MESSAGE)?;
    let mut report = Report::new("init", root);
    report.message = Some(message.clone());
    let mut steps = Vec::new();

    if repo_root(root)?.is_some() {
        steps.push(Step::skipped("init", "已在 Git 仓库内，跳过初始化"));
    } else {
        let output = run_git(root, ["init"])?;
        if !output.success() {
            return Err(git_failure("git init", &output));
        }
        steps.push(Step::ok("init", "已初始化仓库"));
    }

    add_and_commit(root, &message, &mut steps)?;
    report.branch = branch(root)?;
    report.steps = steps;
    report.summarize();
    Ok(report)
}

fn run_commit(root: &Path, args: &MessageArgs) -> Result<Report, FcmdError> {
    let message = resolve_message(args, COMMIT_MESSAGE)?;
    require_repo(root)?;

    let mut report = Report::new("commit", root);
    report.message = Some(message.clone());
    report.branch = branch(root)?;
    let mut steps = Vec::new();
    add_and_commit(root, &message, &mut steps)?;
    report.steps = steps;
    report.summarize();
    Ok(report)
}

fn run_subrepos(root: &Path, args: &MessageArgs) -> Result<Report, FcmdError> {
    let message = resolve_message(args, INIT_MESSAGE)?;
    let mut report = Report::new("subrepos", root);
    report.message = Some(message.clone());

    let entries = std::fs::read_dir(root)
        .map_err(|err| FcmdError::failure(format!("无法读取 {}：{err}", root.display())))?;
    let mut dirs = Vec::new();
    for entry in entries {
        let entry = entry
            .map_err(|err| FcmdError::failure(format!("无法读取 {}：{err}", root.display())))?;
        let path = entry.path();
        if path.is_dir() {
            dirs.push(path);
        }
    }
    dirs.sort();

    let mut repos = Vec::new();
    for dir in dirs {
        let name = dir
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        if name.starts_with('.') {
            continue;
        }
        if dir.join(".git").exists() {
            repos.push(RepoResult {
                path: name,
                status: Outcome::Skipped,
                detail: "已是 Git 仓库".to_string(),
            });
            continue;
        }
        match init_subrepo(&dir, &message) {
            Ok((status, detail)) => repos.push(RepoResult {
                path: name,
                status,
                detail,
            }),
            Err(err) => repos.push(RepoResult {
                path: name,
                status: Outcome::Failed,
                detail: err.to_string(),
            }),
        }
    }

    if repos.is_empty() {
        report
            .steps
            .push(Step::skipped("subrepos", "当前目录下没有可初始化的子目录"));
    } else {
        report.repos = repos;
    }
    report.summarize();
    Ok(report)
}

fn run_clean(root: &Path, args: &CleanArgs) -> Result<Report, FcmdError> {
    let repo = require_repo(root)?;
    let mut report = Report::new("clean", root);
    report.branch = branch(root)?;
    report.dry_run = args.dry_run.then_some(true);

    let self_exe = self_exe_pattern(&repo);
    let output = run_git(
        root,
        clean_args(args.all, args.dry_run, self_exe.as_deref()),
    )?;
    if !output.success() {
        return Err(git_failure("git clean", &output));
    }
    let removed = lines(&output.stdout).len();
    report.removed = Some(removed);

    let status = run_git(root, ["status", "--porcelain"])?;
    if !status.success() {
        return Err(git_failure("git status", &status));
    }
    let changes = lines(&status.stdout);

    report.steps = vec![
        Step::ok(
            "clean",
            if removed == 0 {
                "没有未跟踪文件".to_string()
            } else if args.dry_run {
                format!("将删除 {removed} 个未跟踪路径")
            } else {
                format!("删除 {removed} 个未跟踪路径")
            },
        ),
        Step::ok(
            "status",
            if changes.is_empty() {
                "工作区干净".to_string()
            } else if args.dry_run {
                // 预览下 changes 是当前状态，包含还没删的未跟踪路径。
                format!("当前 {} 项更改", changes.len())
            } else {
                format!("剩余 {} 项更改", changes.len())
            },
        ),
    ];
    report.changes = changes;
    report.summarize();
    Ok(report)
}

/// `git clean` 的参数：预览用 git 自带的 `-n`，排除列表与执行路径同源，
/// 否则「预览保留 .venv、执行却删掉」这种偏差没人挡得住。
fn clean_args(all: bool, dry_run: bool, self_exe: Option<&str>) -> Vec<String> {
    let mut args = vec![
        "clean".to_string(),
        if dry_run { "-ndx" } else { "-xfd" }.to_string(),
    ];
    if all {
        args.push(".".to_string());
    } else {
        for name in CLEAN_EXCLUDES
            .iter()
            .copied()
            .chain(SELF_ARTIFACTS.iter().copied())
            .chain(self_exe)
        {
            args.push("-e".to_string());
            args.push(name.to_string());
        }
    }
    args
}

/// 正在执行的二进制相对仓库根的路径，用作 `-e` 的排除项：`-x` 会把 ignored 的
/// `target/` 一起清，而运行中的 exe 自己删不掉（Windows 上 `DeleteFileW` 直接失败），
/// 整条 `clean` 就会以 1 退出。exe 不在仓库内（全局安装、`CARGO_TARGET_DIR` 指向仓库外）
/// 或拿不到路径时返回 `None`，不产生排除项。
fn self_exe_pattern(repo: &Path) -> Option<String> {
    relative_pattern(repo, &std::env::current_exe().ok()?)
}

/// 把 `path` 写成仓库根下的 gitignore 风格路径。`-e` 的匹配以仓库根为锚点
/// （`sub/` 下执行 `clean` 时 `target/x` 也指仓库根的同名路径），所以必须相对仓库根；
/// 反斜杠在 gitignore 里是转义符，分隔符统一成 `/`。
fn relative_pattern(repo: &Path, path: &Path) -> Option<String> {
    let repo = repo.canonicalize().ok()?;
    let path = path.canonicalize().ok()?;
    let rel = path.strip_prefix(&repo).ok()?;
    let parts: Vec<String> = rel
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// `push` 把当前分支与全部 tags 推到每个已配置的远端：仓库可能同时挂着 cnb、github
/// 等多个远端，而 `git push` 默认只去一个。某个远端失败不拦其余远端，结束后把失败汇总成错误。
fn run_push(root: &Path) -> Result<Report, FcmdError> {
    require_repo(root)?;
    let mut report = Report::new("push", root);
    report.branch = branch(root)?;

    let remotes = remotes(root)?;
    if remotes.is_empty() {
        return Err(FcmdError::failure(
            "git push 失败：没有配置远端（先运行 `git remote add <name> <url>`）",
        ));
    }

    for remote in remotes {
        // `HEAD` 按当前分支名推送，新远端不必先配 upstream；`--tags` 带上全部 tag。
        let output = run_git(root, ["push", remote.as_str(), "HEAD", "--tags"])?;
        let name = format!("push {remote}");
        if output.success() {
            let detail = last_line(&output.stderr)
                .or_else(|| last_line(&output.stdout))
                .unwrap_or_else(|| format!("已推送到 {remote}"));
            report.steps.push(Step::ok(name, detail));
        } else {
            report
                .steps
                .push(Step::failed(name, remote_failure_detail(&output)));
        }
    }
    report.summarize();
    Ok(report)
}

fn remotes(root: &Path) -> Result<Vec<String>, FcmdError> {
    let output = run_git(root, ["remote"])?;
    if !output.success() {
        return Err(git_failure("git remote", &output));
    }
    // `git remote` 本身按名字排序；这里再排一次，JSON 步骤顺序不依赖 git 版本。
    let mut names = lines(&output.stdout);
    names.sort();
    names.dedup();
    Ok(names)
}

fn remote_failure_detail(output: &ProcessOutput) -> String {
    if output.timed_out {
        return format!(
            "超过 {} 秒未完成，已终止（检查网络或凭据提示）",
            fcmd_core::process::DEFAULT_TIMEOUT.as_secs()
        );
    }
    failure_detail(output).unwrap_or_else(|| format!("退出码 {}", output.code.unwrap_or(-1)))
}

fn run_remote(root: &Path, action: &'static str) -> Result<Report, FcmdError> {
    require_repo(root)?;
    let mut report = Report::new(action, root);
    report.branch = branch(root)?;

    let output = run_git(root, [action])?;
    if !output.success() {
        return Err(git_failure(&format!("git {action}"), &output));
    }

    let detail = last_line(&output.stderr)
        .or_else(|| last_line(&output.stdout))
        .unwrap_or_else(|| format!("git {action} 完成"));
    report.steps.push(Step::ok(action, detail));
    report.summarize();
    Ok(report)
}

fn resolve_message(args: &MessageArgs, default: &str) -> Result<String, FcmdError> {
    let text = args.message.as_deref().unwrap_or(default).trim();
    if text.is_empty() {
        return Err(FcmdError::data("提交信息不能为空"));
    }
    Ok(text.to_string())
}

fn add_and_commit(root: &Path, message: &str, steps: &mut Vec<Step>) -> Result<(), FcmdError> {
    let output = run_git(root, ADD_ARGS)?;
    if !output.success() {
        return Err(git_failure("git add", &output));
    }

    let staged = staged_count(root)?;
    steps.push(Step::ok(
        "add",
        if staged == 0 {
            "没有可暂存的更改".to_string()
        } else {
            format!("已暂存 {staged} 个文件")
        },
    ));

    if staged == 0 {
        steps.push(Step::skipped("commit", "没有需要提交的更改"));
        return Ok(());
    }

    let output = run_git(root, ["commit", "-m", message])?;
    if !output.success() {
        return Err(git_failure("git commit", &output));
    }
    steps.push(Step::ok("commit", commit_detail(&output)));
    Ok(())
}

fn init_subrepo(dir: &Path, message: &str) -> Result<(Outcome, String), FcmdError> {
    let output = run_git(dir, ["init"])?;
    if !output.success() {
        return Err(git_failure("git init", &output));
    }

    let output = run_git(dir, ADD_ARGS)?;
    if !output.success() {
        return Err(git_failure("git add", &output));
    }

    if staged_count(dir)? == 0 {
        return Ok((Outcome::Skipped, "已初始化（无更改可提交）".to_string()));
    }

    let output = run_git(dir, ["commit", "-m", message])?;
    if !output.success() {
        return Err(git_failure("git commit", &output));
    }
    Ok((Outcome::Ok, "已初始化并提交".to_string()))
}

fn require_repo(root: &Path) -> Result<PathBuf, FcmdError> {
    repo_root(root)?.ok_or_else(|| {
        FcmdError::precondition(format!(
            "{} 不是 Git 仓库；先运行 `fcmd git init`",
            root.display()
        ))
    })
}

fn repo_root(root: &Path) -> Result<Option<PathBuf>, FcmdError> {
    let output = run_git(root, ["rev-parse", "--show-toplevel"])?;
    if !output.success() {
        return Ok(None);
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    Ok((!text.is_empty()).then(|| PathBuf::from(text)))
}

fn branch(root: &Path) -> Result<Option<String>, FcmdError> {
    let output = run_git(root, ["symbolic-ref", "--short", "HEAD"])?;
    if !output.success() {
        return Ok(None);
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    Ok((!text.is_empty()).then_some(text))
}

fn staged_count(root: &Path) -> Result<usize, FcmdError> {
    let output = run_git(root, ["status", "--porcelain"])?;
    if !output.success() {
        return Err(git_failure("git status", &output));
    }
    Ok(lines(&output.stdout)
        .iter()
        .filter(|line| !line.starts_with("??"))
        .count())
}

fn commit_detail(output: &ProcessOutput) -> String {
    lines(&output.stdout)
        .into_iter()
        .next()
        .unwrap_or_else(|| "已提交".to_string())
}

fn render(printer: &Printer, report: &Report) {
    let mut header = format!("{} · {}", report.action, report.root);
    if let Some(branch) = &report.branch {
        header.push_str(&format!("（{branch}）"));
    }
    printer.line(header);

    for step in &report.steps {
        render_item(printer, &step.name, step.status, &step.detail);
    }
    for repo in &report.repos {
        render_item(printer, &repo.path, repo.status, &repo.detail);
    }
    for change in &report.changes {
        printer.line(format!("  {change}"));
    }
    if !report.repos.is_empty() {
        printer.line(format!(
            "共 {} 个：完成 {}，跳过 {}，失败 {}",
            report.repos.len(),
            report.summary.ok,
            report.summary.skipped,
            report.summary.failed
        ));
    }
}

fn render_item(printer: &Printer, name: &str, status: Outcome, detail: &str) {
    match status {
        Outcome::Ok => printer.ok(format!("{name}：{detail}")),
        Outcome::Skipped => printer.line(format!(
            "{} {name}：{detail}",
            printer.paint(Style::MUTED, "·")
        )),
        Outcome::Failed => printer.fail(format!("{name}：{detail}")),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Ok,
    Skipped,
    Failed,
}

#[derive(Debug, Serialize)]
struct Step {
    name: String,
    status: Outcome,
    detail: String,
}

impl Step {
    fn ok(name: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            status: Outcome::Ok,
            detail: detail.into(),
        }
    }

    fn skipped(name: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            status: Outcome::Skipped,
            detail: detail.into(),
        }
    }

    fn failed(name: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            status: Outcome::Failed,
            detail: detail.into(),
        }
    }
}

#[derive(Debug, Serialize)]
struct RepoResult {
    path: String,
    status: Outcome,
    detail: String,
}

#[derive(Debug, Default, Serialize)]
struct Summary {
    ok: usize,
    skipped: usize,
    failed: usize,
}

impl Summary {
    fn count(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Ok => self.ok += 1,
            Outcome::Skipped => self.skipped += 1,
            Outcome::Failed => self.failed += 1,
        }
    }
}

#[derive(Debug, Serialize)]
struct Report {
    action: &'static str,
    root: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
    /// 只在 `git clean --dry-run` 时出现，避免非预览的输出多一个字段。
    #[serde(skip_serializing_if = "Option::is_none")]
    dry_run: Option<bool>,
    /// `clean` 的删除路径数；`--dry-run` 下是「将删除」的数量。
    #[serde(skip_serializing_if = "Option::is_none")]
    removed: Option<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    steps: Vec<Step>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    repos: Vec<RepoResult>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    changes: Vec<String>,
    summary: Summary,
}

impl Report {
    fn new(action: &'static str, root: &Path) -> Self {
        Self {
            action,
            root: machine_path(root),
            branch: None,
            message: None,
            dry_run: None,
            removed: None,
            steps: Vec::new(),
            repos: Vec::new(),
            changes: Vec::new(),
            summary: Summary::default(),
        }
    }

    fn summarize(&mut self) {
        let mut summary = Summary::default();
        if self.repos.is_empty() {
            for step in &self.steps {
                summary.count(step.status);
            }
        } else {
            for repo in &self.repos {
                summary.count(repo.status);
            }
        }
        self.summary = summary;
    }

    fn into_error(self) -> FcmdError {
        if !self.repos.is_empty() {
            let failed: Vec<&RepoResult> = self
                .repos
                .iter()
                .filter(|repo| repo.status == Outcome::Failed)
                .collect();
            return FcmdError::failure_with_details(
                format!("{} 个子目录初始化失败", failed.len()),
                serde_json::json!(failed),
            );
        }
        let failed: Vec<String> = self
            .steps
            .iter()
            .filter(|step| step.status == Outcome::Failed)
            .map(|step| format!("{} 失败：{}", step.name, step.detail))
            .collect();
        let message = if failed.is_empty() {
            "git 操作失败".to_string()
        } else {
            failed.join("；")
        };
        FcmdError::failure(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SEQ: AtomicUsize = AtomicUsize::new(0);

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "fcmd-git-{}-{}-{name}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("建临时目录");
        dir
    }

    fn init_repo(dir: &Path) {
        assert!(run_git(dir, ["init"]).unwrap().success());
        // 固定分支名，避免 CI 与本地 `init.defaultBranch` 不同导致 push/pull 对不上。
        assert!(
            run_git(dir, ["symbolic-ref", "HEAD", "refs/heads/main"])
                .unwrap()
                .success()
        );
        for (key, value) in [
            ("user.name", "fcmd-test"),
            ("user.email", "fcmd-test@example.invalid"),
        ] {
            assert!(run_git(dir, ["config", key, value]).unwrap().success());
        }
    }

    fn write(dir: &Path, name: &str, text: &str) {
        std::fs::write(dir.join(name), text).expect("写测试文件");
    }

    fn bare_remote(name: &str) -> PathBuf {
        let bare = temp(name);
        assert!(run_git(&bare, ["init", "--bare"]).unwrap().success());
        // bare 的 HEAD 也要固定：clone 会照着它的默认分支检出，不固定就跟
        // `init.defaultBranch` 走（老版本 git 是 master），与推上来的 main 对不上。
        assert!(
            run_git(&bare, ["symbolic-ref", "HEAD", "refs/heads/main"])
                .unwrap()
                .success()
        );
        bare
    }

    fn message(text: &str) -> MessageArgs {
        MessageArgs {
            message: Some(text.to_string()),
        }
    }

    #[test]
    fn init_on_existing_repo_skips_init_and_commits() {
        let dir = temp("init-existing");
        init_repo(&dir);
        write(&dir, "a.txt", "a");

        let report = execute(&dir, &GitCommand::Init(message("first"))).unwrap();
        assert_eq!(report.action, "init");
        assert_eq!(report.steps[0].status, Outcome::Skipped);
        assert_eq!(report.steps[1].status, Outcome::Ok);
        assert_eq!(report.steps[2].status, Outcome::Ok);
        assert_eq!(report.summary.ok, 2);
        assert_eq!(report.summary.skipped, 1);

        let log = run_git(&dir, ["log", "--oneline"]).unwrap();
        assert!(log.success());
        assert_eq!(lines(&log.stdout).len(), 1);
    }

    #[test]
    fn commit_requires_repo() {
        let dir = temp("no-repo");
        let err = execute(&dir, &GitCommand::Commit(message("x"))).unwrap_err();
        assert_eq!(err.kind(), "precondition");
        assert!(err.to_string().contains("git init"));
    }

    #[test]
    fn commit_skips_when_nothing_staged() {
        let dir = temp("clean-tree");
        init_repo(&dir);
        write(&dir, "a.txt", "a");
        assert!(execute(&dir, &GitCommand::Commit(message("one"))).is_ok());

        let report = execute(&dir, &GitCommand::Commit(message("two"))).unwrap();
        assert_eq!(report.steps[1].status, Outcome::Skipped);
        assert_eq!(report.summary.skipped, 1);
    }

    #[test]
    fn add_excludes_office_temp_files() {
        let dir = temp("temp-files");
        init_repo(&dir);
        write(&dir, "keep.txt", "keep");
        write(&dir, "~$report.docx", "lock");
        write(&dir, ".~lock.report.docx#", "lock");
        write(&dir, "draft.tmp", "tmp");

        execute(&dir, &GitCommand::Commit(message("one"))).unwrap();
        let listed = run_git(&dir, ["ls-files"]).unwrap();
        let files = lines(&listed.stdout);
        assert!(files.iter().any(|file| file == "keep.txt"));
        assert!(files.iter().all(|file| !file.contains("~$")));
        assert!(files.iter().all(|file| !file.ends_with(".tmp")));
        assert!(files.iter().all(|file| !file.starts_with(".~lock.")));
        assert!(dir.join("~$report.docx").exists(), "排除不等于删除");
    }

    #[test]
    fn clean_keeps_cache_dirs_unless_all() {
        let dir = temp("clean");
        init_repo(&dir);
        write(&dir, "tracked.txt", "x");
        assert!(execute(&dir, &GitCommand::Commit(message("one"))).is_ok());

        std::fs::create_dir_all(dir.join(".venv")).unwrap();
        write(&dir.join(".venv"), "keep.txt", "x");
        write(&dir, "debris.txt", "x");

        let report = execute(
            &dir,
            &GitCommand::Clean(CleanArgs {
                all: false,
                dry_run: false,
            }),
        )
        .unwrap();
        assert!(!dir.join("debris.txt").exists());
        assert!(dir.join(".venv/keep.txt").exists());
        assert!(report.changes.iter().any(|line| line.contains(".venv")));

        execute(
            &dir,
            &GitCommand::Clean(CleanArgs {
                all: true,
                dry_run: false,
            }),
        )
        .unwrap();
        assert!(!dir.join(".venv").exists());
    }

    #[test]
    fn clean_keeps_self_extension_unless_all() {
        let dir = temp("clean-self");
        init_repo(&dir);
        std::fs::create_dir_all(dir.join("python/fcmd")).expect("建扩展目录");
        write(&dir, "python/fcmd/_fcmd.pyd", "x");
        write(&dir, "debris.txt", "x");

        execute(
            &dir,
            &GitCommand::Clean(CleanArgs {
                all: false,
                dry_run: false,
            }),
        )
        .unwrap();
        assert!(
            dir.join("python/fcmd/_fcmd.pyd").exists(),
            "默认不删正在运行的 fcmd 扩展"
        );
        assert!(!dir.join("debris.txt").exists(), "其余未跟踪文件照删");

        execute(
            &dir,
            &GitCommand::Clean(CleanArgs {
                all: true,
                dry_run: false,
            }),
        )
        .unwrap();
        assert!(
            !dir.join("python/fcmd/_fcmd.pyd").exists(),
            "--all 才清自身扩展"
        );
    }

    #[test]
    fn clean_args_preview_mirrors_execute() {
        let exe = Some("target/debug/fcmd.exe");
        let execute_args = clean_args(false, false, exe);
        assert_eq!(execute_args[0], "clean");
        assert_eq!(execute_args[1], "-xfd");
        let preview_args = clean_args(false, true, exe);
        assert_eq!(preview_args[1], "-ndx");
        assert_eq!(
            preview_args[2..],
            execute_args[2..],
            "预览与执行的排除列表必须逐项一致"
        );
        assert!(preview_args.windows(2).any(|pair| pair == ["-e", ".venv"]));
        for artifact in SELF_ARTIFACTS {
            assert!(
                preview_args.windows(2).any(|pair| pair == ["-e", artifact]),
                "排除列表要含 fcmd 自己的扩展 {artifact}：{preview_args:?}"
            );
        }
        assert!(
            preview_args
                .windows(2)
                .any(|pair| pair == ["-e", "target/debug/fcmd.exe"]),
            "排除列表要含正在执行的二进制：{preview_args:?}"
        );

        let all_args = clean_args(true, true, exe);
        assert_eq!(all_args, ["clean", "-ndx", "."], "--all 时不带排除列表");
    }

    #[test]
    fn clean_keeps_running_exe_pattern() {
        let dir = temp("clean-exe");
        init_repo(&dir);
        std::fs::create_dir_all(dir.join("target/debug")).expect("建 target 目录");
        write(&dir, "target/debug/fcmd.exe", "x");
        write(&dir, "debris.txt", "x");

        let output = run_git(
            &dir,
            clean_args(false, false, Some("target/debug/fcmd.exe")),
        )
        .unwrap();
        assert!(output.success());
        assert!(
            dir.join("target/debug/fcmd.exe").exists(),
            "排除项命中的二进制不删"
        );
        assert!(!dir.join("debris.txt").exists(), "其余未跟踪文件照删");
    }

    #[test]
    fn relative_pattern_is_repo_rooted() {
        let dir = temp("clean-pattern");
        init_repo(&dir);
        std::fs::create_dir_all(dir.join("target/debug")).expect("建 target 目录");
        write(&dir, "target/debug/fcmd.exe", "x");

        assert_eq!(
            relative_pattern(&dir, &dir.join("target/debug/fcmd.exe")),
            Some("target/debug/fcmd.exe".to_string()),
            "相对仓库根、分隔符统一成 /"
        );
        let outside = std::env::temp_dir();
        assert_eq!(
            relative_pattern(&dir, &outside),
            None,
            "仓库外的路径不产生排除项"
        );
    }

    #[test]
    fn clean_dry_run_lists_but_keeps_untracked() {
        let dir = temp("clean-preview");
        init_repo(&dir);
        write(&dir, "tracked.txt", "x");
        assert!(execute(&dir, &GitCommand::Commit(message("one"))).is_ok());
        write(&dir, "debris.txt", "x");

        let report = execute(
            &dir,
            &GitCommand::Clean(CleanArgs {
                all: false,
                dry_run: true,
            }),
        )
        .unwrap();
        assert_eq!(report.dry_run, Some(true));
        assert_eq!(report.removed, Some(1));
        assert!(dir.join("debris.txt").exists(), "预览不得删除文件");
        assert!(report.steps[0].detail.contains("将删除 1 个"));
        assert!(
            report
                .changes
                .iter()
                .any(|line| line.contains("debris.txt")),
            "预览要把将删除的路径给出来：{:?}",
            report.changes
        );
    }

    #[test]
    fn subrepos_skips_existing_repositories() {
        let dir = temp("subrepos");
        std::fs::create_dir_all(dir.join("one")).unwrap();
        std::fs::create_dir_all(dir.join("two")).unwrap();
        std::fs::create_dir_all(dir.join(".hidden")).unwrap();
        std::fs::create_dir_all(dir.join("three")).unwrap();
        init_repo(&dir.join("one"));
        init_repo(&dir.join("three"));

        let report = execute(&dir, &GitCommand::Subrepos(message("init"))).unwrap();
        let names: Vec<&str> = report.repos.iter().map(|repo| repo.path.as_str()).collect();
        // 隐藏目录不进列表；已初始化的子目录标 skipped，不重复 init。
        assert_eq!(names, ["one", "three", "two"]);
        assert!(report.repos.iter().all(|repo| repo.status != Outcome::Ok));
        assert_eq!(report.summary.skipped, 3);
        assert_eq!(report.summary.failed, 0);
        assert!(dir.join("two/.git").exists(), "未初始化的子目录应被初始化");
    }

    #[test]
    fn report_into_error_carries_failed_repos() {
        let mut report = Report::new("subrepos", Path::new("."));
        report.repos = vec![RepoResult {
            path: "alpha".to_string(),
            status: Outcome::Failed,
            detail: "git commit 失败：fatal: empty ident".to_string(),
        }];
        report.summarize();

        let err = report.into_error();
        assert_eq!(err.kind(), "failure");
        assert_eq!(err.exit_code(), fcmd_core::ExitCode::Failure);
        let details = err.details().expect("失败要带明细");
        assert_eq!(details[0]["path"], "alpha");
        assert_eq!(details[0]["status"], "failed");
    }

    #[test]
    fn push_without_remote_fails_with_clear_message() {
        let dir = temp("push-no-remote");
        init_repo(&dir);
        write(&dir, "a.txt", "a");
        execute(&dir, &GitCommand::Commit(message("one"))).unwrap();

        let err = execute(&dir, &GitCommand::Push).unwrap_err();
        assert_eq!(err.kind(), "failure");
        assert!(
            err.to_string().contains("没有配置远端"),
            "没有远端时应直接说明：{err}"
        );
    }

    #[test]
    fn push_and_pull_work_with_local_bare_remote() {
        let bare = bare_remote("bare");

        let src = temp("push-src");
        init_repo(&src);
        write(&src, "a.txt", "1");
        execute(&src, &GitCommand::Commit(message("one"))).unwrap();
        assert!(
            run_git(&src, ["remote", "add", "origin", bare.to_str().unwrap()])
                .unwrap()
                .success()
        );

        // 不配 push.default / upstream：push 用 HEAD 按当前分支名推到远端。
        let pushed = execute(&src, &GitCommand::Push).unwrap();
        assert_eq!(pushed.steps[0].status, Outcome::Ok);

        let clone = temp("clone").join("dst");
        let output = Command::new("git")
            .args(["clone"])
            .arg(&bare)
            .arg(&clone)
            .output()
            .expect("执行 git clone");
        assert!(output.status.success(), "git clone 失败");

        write(&src, "b.txt", "2");
        execute(&src, &GitCommand::Commit(message("two"))).unwrap();
        execute(&src, &GitCommand::Push).unwrap();

        let pulled = execute(&clone, &GitCommand::Pull).unwrap();
        assert_eq!(pulled.steps[0].status, Outcome::Ok);
        assert!(clone.join("b.txt").exists());
    }

    #[test]
    fn push_reaches_all_remotes_and_pushes_tags() {
        let first = bare_remote("push-all-first");
        let second = bare_remote("push-all-second");

        let src = temp("push-all-src");
        init_repo(&src);
        write(&src, "a.txt", "1");
        execute(&src, &GitCommand::Commit(message("one"))).unwrap();
        assert!(run_git(&src, ["tag", "v1.0.0"]).unwrap().success());

        // 反序添加远端，结果按名字排序；都不配 upstream / push.default。
        for (name, bare) in [("zeta", &second), ("alpha", &first)] {
            assert!(
                run_git(&src, ["remote", "add", name, bare.to_str().unwrap()])
                    .unwrap()
                    .success()
            );
        }

        let report = execute(&src, &GitCommand::Push).unwrap();
        let names: Vec<&str> = report.steps.iter().map(|step| step.name.as_str()).collect();
        assert_eq!(names, ["push alpha", "push zeta"]);
        assert!(report.steps.iter().all(|step| step.status == Outcome::Ok));
        assert_eq!(report.summary.ok, 2);
        assert_eq!(report.summary.failed, 0);

        for bare in [&first, &second] {
            let refs =
                run_git(&src, ["ls-remote", "--heads", "--tags", bare.to_str().unwrap()]).unwrap();
            let text = String::from_utf8_lossy(&refs.stdout);
            assert!(
                text.lines().any(|line| line.ends_with("\trefs/heads/main")),
                "{} 应收到 main：{text}",
                bare.display()
            );
            assert!(
                text.lines().any(|line| line.ends_with("\trefs/tags/v1.0.0")),
                "{} 应收到 tag：{text}",
                bare.display()
            );
        }
    }

    #[test]
    fn push_continues_after_remote_failure() {
        let good = bare_remote("push-partial-good");
        let src = temp("push-partial-src");
        init_repo(&src);
        write(&src, "a.txt", "1");
        execute(&src, &GitCommand::Commit(message("one"))).unwrap();

        let missing = temp("push-partial-missing").join("nope.git");
        assert!(
            run_git(&src, ["remote", "add", "broken", missing.to_str().unwrap()])
                .unwrap()
                .success()
        );
        assert!(
            run_git(&src, ["remote", "add", "good", good.to_str().unwrap()])
                .unwrap()
                .success()
        );

        let report = execute(&src, &GitCommand::Push).unwrap();
        assert_eq!(report.summary.ok, 1);
        assert_eq!(report.summary.failed, 1);
        assert_eq!(report.steps[0].name, "push broken");
        assert_eq!(report.steps[0].status, Outcome::Failed);
        assert_eq!(report.steps[1].name, "push good");
        assert_eq!(report.steps[1].status, Outcome::Ok);

        let refs = run_git(&src, ["ls-remote", "--heads", good.to_str().unwrap()]).unwrap();
        assert!(
            String::from_utf8_lossy(&refs.stdout).contains("refs/heads/main"),
            "失败远端不能拦住其余远端"
        );

        let err = report.into_error();
        assert_eq!(err.kind(), "failure");
        assert!(err.to_string().contains("push broken 失败："), "{err}");
    }
}
