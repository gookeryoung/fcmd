//! crab 的共享运行时。
//!
//! 这一层的职责边界（AGENTS.md §4）：
//! - **有**：退出码、错误分类、输出信封、上下文解析、运行形态。
//! - **没有**：任何具体工具的业务逻辑；工具在 `crab-cli` 的 `tools/` 下各自成模块。

pub mod context;
pub mod error;
pub mod output;
pub mod runtime;

pub use context::{ColorMode, Ctx};
pub use error::{CrabError, ExitCode, ToolResult};
pub use output::Printer;
pub use runtime::{Runtime, runtime, set_python_version, set_runtime};
