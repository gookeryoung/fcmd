//! 文件与标准输入读写的共用封装：`ini` 与 `env` 等逐行编辑工具共用。
//!
//! 每个工具保留自己的错误码前缀与提示文字；这里统一「解析符号链接 → 读字节 →
//! UTF-8 解码 → 原子写」这段流程与错误分类，避免各写一份几乎相同的包装。

#![allow(dead_code)] // 同 common：裁剪构建里未必所有工具都在

use std::io::Read;
use std::path::{Path, PathBuf};

use fcmd_core::error::FcmdError;
use fcmd_core::fsutil;

/// 一个工具的 I/O 错误码前缀（`ini` / `env` …）与统一动作文案。
#[derive(Debug, Clone, Copy)]
pub(crate) struct IoErrors {
    prefix: &'static str,
}

impl IoErrors {
    pub(crate) const fn new(prefix: &'static str) -> Self {
        Self { prefix }
    }

    fn code(&self, suffix: &str) -> String {
        format!("{}.{suffix}", self.prefix)
    }

    /// 解析符号链接目标；环或无法解析归前置条件（退出 3），其余归运行失败。
    fn resolve(
        &self,
        path: &Path,
        action: &str,
        label: &str,
        display: &str,
    ) -> Result<PathBuf, FcmdError> {
        fsutil::resolve_target(path).map_err(|err| {
            let message = format!("无法{action} {label} {display}：{err}");
            let suffix = if action == "读取" {
                "read-failed"
            } else {
                "write-failed"
            };
            if err.is_symlink_precondition() {
                FcmdError::precondition(message)
                    .with_code(self.code(suffix))
                    .with_hint("检查目标路径的符号链接后重试")
            } else if action == "读取" {
                FcmdError::failure(message)
                    .with_code(self.code(suffix))
                    .with_hint("确认文件存在且有读取权限后重试")
            } else {
                FcmdError::failure(message)
                    .with_code(self.code(suffix))
                    .with_hint("检查目标目录权限与占用后重试")
            }
        })
    }

    pub(crate) fn resolve_read(
        &self,
        path: &Path,
        label: &str,
        display: &str,
    ) -> Result<PathBuf, FcmdError> {
        self.resolve(path, "读取", label, display)
    }

    pub(crate) fn resolve_write(
        &self,
        path: &Path,
        label: &str,
        display: &str,
    ) -> Result<PathBuf, FcmdError> {
        self.resolve(path, "写入", label, display)
    }

    /// 读取失败（`NotFound` 由调用方按「缺文件 / 可选文件」自行处理）。
    pub(crate) fn read_failed(
        &self,
        label: &str,
        display: &str,
        err: &std::io::Error,
    ) -> FcmdError {
        FcmdError::failure(format!("无法读取 {label} {display}：{err}"))
            .with_code(self.code("read-failed"))
            .with_hint("确认文件存在且有读取权限后重试")
    }

    /// 字节转 UTF-8；`message` 由调用方给（不同工具的文件称谓不同）。
    pub(crate) fn utf8(
        &self,
        bytes: Vec<u8>,
        message: &str,
        hint: &str,
    ) -> Result<String, FcmdError> {
        String::from_utf8(bytes).map_err(|_| self.invalid_utf8(message, hint))
    }

    /// 非法 UTF-8 的数据错误。
    pub(crate) fn invalid_utf8(&self, message: &str, hint: &str) -> FcmdError {
        FcmdError::data(message.to_string())
            .with_code(self.code("invalid-utf8"))
            .with_hint(hint.to_string())
    }

    /// 读完标准输入并解码为 UTF-8。
    pub(crate) fn stdin_text(&self, message: &str, hint: &str) -> Result<String, FcmdError> {
        let mut bytes = Vec::new();
        std::io::stdin()
            .lock()
            .read_to_end(&mut bytes)
            .map_err(|err| {
                FcmdError::failure(format!("读取标准输入失败：{err}"))
                    .with_code(self.code("read-failed"))
                    .with_hint("检查标准输入是否可读后重试")
            })?;
        self.utf8(bytes, message, hint)
    }

    /// 原子写入整个文件；符号链接解析与写入失败按 `write-failed` 分类。
    pub(crate) fn write_atomic(
        &self,
        path: &Path,
        label: &str,
        display: &str,
        content: &str,
    ) -> Result<(), FcmdError> {
        fsutil::write_atomic(path, content.as_bytes()).map_err(|err| {
            let message = format!("无法写入 {label} {display}：{err}");
            if err.is_symlink_precondition() {
                FcmdError::precondition(message)
                    .with_code(self.code("write-failed"))
                    .with_hint("检查目标路径的符号链接后重试")
            } else {
                FcmdError::failure(message)
                    .with_code(self.code("write-failed"))
                    .with_hint("检查目标目录权限与占用后重试")
            }
        })
    }
}
