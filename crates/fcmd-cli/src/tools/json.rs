//! `fcmd json`：校验、格式化、压缩与点路径查询 JSON。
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

    /// 按点路径查询值；数组用数字下标（如 data.items.0）
    #[arg(long, value_name = "PATH", conflicts_with = "check")]
    pub get: Option<String>,

    /// 缩进空格数（0..=16，默认 2；与 `--compact` 互斥）
    #[arg(
        long,
        value_name = "N",
        value_parser = clap::value_parser!(u8).range(0..=16),
        conflicts_with = "compact"
    )]
    pub indent: Option<u8>,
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

#[derive(Debug, Serialize)]
struct GetReport<'a> {
    action: &'static str,
    source: String,
    path: &'a str,
    value: &'a Value,
}

pub fn run(ctx: &Ctx, args: &JsonArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let indent = usize::from(args.indent.unwrap_or(2));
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

    if let Some(path) = args.get.as_deref() {
        let selected = lookup_path(&value, path)?;
        if printer.is_json() {
            printer.data(&GetReport {
                action: "get",
                source: machine_path(Path::new(&source)),
                path,
                value: selected,
            });
        } else {
            let rendered = if matches!(selected, Value::Array(_) | Value::Object(_)) {
                render_value(selected, args.compact, indent)?
            } else {
                scalar_text(selected)
            };
            write_rendered(&rendered)?;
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

    let rendered = render_value(&value, args.compact, indent)?;
    write_rendered(&rendered)?;
    Ok(())
}

fn lookup_path<'a>(root: &'a Value, path: &str) -> Result<&'a Value, FcmdError> {
    if path.is_empty() {
        return Err(invalid_path("路径不能为空：传入点路径，如 data.items.0"));
    }

    let mut current = root;
    for part in path.split('.') {
        if part.is_empty() {
            return Err(invalid_path(format!("路径包含空段: {path}")));
        }
        current = match current {
            Value::Object(map) => map
                .get(part)
                .ok_or_else(|| missing_path(path, format!("{part} 未找到")))?,
            Value::Array(items) => {
                if !part.bytes().all(|byte| byte.is_ascii_digit()) {
                    return Err(invalid_path(format!("数组下标必须是非负整数: {part}")));
                }
                let index: usize = part
                    .parse()
                    .map_err(|_| invalid_path(format!("数组下标超出范围: {part}")))?;
                items
                    .get(index)
                    .ok_or_else(|| missing_path(path, format!("下标 {index} 越界")))?
            }
            _ => {
                return Err(missing_path(path, format!("{part} 处不是对象或数组")));
            }
        };
    }
    Ok(current)
}

fn invalid_path(message: impl Into<String>) -> FcmdError {
    FcmdError::data(message)
        .with_code("json.invalid-path")
        .with_hint("点路径用 . 分段，数组下标写非负整数，如 data.items.0")
}

fn missing_path(path: &str, detail: String) -> FcmdError {
    FcmdError::data(format!("路径不存在: {path}（{detail}）"))
        .with_code("json.missing-path")
        .with_hint("核对键名大小写与数组下标，或去掉 --get 查看完整文档")
}

fn render_value(value: &Value, compact: bool, indent: usize) -> Result<String, FcmdError> {
    if compact {
        return serde_json::to_string(value)
            .map_err(|err| FcmdError::internal(format!("序列化 JSON 失败：{err}")));
    }
    let spaces = vec![b' '; indent];
    let formatter = serde_json::ser::PrettyFormatter::with_indent(&spaces);
    let mut buffer = Vec::new();
    let mut serializer = serde_json::Serializer::with_formatter(&mut buffer, formatter);
    value
        .serialize(&mut serializer)
        .map_err(|err| FcmdError::internal(format!("序列化 JSON 失败：{err}")))?;
    String::from_utf8(buffer)
        .map_err(|err| FcmdError::internal(format!("JSON 序列化结果不是 UTF-8：{err}")))
}

fn scalar_text(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn write_rendered(rendered: &str) -> Result<(), FcmdError> {
    let mut out = io::stdout().lock();
    writeln!(out, "{rendered}")
        .and_then(|()| out.flush())
        .map_err(|err| {
            FcmdError::failure(format!("写入输出失败：{err}"))
                .with_code("json.write-failed")
                .with_hint("检查标准输出是否可写后重试")
        })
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

    #[test]
    fn lookup_walks_objects_and_arrays() {
        let value: Value =
            serde_json::from_str(r#"{"data":{"items":[{"name":"a"},{"name":"b"}]}}"#).unwrap();
        let selected = lookup_path(&value, "data.items.1.name").unwrap();
        assert_eq!(selected, "b");

        let array = lookup_path(&value, "data.items").unwrap();
        assert!(array.is_array());
    }

    #[test]
    fn lookup_reports_missing_and_invalid_paths() {
        let value: Value = serde_json::from_str(r#"{"data":{"items":[1]}}"#).unwrap();

        let missing = lookup_path(&value, "data.nope").unwrap_err();
        assert_eq!(missing.kind(), "data");
        assert_eq!(missing.code(), Some("json.missing-path"));

        let out_of_range = lookup_path(&value, "data.items.2").unwrap_err();
        assert_eq!(out_of_range.code(), Some("json.missing-path"));

        let empty = lookup_path(&value, "").unwrap_err();
        assert_eq!(empty.code(), Some("json.invalid-path"));

        let bad_segment = lookup_path(&value, "data..items").unwrap_err();
        assert_eq!(bad_segment.code(), Some("json.invalid-path"));

        let bad_index = lookup_path(&value, "data.items.first").unwrap_err();
        assert_eq!(bad_index.code(), Some("json.invalid-path"));
    }

    #[test]
    fn render_value_honors_indent_and_compact() {
        let value: Value = serde_json::from_str(r#"{"a":{"b":1}}"#).unwrap();
        let pretty = render_value(&value, false, 4).unwrap();
        assert!(pretty.contains("\n    \"a\""), "实际输出：{pretty}");
        assert!(pretty.contains("\n        \"b\""), "实际输出：{pretty}");
        let compact = render_value(&value, true, 4).unwrap();
        assert_eq!(compact, r#"{"a":{"b":1}}"#);
    }

    #[test]
    fn scalar_text_prints_bare_values() {
        assert_eq!(scalar_text(&Value::String("hi".into())), "hi");
        assert_eq!(scalar_text(&Value::Bool(true)), "true");
        assert_eq!(scalar_text(&Value::Null), "null");
        assert_eq!(scalar_text(&serde_json::json!(42)), "42");
    }

    #[test]
    fn object_keys_render_in_sorted_order() {
        let value: Value = serde_json::from_str(r#"{"b":1,"a":2}"#).unwrap();
        assert_eq!(render_value(&value, true, 2).unwrap(), r#"{"a":2,"b":1}"#);
    }
}
