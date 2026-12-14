//! 退出码是 CLI 的 ABI。脚本与 agent 靠它判断结果，不靠解析文案。
//!
//! 口径见 `docs/specs/0001-cli-contract.md`：改动这张表属于对外契约变更（H6）。

use serde::Serialize;

/// 进程退出码。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExitCode {
    /// 成功。
    Ok = 0,
    /// 可预期的运行失败（文件读不了、哈希算不出来……）。
    Failure = 1,
    /// 用法错误：clap 负责，错误已打到 stderr。
    Usage = 2,
    /// 前置条件不满足：缺工具、目录不可写。
    Precondition = 3,
    /// 输入数据不合法：格式、编码、范围。
    Data = 4,
    /// 内部缺陷：panic 兜底或不可达分支。
    Internal = 70,
}

impl ExitCode {
    pub fn as_i32(self) -> i32 {
        self as i32
    }
}

/// 工具返回的错误。分类决定退出码与 `--json` 里的 `error.kind`。
#[derive(Debug, thiserror::Error)]
pub enum FcmdError {
    #[error("{0}")]
    Failure(String),
    #[error("{0}")]
    Precondition(String),
    #[error("{0}")]
    Data(String),
    #[error("{0}")]
    Internal(String),
}

impl FcmdError {
    pub fn failure(message: impl Into<String>) -> Self {
        Self::Failure(message.into())
    }

    pub fn precondition(message: impl Into<String>) -> Self {
        Self::Precondition(message.into())
    }

    pub fn data(message: impl Into<String>) -> Self {
        Self::Data(message.into())
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::Internal(message.into())
    }

    pub fn exit_code(&self) -> ExitCode {
        match self {
            Self::Failure(_) => ExitCode::Failure,
            Self::Precondition(_) => ExitCode::Precondition,
            Self::Data(_) => ExitCode::Data,
            Self::Internal(_) => ExitCode::Internal,
        }
    }

    /// `--json` 与日志里使用的稳定标识，不随文案变化。
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Failure(_) => "failure",
            Self::Precondition(_) => "precondition",
            Self::Data(_) => "data",
            Self::Internal(_) => "internal",
        }
    }
}

/// 工具的统一返回类型。
pub type ToolResult = Result<(), FcmdError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_are_stable() {
        assert_eq!(ExitCode::Ok.as_i32(), 0);
        assert_eq!(ExitCode::Failure.as_i32(), 1);
        assert_eq!(ExitCode::Usage.as_i32(), 2);
        assert_eq!(ExitCode::Precondition.as_i32(), 3);
        assert_eq!(ExitCode::Data.as_i32(), 4);
        assert_eq!(ExitCode::Internal.as_i32(), 70);
    }

    #[test]
    fn error_kind_matches_exit_code() {
        let err = FcmdError::precondition("缺少 bwrap");
        assert_eq!(err.kind(), "precondition");
        assert_eq!(err.exit_code(), ExitCode::Precondition);
    }
}
