//! `fcmd toml`：TOML 取值、顶层键、JSON 格式化与语法校验。
//!
//! `format` 沿用旧版语义：把 TOML 文档转成 JSON 缩进输出，而不是重排 TOML。
//! 这样不会丢注释，也不会因为序列化改变键顺序。

use std::io::{self, Read};
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use fcmd_core::paths::machine_path;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde_json::json;

pub const NAME: &str = "toml";

#[derive(Debug, Args)]
pub struct TomlArgs {
    #[command(subcommand)]
    pub command: TomlCommand,
}

#[derive(Debug, Subcommand)]
pub enum TomlCommand {
    /// 按点路径取值
    Get {
        /// TOML 文件路径；`-` 表示标准输入
        file: PathBuf,
        /// 点分路径（如 project.name）
        key: String,
    },
    /// 列出顶层键
    Keys {
        /// TOML 文件路径；`-` 表示标准输入
        file: PathBuf,
    },
    /// 转为 JSON 格式化输出
    Format {
        /// TOML 文件路径；`-` 表示标准输入
        file: PathBuf,
    },
    /// 语法校验
    Validate {
        /// TOML 文件路径；`-` 表示标准输入
        file: PathBuf,
    },
}

pub fn run(ctx: &Ctx, args: &TomlArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);

    match &args.command {
        TomlCommand::Get { file, key } => {
            let (source, document) = read_document(file)?;
            let value = lookup(&document, key)?;
            let json_value = to_json(value)?;
            if printer.is_json() {
                printer.data(&json!({
                    "action": "get",
                    "file": machine_path(Path::new(&source)),
                    "key": key,
                    "value": json_value,
                }));
            } else if matches!(value, toml::Value::Table(_) | toml::Value::Array(_)) {
                printer.line(pretty_json(&json_value)?);
            } else {
                printer.line(scalar_text(value));
            }
            Ok(())
        }
        TomlCommand::Keys { file } => {
            let (source, document) = read_document(file)?;
            let keys = document
                .as_table()
                .map(|table| table.keys().cloned().collect::<Vec<_>>())
                .unwrap_or_default();
            if printer.is_json() {
                printer.data(&json!({
                    "action": "keys",
                    "file": machine_path(Path::new(&source)),
                    "keys": keys,
                }));
            } else if keys.is_empty() {
                printer.line("无顶层键");
            } else {
                for key in keys {
                    printer.line(key);
                }
            }
            Ok(())
        }
        TomlCommand::Format { file } => {
            let (source, document) = read_document(file)?;
            let json_value = to_json(&document)?;
            if printer.is_json() {
                printer.data(&json!({
                    "action": "format",
                    "file": machine_path(Path::new(&source)),
                    "value": json_value,
                }));
            } else {
                printer.line(pretty_json(&json_value)?);
            }
            Ok(())
        }
        TomlCommand::Validate { file } => {
            let (source, _document) = read_document(file)?;
            if printer.is_json() {
                printer.data(&json!({
                    "action": "validate",
                    "file": machine_path(Path::new(&source)),
                    "valid": true,
                }));
            } else {
                printer.line(format!("语法校验通过: {source}"));
            }
            Ok(())
        }
    }
}

fn read_document(path: &Path) -> Result<(String, toml::Value), FcmdError> {
    let (source, text) = if path == Path::new("-") {
        let mut text = String::new();
        io::stdin()
            .lock()
            .read_to_string(&mut text)
            .map_err(|err| FcmdError::failure(format!("读取标准输入失败：{err}")))?;
        ("-".to_string(), text)
    } else {
        let text = std::fs::read_to_string(path)
            .map_err(|err| FcmdError::failure(format!("无法读取 {}：{err}", path.display())))?;
        (path.display().to_string(), text)
    };

    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let document: toml::Value = toml::from_str(text).map_err(|err| {
        FcmdError::data(format!("{source} 不是合法 TOML：{err}"))
            .with_code("toml.invalid-syntax")
            .with_hint("检查表头、键名与引号是否完整后重试")
    })?;
    Ok((source, document))
}

fn lookup<'a>(document: &'a toml::Value, key: &str) -> Result<&'a toml::Value, FcmdError> {
    if key.is_empty() {
        return Err(FcmdError::data("键不能为空：传入点分路径，如 project.name")
            .with_code("toml.invalid-key")
            .with_hint("传入非空的点分路径后重试"));
    }

    let mut current = document;
    for part in key.split('.') {
        let table = current.as_table().ok_or_else(|| {
            FcmdError::data(format!("键不存在: {key}（{part} 处不是表）"))
                .with_code("toml.missing-key")
                .with_hint("核对路径中每一段是否可继续向下索引")
        })?;
        current = table.get(part).ok_or_else(|| {
            FcmdError::data(format!("键不存在: {key}（{part} 未找到）"))
                .with_code("toml.missing-key")
                .with_hint("核对键名与大小写，或用 toml keys 查看顶层键")
        })?;
    }
    Ok(current)
}

fn to_json(value: &toml::Value) -> Result<serde_json::Value, FcmdError> {
    // `toml::Value` 的 Datetime 走 serde 会变成 `{"$__toml_private_datetime": ...}`，
    // 这不是用户能消费的 JSON；这里逐值转换，把日期时间稳定成字符串。
    match value {
        toml::Value::String(text) => Ok(json!(text)),
        toml::Value::Integer(number) => Ok(json!(number)),
        toml::Value::Float(number) => Ok(json!(number)),
        toml::Value::Boolean(flag) => Ok(json!(flag)),
        toml::Value::Datetime(datetime) => Ok(json!(datetime.to_string())),
        toml::Value::Array(items) => {
            let values = items
                .iter()
                .map(to_json)
                .collect::<Result<Vec<_>, FcmdError>>()?;
            Ok(serde_json::Value::Array(values))
        }
        toml::Value::Table(table) => {
            let mut object = serde_json::Map::with_capacity(table.len());
            for (key, item) in table {
                object.insert(key.clone(), to_json(item)?);
            }
            Ok(serde_json::Value::Object(object))
        }
    }
}

fn pretty_json(value: &serde_json::Value) -> Result<String, FcmdError> {
    serde_json::to_string_pretty(value)
        .map_err(|err| FcmdError::internal(format!("序列化 JSON 失败：{err}")))
}

fn scalar_text(value: &toml::Value) -> String {
    match value {
        toml::Value::String(text) => text.clone(),
        toml::Value::Integer(number) => number.to_string(),
        toml::Value::Float(number) => number.to_string(),
        toml::Value::Boolean(flag) => flag.to_string(),
        toml::Value::Datetime(datetime) => datetime.to_string(),
        toml::Value::Array(_) | toml::Value::Table(_) => to_json(value)
            .and_then(|json| pretty_json(&json))
            .unwrap_or_else(|_| "无法格式化该值".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> toml::Value {
        toml::from_str(
            r#"
            title = "fcmd"
            [project]
            name = "fcmd"
            versions = [1, 2]
        "#,
        )
        .unwrap()
    }

    #[test]
    fn lookup_walks_dotted_paths() {
        let document = sample();
        assert_eq!(
            lookup(&document, "project.name").unwrap().as_str(),
            Some("fcmd")
        );
        assert!(lookup(&document, "project.missing").is_err());
        assert!(lookup(&document, "title.nested").is_err());
    }

    #[test]
    fn scalar_text_renders_primitives() {
        assert_eq!(scalar_text(&toml::Value::String("x".into())), "x");
        assert_eq!(scalar_text(&toml::Value::Integer(3)), "3");
        assert_eq!(scalar_text(&toml::Value::Boolean(true)), "true");
    }

    #[test]
    fn to_json_converts_nested_values() {
        let json = to_json(&sample()).unwrap();
        assert_eq!(json["project"]["name"], "fcmd");
        assert_eq!(json["project"]["versions"][1], 2);
    }

    #[test]
    fn datetime_becomes_a_string_not_a_private_map() {
        let document: toml::Value = toml::from_str("d = 1979-05-27T07:32:00Z").unwrap();
        let json = to_json(&document).unwrap();
        assert_eq!(json["d"], "1979-05-27T07:32:00Z");
    }

    #[test]
    fn invalid_toml_is_data_error() {
        let err = toml::from_str::<toml::Value>("[project\nname = 1")
            .map_err(|error| FcmdError::data(error.to_string()))
            .unwrap_err();
        assert_eq!(err.kind(), "data");
    }
}
