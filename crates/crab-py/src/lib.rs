//! PyO3 薄壳：**不含任何业务逻辑**，只做三件事——
//! 1. 告诉 `crab-core` 当前运行形态是 Python；
//! 2. 报告解释器版本（给 `crab doctor`）；
//! 3. 把 argv 交给 `crab_cli::run`，把退出码原样返回给 Python。
//!
//! 不要在 Python 侧做参数解析或业务分支：两套实现必然漂开（H1）。

use pyo3::prelude::*;

/// `crab` 的 Python 入口。返回进程退出码，由 Python 侧 `sys.exit`。
#[pyfunction]
#[pyo3(signature = (args=None))]
fn main(args: Option<Vec<String>>, py: Python<'_>) -> i32 {
    crab_core::set_runtime(crab_core::Runtime::Python);

    let info = py.version_info();
    crab_core::set_python_version(format!("{}.{}.{}", info.major, info.minor, info.patch));

    crab_cli::run(args)
}

/// 模块名 `crab._crab` 由 `pyproject.toml` 的 `module-name` 指定。
#[pymodule]
fn _crab(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_function(wrap_pyfunction!(main, module)?)?;
    module.add("__version__", env!("CARGO_PKG_VERSION"))?;
    Ok(())
}
