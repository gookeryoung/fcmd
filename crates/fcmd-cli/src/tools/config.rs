//! `fcmd config`：读写 `$FCMD_HOME/config.toml`。
//!
//! 只管理三个扁平键；文件里的注释与键顺序在 `set` / `unset` 后保留。

use clap::{Args, Subcommand, ValueEnum};
use fcmd_core::config::{self, Change, Key};
use fcmd_core::paths::machine_path;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::Serialize;

pub const NAME: &str = "config";

#[derive(Debug, Args)]
pub struct ConfigArgs {
    #[command(subcommand)]
    pub command: ConfigCommand,
}

#[derive(Debug, Subcommand)]
pub enum ConfigCommand {
    /// 打印配置文件路径
    Path,
    /// 列出文件里已设置的键
    List,
    /// 读取一个键（未设置时退出 3）
    Get {
        /// 键名：output / color / quiet
        key: KeyArg,
    },
    /// 设置一个键
    Set {
        /// 键名：output / color / quiet
        key: KeyArg,
        /// 要写入的值（必须符合键的取值）
        value: String,
    },
    /// 删除一个键（不存在也算成功）
    Unset {
        /// 键名：output / color / quiet
        key: KeyArg,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum KeyArg {
    Output,
    Color,
    Quiet,
}

impl From<KeyArg> for Key {
    fn from(value: KeyArg) -> Self {
        match value {
            KeyArg::Output => Key::Output,
            KeyArg::Color => Key::Color,
            KeyArg::Quiet => Key::Quiet,
        }
    }
}

#[derive(Debug, Serialize)]
struct PathReport {
    path: String,
    exists: bool,
}

#[derive(Debug, Serialize)]
struct ListReport {
    path: String,
    exists: bool,
    values: config::Config,
}

#[derive(Debug, Serialize)]
struct GetReport {
    key: &'static str,
    value: String,
}

#[derive(Debug, Serialize)]
struct SetReport<'a> {
    path: String,
    key: &'a str,
    value: &'a str,
}

#[derive(Debug, Serialize)]
struct UnsetReport {
    path: String,
    key: &'static str,
    removed: bool,
}

pub fn run(ctx: &Ctx, args: &ConfigArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let path = config::path_in(&ctx.home);
    let display = path.display().to_string();
    let machine = machine_path(&path);

    match &args.command {
        ConfigCommand::Path => {
            if printer.is_json() {
                printer.data(&PathReport {
                    path: machine,
                    exists: path.exists(),
                });
            } else {
                printer.line(display);
            }
        }
        ConfigCommand::List => {
            let values = config::load(&ctx.home)?;
            if printer.is_json() {
                printer.data(&ListReport {
                    path: machine,
                    exists: path.exists(),
                    values,
                });
            } else {
                printer.line(format!(
                    "配置文件：{}（{}）",
                    display,
                    if path.exists() { "存在" } else { "不存在" }
                ));
                for key in Key::ALL {
                    match values.get(key) {
                        Some(value) => printer.line(format!("  {:<6} {value}", key.as_str())),
                        None => printer.line(format!(
                            "  {:<6} 未设置（默认 {}）",
                            key.as_str(),
                            default_of(key)
                        )),
                    }
                }
            }
        }
        ConfigCommand::Get { key } => {
            let values = config::load(&ctx.home)?;
            let value = values.get((*key).into()).ok_or_else(|| {
                FcmdError::precondition(format!("{} 未设置", key_name(*key)))
                    .with_code("config.key-unset")
                    .with_hint("用 fcmd config list 查看已设置的键，或先用 fcmd config set 写入")
            })?;
            if printer.is_json() {
                printer.data(&GetReport {
                    key: key_name(*key),
                    value,
                });
            } else {
                printer.line(value);
            }
        }
        ConfigCommand::Set { key, value } => {
            let key = Key::from(*key);
            let config = config::edit(
                &ctx.home,
                Change::Set {
                    key,
                    value: value.as_str(),
                },
            )?;
            let written = config.get(key).unwrap_or_default();
            if printer.is_json() {
                printer.data(&SetReport {
                    path: machine,
                    key: key.as_str(),
                    value: &written,
                });
            } else {
                printer.ok(format!("{} = {written}", key.as_str()));
                printer.detail(ctx.verbosity, format!("写入 {}", path.display()));
            }
        }
        ConfigCommand::Unset { key } => {
            let key = Key::from(*key);
            let before = config::load(&ctx.home)?;
            let removed = before.get(key).is_some();
            config::edit(&ctx.home, Change::Unset { key })?;
            if printer.is_json() {
                printer.data(&UnsetReport {
                    path: machine,
                    key: key.as_str(),
                    removed,
                });
            } else if removed {
                printer.ok(format!("已删除 {}", key.as_str()));
            } else {
                printer.line(format!("{} 未设置，未改动配置文件", key.as_str()));
            }
        }
    }
    Ok(())
}

fn key_name(key: KeyArg) -> &'static str {
    match key {
        KeyArg::Output => "output",
        KeyArg::Color => "color",
        KeyArg::Quiet => "quiet",
    }
}

fn default_of(key: Key) -> &'static str {
    match key {
        Key::Output => "text",
        Key::Color => "auto",
        Key::Quiet => "false",
    }
}
