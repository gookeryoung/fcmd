//! fcmd 的共享运行时。
//!
//! 这一层的职责边界（AGENTS.md §4）：
//! - **有**：退出码、错误分类、输出信封、上下文解析、运行形态。
//! - **没有**：任何具体工具的业务逻辑；工具在 `fcmd-cli` 的 `tools/` 下各自成模块。

pub mod config;
pub mod context;
pub mod dotenv;
pub mod error;
pub mod fsutil;
pub mod output;
pub mod paths;
pub mod process;
pub mod runtime;
pub mod style;
pub mod textfile;

/// 版本号只有一个源（`[workspace.package]`）：`--version`、信封与索引页共用。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub use config::{Config, Key as ConfigKey, Output};
pub use context::{ColorMode, Ctx};
pub use error::{ExitCode, FcmdError, ToolResult};
pub use output::{Printer, capture_json};
pub use runtime::{Runtime, runtime, set_python_version, set_runtime};
