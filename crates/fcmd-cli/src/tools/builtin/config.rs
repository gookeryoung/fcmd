//! `fcmd config`：读写 `$FCMD_HOME/config.toml`。
//!
//! 只管理三个扁平键；文件里的注释与键顺序在 `set` / `unset` 后保留。

use clap::{Args, Subcommand, ValueEnum};
use fcmd_core::config::{self, Change, Key};
use fcmd_core::paths::machine_path;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::Serialize;

use crate::tools::repo_profile::{
    ProfileCatalog, builtin_profile_toml, profiles_dir,
};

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
    /// 管理仓库画像（$FCMD_HOME/profiles）
    Profile {
        #[command(subcommand)]
        command: ProfileCommand,
    },
}

#[derive(Debug, Subcommand)]
pub enum ProfileCommand {
    /// 列出内置与用户画像
    List,
    /// 显示画像的 TOML（用户名覆盖优先，否则内置）
    Show {
        /// 画像 id
        id: String,
    },
    /// 把内置画像导出到 $FCMD_HOME/profiles/<id>.toml
    Init {
        /// 内置画像 id：fcmd / speeda / wslman
        id: String,
        /// 目标文件已存在时覆盖
        #[arg(long)]
        force: bool,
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

#[derive(Debug, Serialize)]
struct ProfileItem {
    id: String,
    title: String,
    builtin: bool,
    user: bool,
    release: bool,
    tools: bool,
    detect: bool,
    schema_version: u32,
    repos: Vec<String>,
}

#[derive(Debug, Serialize)]
struct ProfileListReport {
    dir: String,
    exists: bool,
    profiles: Vec<ProfileItem>,
}

#[derive(Debug, Serialize)]
struct ProfileShowReport {
    id: String,
    title: String,
    builtin: bool,
    user: bool,
    path: Option<String>,
    toml: String,
}

#[derive(Debug, Serialize)]
struct ProfileInitReport {
    id: String,
    path: String,
    overwritten: bool,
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
        ConfigCommand::Profile { command } => return run_profile(ctx, &printer, command),
    }
    Ok(())
}

fn run_profile(ctx: &Ctx, printer: &Printer, command: &ProfileCommand) -> ToolResult {
    let dir = profiles_dir(&ctx.home);
    match command {
        ProfileCommand::List => {
            let catalog = ProfileCatalog::load(&ctx.home)?;
            let entries = catalog.entries();
            let items = entries
                .iter()
                .map(|entry| ProfileItem {
                    id: entry.id.clone(),
                    title: entry.title.clone(),
                    builtin: entry.builtin,
                    user: entry.user,
                    release: entry.has_release,
                    tools: entry.has_tools,
                    detect: entry.has_detect,
                    schema_version: entry.schema_version,
                    repos: entry.repos.clone(),
                })
                .collect::<Vec<_>>();
            if printer.is_json() {
                printer.data(&ProfileListReport {
                    dir: machine_path(&dir),
                    exists: dir.exists(),
                    profiles: items,
                });
            } else {
                printer.line(format!(
                    "画像目录：{}（{}，共 {} 个）",
                    dir.display(),
                    if dir.exists() { "存在" } else { "不存在" },
                    items.len()
                ));
                for item in &items {
                    let origin = match (item.builtin, item.user) {
                        (true, true) => "覆盖",
                        (true, false) => "内置",
                        _ => "用户",
                    };
                    let mut sections = Vec::new();
                    if item.release {
                        sections.push("release".to_string());
                    }
                    if item.tools {
                        sections.push("tool".to_string());
                    }
                    if item.detect {
                        sections.push("detect".to_string());
                    }
                    if !item.repos.is_empty() {
                        sections.push(format!("repos:{}", item.repos.len()));
                    }
                    printer.line(format!(
                        "  {:<10} {:<4} [{:<15}] {}",
                        item.id,
                        origin,
                        sections.join("+"),
                        item.title
                    ));
                }
            }
        }
        ProfileCommand::Show { id } => {
            let catalog = ProfileCatalog::load(&ctx.home)?;
            let profile = catalog.get(id)?;
            let user_path = dir.join(format!("{id}.toml"));
            let (path, toml_text) = if catalog.is_user(id) {
                let text = std::fs::read_to_string(&user_path).map_err(|err| {
                    FcmdError::precondition(format!(
                        "读不了画像文件（{}）：{err}",
                        user_path.display()
                    ))
                    .with_code("profile.invalid")
                    .with_hint("检查 $FCMD_HOME/profiles/<id>.toml 是否可读")
                })?;
                (Some(machine_path(&user_path)), text)
            } else {
                let text = builtin_profile_toml(id).unwrap_or_default().to_string();
                (None, text)
            };
            if printer.is_json() {
                printer.data(&ProfileShowReport {
                    id: profile.id.clone(),
                    title: profile.title.clone(),
                    builtin: builtin_profile_toml(id).is_some(),
                    user: catalog.is_user(id),
                    path,
                    toml: toml_text,
                });
            } else {
                printer.block(&format!("{}\n", toml_text.trim_end()));
            }
        }
        ProfileCommand::Init { id, force } => {
            let Some(text) = builtin_profile_toml(id) else {
                return Err(FcmdError::precondition(format!(
                    "没有名为 {id} 的内置画像可导出"
                ))
                .with_code("profile.unknown")
                .with_hint("内置画像：fcmd / speeda / wslman"));
            };
            let target = dir.join(format!("{id}.toml"));
            let overwritten = target.exists();
            if overwritten && !force {
                return Err(FcmdError::precondition(format!(
                    "画像文件已存在：{}",
                    target.display()
                ))
                .with_code("profile.exists")
                .with_hint("加 --force 覆盖，或先备份 / 删除现有文件"));
            }
            std::fs::create_dir_all(&dir).map_err(|err| {
                FcmdError::failure(format!("建不了画像目录（{}）：{err}", dir.display()))
                    .with_code("profile.write-failed")
                    .with_hint("检查 $FCMD_HOME 目录权限")
            })?;
            fcmd_core::fsutil::write_atomic(&target, text.as_bytes()).map_err(|err| {
                FcmdError::failure(format!("写不了画像文件（{}）：{err}", target.display()))
                    .with_code("profile.write-failed")
                    .with_hint("检查 $FCMD_HOME 目录权限")
            })?;
            if printer.is_json() {
                printer.data(&ProfileInitReport {
                    id: id.clone(),
                    path: machine_path(&target),
                    overwritten,
                });
            } else if overwritten {
                printer.ok(format!(
                    "已覆盖导出内置画像 {id} 到 {}",
                    target.display()
                ));
            } else {
                printer.ok(format!(
                    "已导出内置画像 {id} 到 {}",
                    target.display()
                ));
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
