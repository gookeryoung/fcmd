//! `fcmd env`：管理项目 `.env` 文件（ADR 0030）。
//!
//! 只读写 `--file` 指定的文件（缺省 `.env`），不写 shell rc、注册表或任何全局环境。
//! 默认不输出值；`set` 的输出不含值，避免密钥进入终端与 CI 日志。

use std::io::Read;
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand, ValueEnum};
use fcmd_core::dotenv::{self, Document};
use fcmd_core::paths::machine_path;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::Serialize;

pub const NAME: &str = "env";

#[derive(Debug, Args)]
pub struct EnvArgs {
    #[command(subcommand)]
    pub command: EnvCommand,

    /// 环境变量文件（缺省 .env；不接受 -）
    #[arg(
        short,
        long,
        global = true,
        default_value = ".env",
        value_name = "PATH",
        value_parser = parse_file_arg
    )]
    pub file: PathBuf,
}

#[derive(Debug, Subcommand)]
pub enum EnvCommand {
    /// 列出键名（默认不显示值）
    List {
        /// 同时输出值（会写入终端与日志，仅在需要时使用）
        #[arg(long)]
        show_values: bool,
    },
    /// 读取一个键的值（文件或键不存在时退出 3）
    Get {
        /// 键名
        key: String,
    },
    /// 设置一个键（输出不回显值）
    Set {
        /// 键名
        key: String,
        /// 要写入的值；用 --stdin 时省略
        #[arg(required_unless_present = "stdin", conflicts_with = "stdin")]
        value: Option<String>,
        /// 从标准输入原样读取值（不剥除换行）
        #[arg(long)]
        stdin: bool,
        /// 只输出计划，不写盘、不建目录
        #[arg(long)]
        dry_run: bool,
    },
    /// 删除一个键（不存在也算成功）
    Unset {
        /// 键名
        key: String,
        /// 只输出计划，不写盘
        #[arg(long)]
        dry_run: bool,
    },
    /// 打印当前会话可 eval 的设置脚本（只读）
    Export {
        /// 目标 shell（缺省：Windows 为 powershell，其他为 bash）
        #[arg(long, value_enum)]
        shell: Option<ShellArg>,
    },
    /// 校验语法或与模板比对键集合（只读）
    Check {
        /// 模板文件：检查本文件是否包含模板里的全部键
        #[arg(long, value_name = "PATH")]
        template: Option<PathBuf>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ShellArg {
    Bash,
    Powershell,
}

impl ShellArg {
    fn as_str(self) -> &'static str {
        match self {
            Self::Bash => "bash",
            Self::Powershell => "powershell",
        }
    }
}

#[derive(Debug, Serialize)]
struct ListEntry {
    key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<String>,
}

#[derive(Debug, Serialize)]
struct ListReport {
    action: &'static str,
    file: String,
    exists: bool,
    entries: Vec<ListEntry>,
}

#[derive(Debug, Serialize)]
struct GetReport {
    action: &'static str,
    file: String,
    key: String,
    value: String,
}

#[derive(Debug, Serialize)]
struct SetReport {
    action: &'static str,
    file: String,
    key: String,
    changed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    dry_run: Option<bool>,
}

#[derive(Debug, Serialize)]
struct UnsetReport {
    action: &'static str,
    file: String,
    key: String,
    removed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    dry_run: Option<bool>,
}

#[derive(Debug, Serialize)]
struct ExportReport {
    action: &'static str,
    file: String,
    shell: &'static str,
    script: String,
}

#[derive(Debug, Serialize)]
struct CheckReport {
    action: &'static str,
    file: String,
    template: Option<String>,
    missing: Vec<String>,
    extra: Vec<String>,
}

fn parse_file_arg(raw: &str) -> Result<PathBuf, String> {
    if raw == "-" {
        Err("环境变量文件必须落盘，不接受 -".to_string())
    } else {
        Ok(PathBuf::from(raw))
    }
}

pub fn run(ctx: &Ctx, args: &EnvArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let path = &args.file;
    let display = path.display().to_string();
    let file_machine = machine_path(path);

    match &args.command {
        EnvCommand::List { show_values } => {
            let existing = read_optional(path, &display, "环境变量文件")?;
            let exists = existing.is_some();
            let document = match &existing {
                Some(text) => Some(dotenv::parse(&display, text)?),
                None => None,
            };
            let entries = list_entries(document.as_ref(), *show_values);
            if printer.is_json() {
                printer.data(&ListReport {
                    action: "list",
                    file: file_machine,
                    exists,
                    entries,
                });
            } else {
                for entry in entries {
                    match entry.value {
                        Some(value) => printer.line(format!("{}={}", entry.key, value)),
                        None => printer.line(entry.key),
                    }
                }
            }
        }
        EnvCommand::Get { key } => {
            dotenv::validate_key(key)?;
            let existing = read_optional(path, &display, "环境变量文件")?;
            let Some(original) = existing else {
                return Err(missing_file_error(&display));
            };
            let document = dotenv::parse(&display, &original)?;
            let Some(entry) = document.get(key) else {
                return Err(
                    FcmdError::precondition(format!("键 {key} 未在 {display} 中设置"))
                        .with_code("env.missing-key")
                        .with_hint("用 fcmd env list 查看已设置的键"),
                );
            };
            if printer.is_json() {
                printer.data(&GetReport {
                    action: "get",
                    file: file_machine,
                    key: key.clone(),
                    value: entry.value.clone(),
                });
            } else {
                printer.line(&entry.value);
            }
        }
        EnvCommand::Set {
            key,
            value,
            stdin,
            dry_run,
        } => {
            dotenv::validate_key(key)?;
            let value = match (value, stdin) {
                (Some(value), false) => value.clone(),
                (None, true) => read_stdin_value()?,
                _ => {
                    return Err(FcmdError::internal(
                        "set 的 VALUE 与 --stdin 组合未由参数解析拦截",
                    ));
                }
            };
            if *stdin && value.contains(['\r', '\n', '\0']) {
                return Err(FcmdError::data("标准输入的值不能包含换行、回车或 NUL")
                    .with_code("env.invalid-value")
                    .with_hint("用 printf '%s' 或去掉末尾换行后再通过 --stdin 传入"));
            }
            dotenv::validate_value(&value)?;

            let resolved = resolve_for_write(path, &display)?;
            let existing = read_optional(&resolved, &display, "环境变量文件")?;
            let was_existing = existing.is_some();
            let original = existing.unwrap_or_default();
            let (updated, changed) = dotenv::set_text(&display, &original, key, &value)?;
            if changed && !dry_run {
                write_env(path, &display, &updated, was_existing)?;
            }
            if printer.is_json() {
                printer.data(&SetReport {
                    action: "set",
                    file: file_machine,
                    key: key.clone(),
                    changed,
                    dry_run: dry_run.then_some(true),
                });
            } else if *dry_run {
                if changed {
                    printer.line(format!("将设置 {key}"));
                } else {
                    printer.line(format!("{key} 已是目标值，不会改动 {display}"));
                }
            } else if changed {
                printer.ok(format!("已设置 {key}"));
                printer.detail(ctx.verbosity, format!("写入 {}", path.display()));
            } else {
                printer.line(format!("{key} 已是目标值，未改动 {display}"));
            }
        }
        EnvCommand::Unset { key, dry_run } => {
            dotenv::validate_key(key)?;
            let existing = read_optional(path, &display, "环境变量文件")?;
            let (removed, updated) = match existing {
                Some(original) => {
                    let (updated, removed) = dotenv::unset_text(&display, &original, key)?;
                    (removed, Some(updated))
                }
                None => (false, None),
            };
            let updated_text = if removed && !dry_run {
                updated.as_deref()
            } else {
                None
            };
            if let Some(updated) = updated_text {
                write_env(path, &display, updated, true)?;
            }
            if printer.is_json() {
                printer.data(&UnsetReport {
                    action: "unset",
                    file: file_machine,
                    key: key.clone(),
                    removed,
                    dry_run: dry_run.then_some(true),
                });
            } else if *dry_run {
                if removed {
                    printer.line(format!("将删除 {key}"));
                } else {
                    printer.line(format!("{key} 未设置，不会改动 {display}"));
                }
            } else if removed {
                printer.ok(format!("已删除 {key}"));
            } else {
                printer.line(format!("{key} 未设置，未改动 {display}"));
            }
        }
        EnvCommand::Export { shell } => {
            let existing = read_optional(path, &display, "环境变量文件")?;
            let Some(original) = existing else {
                return Err(missing_file_error(&display));
            };
            let document = dotenv::parse(&display, &original)?;
            let shell = shell.unwrap_or_else(default_shell);
            let script = render_export(&document, shell);
            if printer.is_json() {
                printer.data(&ExportReport {
                    action: "export",
                    file: file_machine,
                    shell: shell.as_str(),
                    script,
                });
            } else {
                printer.block(&script);
            }
        }
        EnvCommand::Check { template } => {
            let existing = read_optional(path, &display, "环境变量文件")?;
            let Some(original) = existing else {
                return Err(missing_file_error(&display));
            };
            let document = dotenv::parse(&display, &original)?;
            let env_keys: Vec<String> = document
                .effective()
                .iter()
                .map(|entry| entry.key.clone())
                .collect();

            let (template_machine, template_keys) = match template {
                None => (None, None),
                Some(template_path) => {
                    let template_display = template_path.display().to_string();
                    let Some(template_text) =
                        read_optional(template_path, &template_display, "模板文件")?
                    else {
                        return Err(FcmdError::precondition(format!(
                            "模板文件 {template_display} 不存在"
                        ))
                        .with_code("env.template-missing")
                        .with_hint("检查 --template 路径后重试"));
                    };
                    let template_doc = dotenv::parse(&template_display, &template_text)?;
                    let keys: Vec<String> = template_doc
                        .effective()
                        .iter()
                        .map(|entry| entry.key.clone())
                        .collect();
                    (Some(machine_path(template_path)), Some(keys))
                }
            };

            let missing: Vec<String> = match &template_keys {
                Some(keys) => keys
                    .iter()
                    .filter(|key| !env_keys.contains(key))
                    .cloned()
                    .collect(),
                None => Vec::new(),
            };
            let extra: Vec<String> = match &template_keys {
                Some(keys) => env_keys
                    .iter()
                    .filter(|key| !keys.contains(key))
                    .cloned()
                    .collect(),
                None => Vec::new(),
            };

            let report = CheckReport {
                action: "check",
                file: file_machine,
                template: template_machine,
                missing,
                extra,
            };
            if !report.missing.is_empty() {
                let details = serde_json::to_value(&report)
                    .map_err(|err| FcmdError::internal(format!("序列化检查结果失败：{err}")))?;
                return Err(FcmdError::check_failed_with_details(
                    format!(
                        "{display} 缺少模板中的 {} 个键：{}",
                        report.missing.len(),
                        report.missing.join(", ")
                    ),
                    details,
                )
                .with_code("env.missing-keys")
                .with_hint("补齐缺失的键后重试，或用 fcmd env list 查看现有键"));
            }

            if printer.is_json() {
                printer.data(&report);
            } else if template.is_none() {
                printer.ok(format!("{display} 语法有效"));
            } else {
                printer.ok(format!("{display} 包含模板的全部键"));
                if !report.extra.is_empty() {
                    printer.line(format!("模板之外的键：{}", report.extra.join(", ")));
                }
            }
        }
    }
    Ok(())
}

fn list_entries(document: Option<&Document>, show_values: bool) -> Vec<ListEntry> {
    let Some(document) = document else {
        return Vec::new();
    };
    document
        .effective()
        .into_iter()
        .map(|entry| ListEntry {
            key: entry.key.clone(),
            value: show_values.then(|| entry.value.clone()),
        })
        .collect()
}

fn missing_file_error(display: &str) -> FcmdError {
    FcmdError::precondition(format!("环境变量文件 {display} 不存在"))
        .with_code("env.missing-file")
        .with_hint("检查 -f/--file 路径，或先用 fcmd env set 创建并写入键")
}

fn default_shell() -> ShellArg {
    if cfg!(windows) {
        ShellArg::Powershell
    } else {
        ShellArg::Bash
    }
}

fn resolve_for_write(path: &Path, display: &str) -> Result<PathBuf, FcmdError> {
    fcmd_core::fsutil::resolve_target(path).map_err(|err| {
        let message = format!("无法写入环境变量文件 {display}：{err}");
        if err.is_symlink_precondition() {
            FcmdError::precondition(message)
                .with_code("env.write-failed")
                .with_hint("检查目标路径的符号链接后重试")
        } else {
            FcmdError::failure(message)
                .with_code("env.write-failed")
                .with_hint("检查目标目录权限与占用后重试")
        }
    })
}

fn read_optional(path: &Path, display: &str, label: &str) -> Result<Option<String>, FcmdError> {
    let target = match fcmd_core::fsutil::resolve_target(path) {
        Ok(target) => target,
        Err(err) => {
            let message = format!("无法读取{label} {display}：{err}");
            return Err(if err.is_symlink_precondition() {
                FcmdError::precondition(message)
                    .with_code("env.read-failed")
                    .with_hint("检查目标路径的符号链接后重试")
            } else {
                FcmdError::failure(message)
                    .with_code("env.read-failed")
                    .with_hint("确认文件存在且有读取权限后重试")
            });
        }
    };
    match std::fs::read(&target) {
        Ok(bytes) => String::from_utf8(bytes).map(Some).map_err(|_| {
            FcmdError::data(format!("{label} {display} 不是合法 UTF-8"))
                .with_code("env.invalid-utf8")
                .with_hint("把文件保存为 UTF-8 编码后重试")
        }),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(
            FcmdError::failure(format!("无法读取{label} {display}：{err}"))
                .with_code("env.read-failed")
                .with_hint("确认文件存在且有读取权限后重试"),
        ),
    }
}

fn write_env(path: &Path, display: &str, content: &str, existed: bool) -> Result<(), FcmdError> {
    fcmd_core::fsutil::write_atomic(path, content.as_bytes()).map_err(|err| {
        let message = format!("无法写入环境变量文件 {display}：{err}");
        if err.is_symlink_precondition() {
            FcmdError::precondition(message)
                .with_code("env.write-failed")
                .with_hint("检查目标路径的符号链接后重试")
        } else {
            FcmdError::failure(message)
                .with_code("env.write-failed")
                .with_hint("检查目标目录权限与占用后重试")
        }
    })?;
    #[cfg(unix)]
    if !existed {
        use std::os::unix::fs::PermissionsExt;
        // DrvFs 等挂载可能不支持 chmod：尽力而为，不当作失败。
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = existed;
    Ok(())
}

fn read_stdin_value() -> Result<String, FcmdError> {
    let mut bytes = Vec::new();
    std::io::stdin()
        .lock()
        .read_to_end(&mut bytes)
        .map_err(|err| {
            FcmdError::failure(format!("读取标准输入失败：{err}"))
                .with_code("env.read-failed")
                .with_hint("检查标准输入是否可读后重试")
        })?;
    String::from_utf8(bytes).map_err(|_| {
        FcmdError::data("标准输入不是合法 UTF-8")
            .with_code("env.invalid-utf8")
            .with_hint("以 UTF-8 编码传入值后重试")
    })
}

fn render_export(document: &Document, shell: ShellArg) -> String {
    let mut script = String::new();
    for entry in document.effective() {
        match shell {
            ShellArg::Bash => {
                let escaped = entry.value.replace('\'', "'\\''");
                script.push_str(&format!("export {}='{}'\n", entry.key, escaped));
            }
            ShellArg::Powershell => {
                let escaped = entry.value.replace('\'', "''");
                script.push_str(&format!("$env:{} = '{}'\n", entry.key, escaped));
            }
        }
    }
    script
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_doc() -> Document {
        dotenv::parse(".env", "A=1\nexport B=two\nA=3\n").expect("样本 dotenv")
    }

    #[test]
    fn list_hides_values_by_default() {
        let doc = sample_doc();
        let hidden = list_entries(Some(&doc), false);
        assert_eq!(hidden.len(), 2);
        assert_eq!(hidden[0].key, "A");
        assert!(hidden[0].value.is_none());
        assert_eq!(hidden[1].key, "B");
        let shown = list_entries(Some(&doc), true);
        assert_eq!(shown[0].value.as_deref(), Some("3"));
        assert_eq!(shown[1].value.as_deref(), Some("two"));
        assert!(list_entries(None, true).is_empty());
    }

    #[test]
    fn set_report_has_no_value_field() {
        let report = SetReport {
            action: "set",
            file: ".env".to_string(),
            key: "API_KEY".to_string(),
            changed: true,
            dry_run: None,
        };
        let text = serde_json::to_string(&report).expect("序列化");
        assert_eq!(
            text,
            r#"{"action":"set","file":".env","key":"API_KEY","changed":true}"#
        );
        let dry = SetReport {
            dry_run: Some(true),
            ..report
        };
        let text = serde_json::to_string(&dry).expect("序列化");
        assert!(
            text.ends_with(r#""changed":true,"dry_run":true}"#),
            "{text}"
        );
    }

    #[test]
    fn export_escapes_quotes_for_each_shell() {
        let doc = dotenv::parse(".env", "A=plain\nB=\"it's\"\n").expect("样本");
        assert_eq!(
            render_export(&doc, ShellArg::Bash),
            "export A='plain'\nexport B='it'\\''s'\n"
        );
        assert_eq!(
            render_export(&doc, ShellArg::Powershell),
            "$env:A = 'plain'\n$env:B = 'it''s'\n"
        );
    }
}
