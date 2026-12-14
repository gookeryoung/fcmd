//! 工具注册表。
//!
//! 新增一个工具的最小步骤（照 `hash.rs` 抄）：
//! 1. 在本目录建 `<tool>.rs`，声明 `NAME` / `Args` / `run`；
//! 2. 在 `mod.rs` 里 `pub mod <tool>;`；
//! 3. 在 `crates/fcmd-cli/src/lib.rs` 的 `Commands` 枚举里加一行；
//! 4. 在 `crates/fcmd-cli/src/registry.rs` 的 `CATEGORIES` 里选分类（有测试挡漏登记）。
//!
//! 不要在这里做动态加载：工具是编译期固定的，帮助、版本、`--json` 才能保持一致。

pub mod adr;
pub mod completions;
pub mod config;
pub mod doctor;
pub mod hash;
pub mod json;
pub mod list;
pub mod wc;
