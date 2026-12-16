//! `fcmd json`：校验、格式化、压缩 JSON。
//!
//! 只做「读进来 → 解析 → 重新序列化」这一件事，字段顺序与数字精度以 serde_json 为准。
//! 大文件走整读：JSON 本身必须完整解析，流式输出在 P0 没有收益。

use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};

use clap::Args;
use fcmd_core::paths::machine_path;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::Serialize;
use serde_json::Value;

pub const NAME: &str = "json";

#[derive(Debug, Args)]
pub struct JsonArgs {
    /// 文件路径；`-` 或省略时读标准输入
    #[arg(value_name = "FILE")]
    pub file: Option<PathBuf>,

    /// 压缩成一行（与 `--check` 互斥）
    #[arg(long, conflicts_with = "check")]
    pub compact: bool,

    /// 只校验，不输出格式化结果
    #[arg(long)]
    pub check: bool,
}

#[derive(Debug, Serialize)]
struct CheckReport {
    source: String,
    valid: bool,
}

#[derive(Debug, Serialize)]
struct FormatReport {
    source: String,
    value: Value,
}

pub fn run(ctx: &Ctx, args: &JsonArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let (source, text) = read_input(args.file.as_deref())?;
    let text = strip_bom(&text);
    let value: Value = serde_json::from_str(text).map_err(|err| {
        FcmdError::data(format!("{source} 不是合法 JSON：{err}"))
            .with_code("json.invalid-syntax")
            .with_hint("检查括号、引号与逗号是否配对完整后重试")
    })?;

    if args.check {
        if printer.is_json() {
            printer.data(&CheckReport {
                source: machine_path(Path::new(&source)),
                valid: true,
            });
        } else {
            printer.ok(format!("{source} 是合法 JSON"));
        }
        return Ok(());
    }

    if printer.is_json() {
        printer.data(&FormatReport {
            source: machine_path(Path::new(&source)),
            value,
        });
        return Ok(());
    }

    let rendered = if args.compact {
        serde_json::to_string(&value)
    } else {
        serde_json::to_string_pretty(&value)
    }
    .map_err(|err| FcmdError::internal(format!("序列化 JSON 失败：{err}")))?;

    let mut out = io::stdout().lock();
    writeln!(out, "{rendered}")
        .and_then(|()| out.flush())
        .map_err(|err| {
            FcmdError::failure(format!("写入输出失败：{err}"))
                .with_code("json.write-failed")
                .with_hint("检查标准输出是否可写后重试")
        })?;
    Ok(())
}

fn read_input(path: Option<&Path>) -> Result<(String, String), FcmdError> {
    match path {
        Some(path) if path != Path::new("-") => {
            let text = std::fs::read_to_string(path).map_err(|err| {
                FcmdError::failure(format!("无法读取 {}：{err}", path.display()))
                    .with_code("json.read-failed")
                    .with_hint("确认文件存在且有读取权限后重试")
            })?;
            Ok((path.display().to_string(), text))
        }
        Some(_) => read_stdin(),
        None => {
            if io::stdin().is_terminal() {
                return Err(
                    FcmdError::data("没有输入：传入一个 FILE，或用 `-` / 管道喂 JSON")
                        .with_code("json.no-input")
                        .with_hint("传入一个文件路径，或用 `-` / 管道传入 JSON"),
                );
            }
            read_stdin()
        }
    }
}

fn read_stdin() -> Result<(String, String), FcmdError> {
    let mut text = String::new();
    io::stdin()
        .lock()
        .read_to_string(&mut text)
        .map_err(|err| {
            FcmdError::failure(format!("读取标准输入失败：{err}"))
                .with_code("json.read-failed")
                .with_hint("检查标准输入是否可读后重试")
        })?;
    Ok(("-".to_string(), text))
}

/// UTF-8 BOM 会让 serde_json 在第一个字符就报错，先剥掉；这是编辑器常见残留。
fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pretty_print_round_trips() {
        let value: Value = serde_json::from_str(r#"{"b":1,"a":[true,null]}"#).unwrap();
        let rendered = serde_json::to_string_pretty(&value).unwrap();
        assert!(rendered.contains("\"a\""));
        assert_eq!(serde_json::from_str::<Value>(&rendered).unwrap(), value);
    }

    #[test]
    fn compact_removes_whitespace() {
        let value: Value = serde_json::from_str("{\n  \"a\": 1\n}").unwrap();
        assert_eq!(serde_json::to_string(&value).unwrap(), r#"{"a":1}"#);
    }

    #[test]
    fn bom_is_stripped() {
        assert_eq!(strip_bom("\u{feff}{\"a\":1}"), "{\"a\":1}");
        assert_eq!(strip_bom("{\"a\":1}"), "{\"a\":1}");
    }

    #[test]
    fn invalid_json_is_data_error() {
        let err = serde_json::from_str::<Value>("{oops")
            .map_err(|e| FcmdError::data(e.to_string()))
            .unwrap_err();
        assert_eq!(err.kind(), "data");
    }
}
