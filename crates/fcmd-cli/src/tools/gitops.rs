//! git 进程调用与失败信息抽取：`git` / `release` / `toolchain` 共用的一份实现。
//!
//! 这里只封装「在指定目录跑 git + 包装错误」，不包含具体业务子命令；
//! 各工具仍保留自己的参数与错误文案上下文。

use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;

use fcmd_core::FcmdError;
use fcmd_core::process::{self, ProcessOutput};

/// 在 `root` 下执行 git；无法启动时归为前置条件（退出 3）。
pub(crate) fn run_git<I, S>(root: &Path, args: I) -> Result<ProcessOutput, FcmdError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut command = Command::new("git");
    command.current_dir(root).args(args);
    process::output(&mut command).map_err(|err| {
        FcmdError::precondition(format!("无法执行 git：{err}（先装 Git 并放进 PATH）"))
    })
}

/// git 失败时的一行摘要：取 stderr 首行；为空时退回退出码。
pub(crate) fn output_summary(output: &ProcessOutput) -> String {
    let text = String::from_utf8_lossy(&output.stderr);
    let line = text.lines().next().unwrap_or("").trim();
    if line.is_empty() {
        format!("退出码 {}", output.code.unwrap_or(-1))
    } else {
        line.to_string()
    }
}

/// 把失败的 git 输出包装成运行失败；超时给专门说明。
#[cfg(feature = "tool-git")]
pub(crate) fn git_failure(label: &str, output: &ProcessOutput) -> FcmdError {
    if output.timed_out {
        return FcmdError::failure(format!(
            "{label} 失败：超过 {} 秒未完成，已终止（检查网络或凭据提示）",
            fcmd_core::process::DEFAULT_TIMEOUT.as_secs()
        ));
    }
    let detail =
        failure_detail(output).unwrap_or_else(|| format!("退出码 {}", output.code.unwrap_or(-1)));
    FcmdError::failure(format!("{label} 失败：{detail}"))
}

/// 优先取 git 的 `fatal:` / `error:` 行：`push` 把用法提示放在最后一行，
/// 直接取末行会得到 `git push <name>` 这种没用的信息。
#[cfg(feature = "tool-git")]
pub(crate) fn failure_detail(output: &ProcessOutput) -> Option<String> {
    let stderr = lines(&output.stderr);
    stderr
        .iter()
        .find(|line| line.starts_with("fatal:") || line.starts_with("error:"))
        .cloned()
        .or_else(|| stderr.first().cloned())
        .or_else(|| last_line(&output.stdout))
}

/// 非空输出行（已去掉行尾空白）。
#[cfg(feature = "tool-git")]
pub(crate) fn lines(bytes: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(bytes)
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.trim().is_empty())
        .map(str::to_string)
        .collect()
}

#[cfg(feature = "tool-git")]
pub(crate) fn last_line(bytes: &[u8]) -> Option<String> {
    lines(bytes).into_iter().next_back()
}
