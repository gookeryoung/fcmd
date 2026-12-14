//! `fcmd dev`：开发辅助命令组。
//!
//! 这一层只做命名空间与转发，不复制工具逻辑：参数、输出、退出码全部由
//! 被调用的工具模块负责。`fcmd dev adr` 与 `fcmd adr` 行为一致，
//! JSON 信封里的 `tool` 仍是被调用的工具名（`adr`），不是容器名。

use clap::{Args, Subcommand};
use fcmd_core::{Ctx, ToolResult};

use super::adr;

pub mod release;

pub const NAME: &str = "dev";

#[derive(Debug, Args)]
pub struct DevArgs {
    #[command(subcommand)]
    pub command: DevCommand,
}

#[derive(Debug, Subcommand)]
pub enum DevCommand {
    /// ADR 一览与落地校验（docs/adr）
    Adr(adr::AdrArgs),
    /// 发布新版本：预检、版本同步、说明骨架、门禁、提交、tag、推送
    Release(release::ReleaseArgs),
}

/// 嵌套命令的真实工具名：错误信封与诊断用它，不用容器名。
pub fn tool_name(args: &DevArgs) -> &'static str {
    match &args.command {
        DevCommand::Adr(_) => adr::NAME,
        DevCommand::Release(_) => release::NAME,
    }
}

pub fn run(ctx: &Ctx, args: &DevArgs) -> ToolResult {
    match &args.command {
        DevCommand::Adr(args) => adr::run(ctx, args),
        DevCommand::Release(args) => release::run(ctx, args),
    }
}
