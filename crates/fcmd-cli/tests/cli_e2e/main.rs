//! CLI 端到端测试：只依赖编译出来的真实二进制，不 mock。
//!
//! 覆盖的是**契约**：帮助/版本能跑、退出码稳定、`--json` 信封可解析、
//! 摘要值正确。具体工具的业务边界测试放在各工具的 `#[cfg(test)]` 里。

mod adr;
mod calc_text;
mod check;
mod cmd;
mod common;
mod contract;
mod env;
mod file;
mod formats;
mod git;
mod json_contract;
mod profiles;
mod release;
mod rename;
mod system;
mod toolchain;
mod values;
