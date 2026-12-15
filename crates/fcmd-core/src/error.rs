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
    /// 检查已执行、结论不通过：不是运行错误，也不是输入不合法（ADR 0018）。
    CheckFailed = 5,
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
    /// 运行失败 + 结构化明细：`--json` 下放进 `error.details`（批量操作部分失败时用）。
    #[error("{message}")]
    FailureDetailed {
        message: String,
        details: serde_json::Value,
    },
    #[error("{0}")]
    Precondition(String),
    /// 前置条件不满足 + 结构化明细：`--json` 下放进 `error.details`（ADR 0016）。
    #[error("{message}")]
    PreconditionDetailed {
        message: String,
        details: serde_json::Value,
    },
    #[error("{0}")]
    Data(String),
    /// 数据错误 + 结构化明细：`--json` 下放进 `error.details`（ADR 0015）。
    #[error("{message}")]
    DataDetailed {
        message: String,
        details: serde_json::Value,
    },
    /// 检查结论不通过：检查确实跑了，只是没通过（ADR 0018）。
    #[error("{0}")]
    CheckFailed(String),
    /// 检查不通过 + 结构化明细：`--json` 下放进 `error.details`（ADR 0018）。
    #[error("{message}")]
    CheckFailedDetailed {
        message: String,
        details: serde_json::Value,
    },
    #[error("{0}")]
    Internal(String),
}

impl FcmdError {
    pub fn failure(message: impl Into<String>) -> Self {
        Self::Failure(message.into())
    }

    /// 与 [`failure`](Self::failure) 同样的分类，但带一份可被程序消费的明细。
    pub fn failure_with_details(message: impl Into<String>, details: serde_json::Value) -> Self {
        Self::FailureDetailed {
            message: message.into(),
            details,
        }
    }

    pub fn precondition(message: impl Into<String>) -> Self {
        Self::Precondition(message.into())
    }

    /// 与 [`precondition`](Self::precondition) 同样的分类，但带一份可被程序消费的明细。
    pub fn precondition_with_details(
        message: impl Into<String>,
        details: serde_json::Value,
    ) -> Self {
        Self::PreconditionDetailed {
            message: message.into(),
            details,
        }
    }

    pub fn data(message: impl Into<String>) -> Self {
        Self::Data(message.into())
    }

    /// 与 [`data`](Self::data) 同样的分类，但带一份可被程序消费的明细。
    pub fn data_with_details(message: impl Into<String>, details: serde_json::Value) -> Self {
        Self::DataDetailed {
            message: message.into(),
            details,
        }
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::Internal(message.into())
    }

    /// 检查跑完了但结论不通过；不是 I/O 失败，也不是输入格式错误。
    pub fn check_failed(message: impl Into<String>) -> Self {
        Self::CheckFailed(message.into())
    }

    /// 与 [`check_failed`](Self::check_failed) 同样的分类，但带一份可被程序消费的明细。
    pub fn check_failed_with_details(
        message: impl Into<String>,
        details: serde_json::Value,
    ) -> Self {
        Self::CheckFailedDetailed {
            message: message.into(),
            details,
        }
    }

    pub fn exit_code(&self) -> ExitCode {
        match self {
            Self::Failure(_) | Self::FailureDetailed { .. } => ExitCode::Failure,
            Self::Precondition(_) | Self::PreconditionDetailed { .. } => ExitCode::Precondition,
            Self::Data(_) | Self::DataDetailed { .. } => ExitCode::Data,
            Self::CheckFailed(_) | Self::CheckFailedDetailed { .. } => ExitCode::CheckFailed,
            Self::Internal(_) => ExitCode::Internal,
        }
    }

    /// `--json` 与日志里使用的稳定标识，不随文案变化。
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Failure(_) | Self::FailureDetailed { .. } => "failure",
            Self::Precondition(_) | Self::PreconditionDetailed { .. } => "precondition",
            Self::Data(_) | Self::DataDetailed { .. } => "data",
            Self::CheckFailed(_) | Self::CheckFailedDetailed { .. } => "check_failed",
            Self::Internal(_) => "internal",
        }
    }

    /// 错误附带的结构化明细；`adr` 与 `release` 会填。
    pub fn details(&self) -> Option<&serde_json::Value> {
        match self {
            Self::DataDetailed { details, .. }
            | Self::PreconditionDetailed { details, .. }
            | Self::FailureDetailed { details, .. }
            | Self::CheckFailedDetailed { details, .. } => Some(details),
            _ => None,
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
        assert_eq!(ExitCode::CheckFailed.as_i32(), 5);
        assert_eq!(ExitCode::Internal.as_i32(), 70);
    }

    #[test]
    fn check_failed_keeps_kind_and_exit_code() {
        let err = FcmdError::check_failed("ADR 校验未通过");
        assert_eq!(err.kind(), "check_failed");
        assert_eq!(err.exit_code(), ExitCode::CheckFailed);
        assert!(err.details().is_none());
        assert_eq!(err.to_string(), "ADR 校验未通过");
    }

    #[test]
    fn detailed_check_failed_keeps_details() {
        let err = FcmdError::check_failed_with_details(
            "ADR 校验未通过",
            serde_json::json!([{"rule": "commit-empty"}]),
        );
        assert_eq!(err.kind(), "check_failed");
        assert_eq!(err.exit_code(), ExitCode::CheckFailed);
        assert_eq!(
            err.details().map(|value| value[0]["rule"].clone()),
            Some(serde_json::json!("commit-empty"))
        );
    }

    #[test]
    fn error_kind_matches_exit_code() {
        let err = FcmdError::precondition("缺少 bwrap");
        assert_eq!(err.kind(), "precondition");
        assert_eq!(err.exit_code(), ExitCode::Precondition);
    }

    #[test]
    fn detailed_data_error_keeps_kind_and_exit_code() {
        let err = FcmdError::data_with_details("校验未通过", serde_json::json!([{"rule": "x"}]));
        assert_eq!(err.kind(), "data");
        assert_eq!(err.exit_code(), ExitCode::Data);
        assert_eq!(err.to_string(), "校验未通过");
        assert_eq!(
            err.details().map(|value| value[0]["rule"].clone()),
            Some(serde_json::json!("x"))
        );
    }

    #[test]
    fn detailed_failure_keeps_kind_and_exit_code() {
        let err = FcmdError::failure_with_details("部分失败", serde_json::json!([{"path": "a"}]));
        assert_eq!(err.kind(), "failure");
        assert_eq!(err.exit_code(), ExitCode::Failure);
        assert_eq!(
            err.details().map(|value| value[0]["path"].clone()),
            Some(serde_json::json!("a"))
        );
    }

    #[test]
    fn detailed_precondition_keeps_kind_and_exit_code() {
        let err = FcmdError::precondition_with_details(
            "预检未通过",
            serde_json::json!([{"check": "tag"}]),
        );
        assert_eq!(err.kind(), "precondition");
        assert_eq!(err.exit_code(), ExitCode::Precondition);
        assert_eq!(
            err.details().map(|value| value[0]["check"].clone()),
            Some(serde_json::json!("tag"))
        );
    }
}
