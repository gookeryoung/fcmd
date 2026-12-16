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

    /// 把进程退出码还原成退出码分类；H6 之外的非零值一律归为 [`ExitCode::Failure`]。
    pub fn from_i32(code: i32) -> Self {
        match code {
            0 => Self::Ok,
            2 => Self::Usage,
            3 => Self::Precondition,
            4 => Self::Data,
            5 => Self::CheckFailed,
            70 => Self::Internal,
            _ => Self::Failure,
        }
    }

    /// 失败上下文里的 `error.kind` 标识；`Ok` 与 `Usage` 归为 `failure`。
    pub fn error_kind(self) -> &'static str {
        match self {
            Self::Precondition => "precondition",
            Self::Data => "data",
            Self::CheckFailed => "check_failed",
            Self::Internal => "internal",
            Self::Ok | Self::Failure | Self::Usage => "failure",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ErrorKind {
    Failure,
    Precondition,
    Data,
    CheckFailed,
    Internal,
}

/// 工具返回的错误。分类决定退出码与 `--json` 里的 `error.kind`。
///
/// 可选字段 `code` / `hint` 见 ADR 0028：未设置时 `--json` 不输出对应键。
#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct FcmdError {
    kind: ErrorKind,
    message: String,
    details: Option<serde_json::Value>,
    code: Option<String>,
    hint: Option<String>,
    /// `cmd run` 进程内转派内层工具失败时，内层已按自己的 `tool` 名输出；
    /// 外层入口只透传退出码，不再二次打印。仅由 CLI 入口识别。
    reported_exit: Option<ExitCode>,
}

impl FcmdError {
    fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            details: None,
            code: None,
            hint: None,
            reported_exit: None,
        }
    }

    /// 附带结构化明细；`cmd` 多步失败等场景由工具填充。
    pub fn with_details(mut self, details: serde_json::Value) -> Self {
        self.details = Some(details);
        self
    }

    pub fn failure(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Failure, message)
    }

    /// 与 [`failure`](Self::failure) 同样的分类，但带一份可被程序消费的明细。
    pub fn failure_with_details(message: impl Into<String>, details: serde_json::Value) -> Self {
        Self::failure(message).with_details(details)
    }

    pub fn precondition(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Precondition, message)
    }

    /// 与 [`precondition`](Self::precondition) 同样的分类，但带一份可被程序消费的明细。
    pub fn precondition_with_details(
        message: impl Into<String>,
        details: serde_json::Value,
    ) -> Self {
        Self::precondition(message).with_details(details)
    }

    pub fn data(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Data, message)
    }

    /// 与 [`data`](Self::data) 同样的分类，但带一份可被程序消费的明细。
    pub fn data_with_details(message: impl Into<String>, details: serde_json::Value) -> Self {
        Self::data(message).with_details(details)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Internal, message)
    }

    /// 按 [`kind`](Self::kind) 的稳定标识构造同等分类的错误（`cmd` 透传步骤失败时用）。
    pub fn from_kind(kind: &str, message: impl Into<String>) -> Self {
        match kind {
            "precondition" => Self::precondition(message),
            "data" => Self::data(message),
            "check_failed" => Self::check_failed(message),
            "internal" => Self::internal(message),
            _ => Self::failure(message),
        }
    }

    /// 检查跑完了但结论不通过；不是 I/O 失败，也不是输入格式错误。
    pub fn check_failed(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::CheckFailed, message)
    }

    /// 与 [`check_failed`](Self::check_failed) 同样的分类，但带一份可被程序消费的明细。
    pub fn check_failed_with_details(
        message: impl Into<String>,
        details: serde_json::Value,
    ) -> Self {
        Self::check_failed(message).with_details(details)
    }

    /// 标注稳定机器码（`<tool>.<reason>`，ADR 0028 D1）。
    pub fn with_code(mut self, code: impl Into<String>) -> Self {
        self.code = Some(code.into());
        self
    }

    /// 标注可执行提示（单句中文，ADR 0028 D2）。
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// 构造「已由内层工具输出、只需透传退出码」的哨兵错误（`cmd run` 转派用）。
    pub fn already_reported(exit_code: ExitCode) -> Self {
        let mut error = Self::new(ErrorKind::Failure, "");
        error.reported_exit = Some(exit_code);
        error
    }

    /// 若错误已由内层工具输出，返回应透传的退出码；普通错误返回 `None`。
    pub fn reported_exit(&self) -> Option<ExitCode> {
        self.reported_exit
    }

    pub fn exit_code(&self) -> ExitCode {
        if let Some(code) = self.reported_exit {
            return code;
        }
        match self.kind {
            ErrorKind::Failure => ExitCode::Failure,
            ErrorKind::Precondition => ExitCode::Precondition,
            ErrorKind::Data => ExitCode::Data,
            ErrorKind::CheckFailed => ExitCode::CheckFailed,
            ErrorKind::Internal => ExitCode::Internal,
        }
    }

    /// `--json` 与日志里使用的稳定标识，不随文案变化。
    pub fn kind(&self) -> &'static str {
        match self.kind {
            ErrorKind::Failure => "failure",
            ErrorKind::Precondition => "precondition",
            ErrorKind::Data => "data",
            ErrorKind::CheckFailed => "check_failed",
            ErrorKind::Internal => "internal",
        }
    }

    /// 可选稳定机器码；未分类的错误返回 `None`。
    pub fn code(&self) -> Option<&str> {
        self.code.as_deref()
    }

    /// 可选可执行提示；未提供时返回 `None`。
    pub fn hint(&self) -> Option<&str> {
        self.hint.as_deref()
    }

    /// 错误附带的结构化明细；`adr` 与 `release` 会填。
    pub fn details(&self) -> Option<&serde_json::Value> {
        self.details.as_ref()
    }

    /// 与 `--json` 信封里 `error` 对象同形的 JSON 值；可选字段缺省时不出现。
    pub fn to_json(&self) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        map.insert("kind".to_string(), serde_json::Value::from(self.kind()));
        map.insert(
            "message".to_string(),
            serde_json::Value::from(self.to_string()),
        );
        if let Some(code) = &self.code {
            map.insert("code".to_string(), serde_json::Value::from(code.as_str()));
        }
        if let Some(hint) = &self.hint {
            map.insert("hint".to_string(), serde_json::Value::from(hint.as_str()));
        }
        if let Some(details) = &self.details {
            map.insert("details".to_string(), details.clone());
        }
        serde_json::Value::Object(map)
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
    fn from_i32_maps_every_exit_code_and_unknown_to_failure() {
        for code in [
            ExitCode::Ok,
            ExitCode::Failure,
            ExitCode::Usage,
            ExitCode::Precondition,
            ExitCode::Data,
            ExitCode::CheckFailed,
            ExitCode::Internal,
        ] {
            assert_eq!(ExitCode::from_i32(code.as_i32()), code);
        }
        assert_eq!(ExitCode::from_i32(1), ExitCode::Failure);
        assert_eq!(ExitCode::from_i32(42), ExitCode::Failure);
        assert_eq!(ExitCode::from_i32(-1), ExitCode::Failure);
        assert_eq!(ExitCode::Precondition.error_kind(), "precondition");
        assert_eq!(ExitCode::Data.error_kind(), "data");
        assert_eq!(ExitCode::CheckFailed.error_kind(), "check_failed");
        assert_eq!(ExitCode::Internal.error_kind(), "internal");
        assert_eq!(ExitCode::Failure.error_kind(), "failure");
        assert_eq!(ExitCode::Usage.error_kind(), "failure");
        assert_eq!(ExitCode::Ok.error_kind(), "failure");
    }

    #[test]
    fn from_kind_matches_error_kind_and_message() {
        let err = FcmdError::from_kind("data", "坏了");
        assert_eq!(err.kind(), "data");
        assert_eq!(err.exit_code(), ExitCode::Data);
        assert_eq!(err.to_string(), "坏了");
        assert_eq!(
            FcmdError::from_kind("precondition", "x").kind(),
            "precondition"
        );
        assert_eq!(
            FcmdError::from_kind("check_failed", "x").kind(),
            "check_failed"
        );
        assert_eq!(FcmdError::from_kind("internal", "x").kind(), "internal");
        assert_eq!(FcmdError::from_kind("failure", "x").kind(), "failure");
        assert_eq!(FcmdError::from_kind("unknown", "x").kind(), "failure");
    }

    #[test]
    fn to_json_matches_error_body_shape_and_omits_absent_fields() {
        let plain = FcmdError::data("坏了").to_json();
        assert_eq!(
            plain,
            serde_json::json!({"kind": "data", "message": "坏了"})
        );
        assert!(plain.get("code").is_none());
        assert!(plain.get("hint").is_none());
        assert!(plain.get("details").is_none());

        let full = FcmdError::data("坏了")
            .with_code("x.bad")
            .with_hint("修一下")
            .with_details(serde_json::json!([{"rule": "r"}]))
            .to_json();
        assert_eq!(full["kind"], "data");
        assert_eq!(full["message"], "坏了");
        assert_eq!(full["code"], "x.bad");
        assert_eq!(full["hint"], "修一下");
        assert_eq!(full["details"][0]["rule"], "r");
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

    #[test]
    fn code_and_hint_are_optional_and_keep_kind() {
        let plain = FcmdError::data("x");
        assert!(plain.code().is_none());
        assert!(plain.hint().is_none());

        let annotated = FcmdError::data("x")
            .with_code("yaml.invalid-syntax")
            .with_hint("检查 YAML 缩进后重试");
        assert_eq!(annotated.kind(), "data");
        assert_eq!(annotated.exit_code(), ExitCode::Data);
        assert_eq!(annotated.code(), Some("yaml.invalid-syntax"));
        assert_eq!(annotated.hint(), Some("检查 YAML 缩进后重试"));
        assert_eq!(annotated.to_string(), "x");
    }

    #[test]
    fn reported_error_passes_through_exit_code() {
        let err = FcmdError::already_reported(ExitCode::Usage);
        assert_eq!(err.reported_exit(), Some(ExitCode::Usage));
        assert_eq!(err.exit_code(), ExitCode::Usage);
        assert!(err.reported_exit().is_some());
    }

    #[test]
    fn code_and_hint_combine_with_details() {
        let err =
            FcmdError::check_failed_with_details("未通过", serde_json::json!([{"rule": "x"}]))
                .with_code("check.failed")
                .with_hint("按明细修复后重跑");
        assert_eq!(err.kind(), "check_failed");
        assert_eq!(err.exit_code(), ExitCode::CheckFailed);
        assert_eq!(err.code(), Some("check.failed"));
        assert_eq!(err.hint(), Some("按明细修复后重跑"));
        assert!(err.details().is_some());
    }
}
