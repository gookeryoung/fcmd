//! 工具注册表。
//!
//! 新增一个工具的最小步骤（照 `hash.rs` 抄）：
//! 1. 在本目录建 `<tool>.rs`，声明 `NAME` / `Args` / `run`；
//! 2. 在 `mod.rs` 里 `pub mod <tool>;`；
//! 3. 在 `crates/fcmd-cli/src/lib.rs` 的 `Commands` 枚举里加一行；
//! 4. 在 `crates/fcmd-cli/src/registry.rs` 的 `CATEGORIES` 里选分类（有测试挡漏登记）。
//!
//! 不要在这里做动态加载：工具是编译期固定的，帮助、版本、`--json` 才能保持一致。

// 工具级 feature（ADR 0014 P1）：模块、`Commands` 变体、registry 分类三处用同一组
// `#[cfg(feature = "tool-<name>")]`；漏一处会被 full 与最小两种构建挡下来。
pub mod adr;
pub mod bump;
#[cfg(feature = "tool-case")]
pub mod case;
#[cfg(feature = "tool-check")]
pub mod check;
#[cfg(feature = "tool-cmd")]
pub mod cmd;
#[cfg(feature = "tool-code")]
pub mod code;
#[cfg(feature = "tool-color")]
pub mod color;
pub(crate) mod common;
#[cfg(feature = "tool-completions")]
pub mod completions;
#[cfg(feature = "tool-config")]
pub mod config;
#[cfg(feature = "tool-conv")]
pub mod conv;
#[cfg(feature = "tool-csv")]
pub mod csv;
#[cfg(feature = "tool-date")]
pub mod date;
#[cfg(feature = "tool-diff")]
pub mod diff;
#[cfg(feature = "tool-doctor")]
pub mod doctor;
#[cfg(feature = "tool-env")]
pub mod env;
#[cfg(feature = "tool-filetime")]
pub mod filetime;
#[cfg(any(feature = "tool-search", feature = "tool-diff"))]
pub(crate) mod fnmatch;
#[cfg(feature = "tool-git")]
pub mod git;
pub(crate) mod gitops;
#[cfg(feature = "tool-hash")]
pub mod hash;
#[cfg(feature = "tool-id")]
pub mod id;
pub mod info;
#[cfg(feature = "tool-ini")]
pub mod ini;
pub(crate) mod io;
#[cfg(feature = "tool-ip")]
pub mod ip;
#[cfg(feature = "tool-json")]
pub mod json;
#[cfg(feature = "tool-math")]
pub mod math;
#[cfg(feature = "tool-path")]
pub mod path;
#[cfg(feature = "tool-rand")]
pub mod rand;
#[cfg(feature = "tool-regex")]
pub mod regex;
pub mod release;
#[cfg(feature = "tool-rename")]
pub mod rename;
#[cfg(any(feature = "tool-regex", feature = "tool-rename"))]
pub(crate) mod replacement;
pub(crate) mod repo_profile;
pub mod schema;
#[cfg(feature = "tool-search")]
pub mod search;
#[cfg(feature = "tool-stat")]
pub mod stat;
#[cfg(feature = "tool-text")]
pub mod text;
#[cfg(feature = "tool-toml")]
pub mod toml;
#[cfg(feature = "tool-toolchain")]
pub mod toolchain;
#[cfg(feature = "tool-url")]
pub mod url;
#[cfg(feature = "tool-wc")]
pub mod wc;
#[cfg(feature = "tool-which")]
pub mod which;
#[cfg(feature = "tool-xml")]
pub mod xml;
#[cfg(feature = "tool-yaml")]
pub mod yaml;
// `fcmd tools` 是索引入口，始终编译（I4）。
pub mod list;
