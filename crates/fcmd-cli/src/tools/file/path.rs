//! `fcmd path`：路径拼接、规范化、相对化、拆分与差异比较。
//!
//! 规范化只做词法处理：展开 `~`、转绝对路径、消掉 `.` / `..`，**不解析符号链接**。
//! 这样即使目标不存在也能给出稳定结果，适合脚本在创建文件前算路径。

use std::env;
use std::path::{Component, Path, PathBuf};

use clap::{Args, Subcommand};
use fcmd_core::paths::machine_path;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde_json::json;

pub const NAME: &str = "path";

#[derive(Debug, Args)]
pub struct PathArgs {
    #[command(subcommand)]
    pub command: PathCommand,
}

#[derive(Debug, Subcommand)]
pub enum PathCommand {
    /// 显示路径各部分信息
    Show {
        /// 待解析的路径
        path: String,
    },
    /// 计算相对路径
    Rel {
        /// 目标路径
        path: String,
        /// 基准路径
        base: String,
    },
    /// 拼接多个路径片段并规范化
    Join {
        /// 按顺序拼接的路径片段
        #[arg(value_name = "PART", num_args = 1..)]
        parts: Vec<String>,
    },
    /// 判断绝对路径还是相对路径
    Kind {
        /// 待判定的路径
        path: String,
    },
    /// 规范化路径（展开 ~、绝对化、消除 . / ..）
    Norm {
        /// 待规范化的路径
        path: String,
    },
    /// 比较两路径的组件差异
    Diff {
        /// 待比较的路径 1
        p1: String,
        /// 待比较的路径 2
        p2: String,
    },
}

pub fn run(ctx: &Ctx, args: &PathArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);

    match &args.command {
        PathCommand::Show { path } => show(&printer, path),
        PathCommand::Rel { path, base } => rel(&printer, path, base),
        PathCommand::Join { parts } => join(&printer, parts),
        PathCommand::Kind { path } => kind(&printer, path),
        PathCommand::Norm { path } => norm(&printer, path),
        PathCommand::Diff { p1, p2 } => diff(&printer, p1, p2),
    }
}

fn show(printer: &Printer, raw: &str) -> ToolResult {
    let path = normalize(raw)?;
    let parent = path.parent().map(display);
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned());
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned());
    let suffix = path
        .extension()
        .map(|ext| format!(".{}", ext.to_string_lossy()));
    let suffixes = name.as_deref().map(suffixes).unwrap_or_default();
    let parts = display_components(&path);
    let anchor = anchor(&path);

    if printer.is_json() {
        let parts: Vec<String> = parts
            .iter()
            .map(|part| machine_path(Path::new(part)))
            .collect();
        printer.data(&json!({
            "action": "show",
            "input": machine_path(Path::new(raw)),
            "absolute": machine_path(&path),
            "anchor": machine_path(Path::new(&anchor)),
            "parent": parent
                .as_deref()
                .map(|parent| machine_path(Path::new(parent))),
            "name": name,
            "stem": stem,
            "suffix": suffix,
            "suffixes": suffixes,
            "parts": parts,
        }));
        return Ok(());
    }

    printer.line(format!("输入路径:   {raw}"));
    printer.line(format!("绝对路径:   {}", display(&path)));
    printer.line(format!(
        "卷标/root: {}",
        if anchor.is_empty() { "(无)" } else { &anchor }
    ));
    printer.line(format!(
        "父目录:     {}",
        parent.as_deref().unwrap_or("(无)")
    ));
    printer.line(format!("文件名:     {}", name.as_deref().unwrap_or("(无)")));
    printer.line(format!("主干名:     {}", stem.as_deref().unwrap_or("(无)")));
    printer.line(format!(
        "扩展名:     {}",
        suffix.as_deref().unwrap_or("(无)")
    ));
    if !suffixes.is_empty() {
        printer.line(format!("所有扩展名: {}", suffixes.join(" ")));
    }
    printer.line(format!("组件:       {}", parts.join(" / ")));
    Ok(())
}

fn rel(printer: &Printer, path: &str, base: &str) -> ToolResult {
    let path = normalize(path)?;
    let base = normalize(base)?;
    let result = relative_display(&path, &base)?;

    if printer.is_json() {
        printer.data(&json!({
            "action": "rel",
            "path": machine_path(&path),
            "base": machine_path(&base),
            "result": machine_path(Path::new(&result)),
        }));
    } else {
        printer.line(result);
    }
    Ok(())
}

fn join(printer: &Printer, parts: &[String]) -> ToolResult {
    let Some(first) = parts.first() else {
        return Err(FcmdError::data("至少需要一个路径片段"));
    };
    let mut joined = PathBuf::from(first);
    for part in &parts[1..] {
        joined.push(part);
    }
    let result = normalize(&joined.to_string_lossy())?;

    if printer.is_json() {
        let parts: Vec<String> = parts
            .iter()
            .map(|part| machine_path(Path::new(part)))
            .collect();
        printer.data(&json!({
            "action": "join",
            "parts": parts,
            "result": machine_path(&result),
        }));
    } else {
        printer.line(display(&result));
    }
    Ok(())
}

fn kind(printer: &Printer, raw: &str) -> ToolResult {
    // `~` 是相对写法：需要先展开才知道落点，和旧版判定一致。
    let absolute = Path::new(raw).is_absolute();
    let label = if absolute {
        "绝对路径"
    } else {
        "相对路径"
    };

    if printer.is_json() {
        printer.data(&json!({
            "action": "kind",
            "path": machine_path(Path::new(raw)),
            "kind": if absolute { "absolute" } else { "relative" },
        }));
    } else {
        printer.line(label);
    }
    Ok(())
}

fn norm(printer: &Printer, raw: &str) -> ToolResult {
    let result = normalize(raw)?;

    if printer.is_json() {
        printer.data(&json!({
            "action": "norm",
            "input": machine_path(Path::new(raw)),
            "result": machine_path(&result),
        }));
    } else {
        printer.line(display(&result));
    }
    Ok(())
}

fn diff(printer: &Printer, p1: &str, p2: &str) -> ToolResult {
    let p1 = normalize(p1)?;
    let p2 = normalize(p2)?;
    let (common, only1, only2) = path_diff(&p1, &p2);

    if printer.is_json() {
        let as_paths = |items: &[String]| -> Vec<String> {
            items
                .iter()
                .map(|item| machine_path(Path::new(item)))
                .collect()
        };
        printer.data(&json!({
            "action": "diff",
            "p1": machine_path(&p1),
            "p2": machine_path(&p2),
            "common": as_paths(&common),
            "only1": as_paths(&only1),
            "only2": as_paths(&only2),
        }));
        return Ok(());
    }

    printer.line(format!("路径 1: {}", display(&p1)));
    printer.line(format!("路径 2: {}", display(&p2)));
    printer.line(format!(
        "公共前缀: {}",
        if common.is_empty() {
            "(无)".to_string()
        } else {
            common.join(" / ")
        }
    ));
    printer.line(format!(
        "仅路径 1: {}",
        if only1.is_empty() {
            "(无)".to_string()
        } else {
            only1.join(" / ")
        }
    ));
    printer.line(format!(
        "仅路径 2: {}",
        if only2.is_empty() {
            "(无)".to_string()
        } else {
            only2.join(" / ")
        }
    ));
    Ok(())
}

fn normalize(raw: &str) -> Result<PathBuf, FcmdError> {
    let expanded = expand_home(raw)?;
    let absolute = std::path::absolute(&expanded)
        .map_err(|err| FcmdError::failure(format!("无法解析路径 {raw}：{err}")))?;
    Ok(lexical_normalize(&absolute))
}

fn expand_home(raw: &str) -> Result<PathBuf, FcmdError> {
    if raw == "~" {
        return home_dir();
    }
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        return Ok(home_dir()?.join(rest));
    }
    Ok(PathBuf::from(raw))
}

fn home_dir() -> Result<PathBuf, FcmdError> {
    env::var_os("USERPROFILE")
        .or_else(|| env::var_os("HOME"))
        .map(PathBuf::from)
        .ok_or_else(|| FcmdError::data("无法展开 ~：找不到用户目录（USERPROFILE / HOME）"))
}

/// 词法规范化：保留根与前缀，消掉 `.`，回退 `..`；不碰文件系统。
fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => out.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(part) => out.push(part),
        }
    }
    out
}

fn relative_display(path: &Path, base: &Path) -> Result<String, FcmdError> {
    let relative = path.strip_prefix(base).map_err(|_| {
        FcmdError::data(format!(
            "无法计算相对路径：{} 不在 {} 下",
            display(path),
            display(base)
        ))
    })?;
    if relative.as_os_str().is_empty() {
        Ok(".".to_string())
    } else {
        Ok(display(relative))
    }
}

fn path_diff(p1: &Path, p2: &Path) -> (Vec<String>, Vec<String>, Vec<String>) {
    let parts1 = display_components(p1);
    let parts2 = display_components(p2);
    let mut common = Vec::new();
    for (left, right) in parts1.iter().zip(parts2.iter()) {
        if left != right {
            break;
        }
        common.push(left.clone());
    }
    (
        common.clone(),
        parts1[common.len()..].to_vec(),
        parts2[common.len()..].to_vec(),
    )
}

/// 供展示与比较用的组件：Windows 的 `F:` + `\` 合成 `F:\`，Unix 的根保留 `/`。
fn display_components(path: &Path) -> Vec<String> {
    let mut parts = Vec::new();
    let mut anchor = String::new();

    for component in path.components() {
        match component {
            Component::Prefix(prefix) => {
                anchor.push_str(&prefix.as_os_str().to_string_lossy());
            }
            Component::RootDir => {
                if anchor.is_empty() {
                    parts.push(std::path::MAIN_SEPARATOR.to_string());
                } else {
                    anchor.push(std::path::MAIN_SEPARATOR);
                }
            }
            Component::CurDir => {}
            Component::ParentDir => parts.push("..".to_string()),
            Component::Normal(part) => {
                if !anchor.is_empty() {
                    parts.push(std::mem::take(&mut anchor));
                }
                parts.push(part.to_string_lossy().into_owned());
            }
        }
    }

    if !anchor.is_empty() {
        parts.push(anchor);
    }
    parts
}

fn anchor(path: &Path) -> String {
    let mut result = String::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => {
                result.push_str(&prefix.as_os_str().to_string_lossy());
            }
            Component::RootDir => result.push(std::path::MAIN_SEPARATOR),
            _ => break,
        }
    }
    result
}

fn suffixes(name: &str) -> Vec<String> {
    let mut parts = name.split('.');
    let Some(first) = parts.next() else {
        return Vec::new();
    };
    if first.is_empty() {
        return Vec::new();
    }
    parts.map(|part| format!(".{part}")).collect()
}

fn display(path: &Path) -> String {
    path.display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexical_normalize_removes_dot_segments() {
        let path = std::env::temp_dir().join("a/./b/../c");
        let normalized = lexical_normalize(&path);
        assert!(
            normalized.ends_with("a/c"),
            "实际：{}",
            display(&normalized)
        );
        assert!(!normalized.to_string_lossy().contains(".."));
    }

    #[test]
    fn suffixes_match_python_style() {
        assert_eq!(suffixes("archive.tar.gz"), vec![".tar", ".gz"]);
        assert!(suffixes(".bashrc").is_empty());
        assert!(suffixes("noext").is_empty());
    }

    #[test]
    fn relative_path_uses_dot_for_same_directory() {
        let base = std::env::temp_dir();
        assert_eq!(relative_display(&base, &base).unwrap(), ".");
    }

    #[test]
    fn diff_splits_common_prefix() {
        let root = std::env::temp_dir();
        let p1 = root.join("a/b");
        let p2 = root.join("a/c");
        let (common, only1, only2) = path_diff(&p1, &p2);
        assert!(!common.is_empty());
        assert_eq!(only1, vec!["b"]);
        assert_eq!(only2, vec!["c"]);
    }

    #[test]
    fn current_directory_is_absolute() {
        assert!(std::env::current_dir().unwrap().is_absolute());
    }
}
