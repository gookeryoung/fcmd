//! 运行形态：同一个 `fcmd` 可能以三种方式跑起来，`doctor` 要如实报告。
//!
//! - `Native`：独立二进制（release 归档 / `cargo install`）。
//! - `Python`：uvx / pip 安装的 wheel 里，经 PyO3 调用（`python -m fcmd`）。
//!
//! 运行形态只影响 doctor 的展示与少数默认值，**不影响任何工具的行为**（H1 一致性）。

use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Runtime {
    Native,
    Python,
}

static KIND: AtomicU8 = AtomicU8::new(0);
static PYTHON_VERSION: Mutex<Option<String>> = Mutex::new(None);

/// 由嵌入方（`fcmd-py`）在进入 Rust 逻辑前调用。
pub fn set_runtime(runtime: Runtime) {
    KIND.store(
        match runtime {
            Runtime::Native => 0,
            Runtime::Python => 1,
        },
        Ordering::Relaxed,
    );
}

/// 由 `fcmd-py` 写入解释器版本，供 `doctor` 报告。
pub fn set_python_version(version: impl Into<String>) {
    if let Ok(mut slot) = PYTHON_VERSION.lock() {
        *slot = Some(version.into());
    }
}

pub fn runtime() -> Runtime {
    if KIND.load(Ordering::Relaxed) == 1 {
        Runtime::Python
    } else {
        Runtime::Native
    }
}

pub fn python_version() -> Option<String> {
    PYTHON_VERSION.lock().ok().and_then(|slot| slot.clone())
}

impl Runtime {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Python => "python",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_runtime_is_native() {
        // 测试进程不会调用 set_runtime，默认必须是 native。
        assert_eq!(runtime(), Runtime::Native);
        assert_eq!(runtime().as_str(), "native");
    }
}
