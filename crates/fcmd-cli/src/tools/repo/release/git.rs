//! 发版相关的 git 状态查询与提交 / 打 tag / 推送。

use super::*;

/// 未指定 `--remote` 时的默认远端：`cnb`（本仓库群的主远端）> `origin` > 唯一远端。
pub(super) fn detect_remote(root: &Path) -> Option<String> {
    let output = gitops::run_git(root, ["remote"]).ok()?;
    if !output.success() {
        return None;
    }
    let stdout = decode_output(&output.stdout);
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

pub(super) fn ensure_git_repo(root: &Path) -> Result<(), FcmdError> {
    let output = gitops::run_git(root, ["rev-parse", "--is-inside-work-tree"])?;
    if output.success() && decode_output(&output.stdout).trim() == "true" {
        Ok(())
    } else {
        Err(FcmdError::precondition(format!(
            "{} 不是 git 仓库：发版要提交、打 tag 与推送",
            root.display()
        )))
    }
}

pub(super) fn git_branch(root: &Path) -> Result<String, FcmdError> {
    let symbolic = gitops::run_git(root, ["symbolic-ref", "--short", "HEAD"])?;
    if symbolic.success() {
        return Ok(decode_output(&symbolic.stdout).trim().to_string());
    }
    let detached = gitops::run_git(root, ["rev-parse", "--abbrev-ref", "HEAD"])?;
    if detached.success() {
        return Ok(decode_output(&detached.stdout).trim().to_string());
    }
    Ok(DEFAULT_BRANCH.to_string())
}

pub(super) fn git_dirty(root: &Path) -> Result<usize, FcmdError> {
    let output = gitops::run_git(root, ["status", "--porcelain"])?;
    if !output.success() {
        return Err(FcmdError::precondition(format!(
            "git status 失败：{}",
            gitops::output_summary(&output)
        )));
    }
    Ok(decode_output(&output.stdout)
        .lines()
        .filter(|line| !line.trim().is_empty())
        .count())
}

pub(super) fn tag_exists(root: &Path, tag: &str) -> Result<bool, FcmdError> {
    let output = gitops::run_git(root, ["tag", "-l", tag])?;
    if !output.success() {
        return Err(FcmdError::precondition(format!(
            "git tag -l 失败：{}",
            gitops::output_summary(&output)
        )));
    }
    Ok(decode_output(&output.stdout).trim() == tag)
}

/// tag 是否已经指向当前提交：是的话 `--apply` 重跑可以直接复用，不重复打。
pub(super) fn tag_points_head(root: &Path, tag: &str) -> Result<bool, FcmdError> {
    let tag_commit = gitops::run_git(root, ["rev-list", "-n", "1", tag])?;
    let head = gitops::run_git(root, ["rev-parse", "HEAD"])?;
    if !tag_commit.success() || !head.success() {
        return Ok(false);
    }
    Ok(decode_output(&tag_commit.stdout).trim()
        == decode_output(&head.stdout).trim())
}

pub(super) struct RemoteState {
    pub(super) ahead: u32,
    pub(super) behind: u32,
    pub(super) tag_exists: bool,
}

pub(super) fn remote_snapshot(
    root: &Path,
    remote: &str,
    branch: &str,
    tag: &str,
) -> Result<RemoteState, String> {
    let fetch = gitops::run_git(root, ["fetch", remote, "--tags", "--quiet"])
        .map_err(|err| err.to_string())?;
    if !fetch.success() {
        return Err(format!(
            "无法从 {remote} 拉取：{}（离线时不要用 --apply）",
            gitops::output_summary(&fetch)
        ));
    }

    let upstream = format!("{remote}/{branch}");
    let counts = gitops::run_git(
        root,
        [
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
    let text = decode_output(&counts.stdout);
    let mut parts = text.split_whitespace();
    let ahead = parts
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let behind = parts
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);

    let tags = gitops::run_git(root, ["ls-remote", "--tags", remote, tag])
        .map_err(|err| err.to_string())?;
    if !tags.success() {
        return Err(format!(
            "无法查询 {remote} 的 tag：{}",
            gitops::output_summary(&tags)
        ));
    }
    let wanted = format!("refs/tags/{tag}");
    let remote_tag = decode_output(&tags.stdout)
        .lines()
        .any(|line| line.ends_with(&wanted));
    Ok(RemoteState {
        ahead,
        behind,
        tag_exists: remote_tag,
    })
}

pub(super) fn git_commit(root: &Path, paths: &[String], message: &str) -> Result<bool, FcmdError> {
    let mut args: Vec<&str> = vec!["add", "--"];
    for path in paths {
        args.push(path.as_str());
    }
    let added = gitops::run_git(root, &args)?;
    if !added.success() {
        return Err(FcmdError::failure(format!(
            "git add 失败：{}",
            gitops::output_summary(&added)
        )));
    }
    let staged = gitops::run_git(root, ["diff", "--cached", "--quiet"])?;
    match staged.code {
        Some(0) => return Ok(false),
        Some(1) => {}
        _ => {
            return Err(FcmdError::failure(format!(
                "git diff --cached 失败：{}",
                gitops::output_summary(&staged)
            )));
        }
    }
    let committed = gitops::run_git(root, ["commit", "-m", message])?;
    if !committed.success() {
        return Err(FcmdError::failure(format!(
            "git commit 失败：{}",
            gitops::output_summary(&committed)
        )));
    }
    Ok(true)
}

pub(super) fn git_tag(root: &Path, tag: &str) -> Result<(), FcmdError> {
    let message = format!("release {tag}");
    let output = gitops::run_git(root, ["tag", "-a", tag, "-m", &message])?;
    if !output.success() {
        return Err(FcmdError::failure(format!(
            "git tag 失败：{}",
            gitops::output_summary(&output)
        )));
    }
    Ok(())
}

pub(super) fn git_head_sha(root: &Path) -> Result<String, FcmdError> {
    let output = gitops::run_git(root, ["rev-parse", "HEAD"])?;
    if output.success() {
        Ok(decode_output(&output.stdout).trim().to_string())
    } else {
        Err(FcmdError::failure(format!(
            "git rev-parse HEAD 失败：{}",
            gitops::output_summary(&output)
        )))
    }
}

pub(super) fn git_push_branch(root: &Path, remote: &str, branch: &str) -> Result<(), FcmdError> {
    let output = gitops::run_git(root, ["push", remote, branch])?;
    if !output.success() {
        return Err(FcmdError::failure(format!(
            "git push {remote} {branch} 失败：{}",
            gitops::output_summary(&output)
        )));
    }
    Ok(())
}

pub(super) fn git_push_tag(root: &Path, remote: &str, tag: &str) -> Result<(), FcmdError> {
    let output = gitops::run_git(root, ["push", remote, tag])?;
    if !output.success() {
        return Err(FcmdError::failure(format!(
            "git push {remote} {tag} 失败：{}",
            gitops::output_summary(&output)
        )));
    }
    Ok(())
}

pub(super) fn git_push(
    root: &Path,
    remote: &str,
    branch: &str,
    tag: &str,
) -> Result<(), FcmdError> {
    git_push_branch(root, remote, branch)?;
    git_push_tag(root, remote, tag)
}

pub(super) fn run_command<S: AsRef<str>>(
    root: &Path,
    command: &[S],
) -> Result<ProcessOutput, FcmdError> {
    let Some((program, args)) = command.split_first() else {
        return Err(FcmdError::internal("空的门禁命令"));
    };
    let program = program.as_ref();
    Command::new(program)
        .args(args.iter().map(|arg| -> &str { arg.as_ref() }))
        .current_dir(root)
        .fcmd_output()
        .map_err(|err| FcmdError::precondition(format!("无法执行 {program}：{err}")))
}
