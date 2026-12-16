//! `fcmd yaml`：YAML 取值、顶层键、JSON 转换与语法校验。
//!
//! 只解析单个 YAML 文档；映射里的标量键转成字符串后作为 JSON 对象键，
//! 标签（`!Tag`）保留其底层值，非有限数字无法表示为 JSON 时按数据错误处理。

use std::io::{self, Read};
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use fcmd_core::paths::machine_path;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde_json::{Map, Number as JsonNumber, Value as JsonValue, json};
use serde_yaml_ng::Value as YamlValue;

pub const NAME: &str = "yaml";

#[derive(Debug, Args)]
pub struct YamlArgs {
    #[command(subcommand)]
    pub command: YamlCommand,
}

#[derive(Debug, Subcommand)]
pub enum YamlCommand {
    /// 按点路径取值（数字段可索引数组）
    Get {
        /// YAML 文件路径；`-` 表示标准输入
        file: PathBuf,
        /// 点分路径（如 spec.template.spec.containers.0.image）
        key: String,
    },
    /// 列出顶层键
    Keys {
        /// YAML 文件路径；`-` 表示标准输入
        file: PathBuf,
    },
    /// 转为 JSON 格式化输出
    ToJson {
        /// YAML 文件路径；`-` 表示标准输入
        file: PathBuf,
    },
    /// 语法校验
    Validate {
        /// YAML 文件路径；`-` 表示标准输入
        file: PathBuf,
    },
}

pub fn run(ctx: &Ctx, args: &YamlArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);

    match &args.command {
        YamlCommand::Get { file, key } => {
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
            } else if matches!(json_value, JsonValue::Array(_) | JsonValue::Object(_)) {
                printer.line(pretty_json(&json_value)?);
            } else {
                printer.line(scalar_text(&json_value));
            }
            Ok(())
        }
        YamlCommand::Keys { file } => {
            let (source, document) = read_document(file)?;
            let keys = top_level_keys(&document)?;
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
        YamlCommand::ToJson { file } => {
            let (source, document) = read_document(file)?;
            let json_value = to_json(&document)?;
            if printer.is_json() {
                printer.data(&json!({
                    "action": "to-json",
                    "file": machine_path(Path::new(&source)),
                    "value": json_value,
                }));
            } else {
                printer.line(pretty_json(&json_value)?);
            }
            Ok(())
        }
        YamlCommand::Validate { file } => {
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

fn read_document(path: &Path) -> Result<(String, YamlValue), FcmdError> {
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
    let document: YamlValue = serde_yaml_ng::from_str(text).map_err(|err| {
        FcmdError::data(format!("{source} 不是合法 YAML：{err}"))
            .with_code("yaml.invalid-syntax")
            .with_hint("检查 YAML 缩进、冒号后空格与括号是否配对后重试")
    })?;
    Ok((source, document))
}

fn lookup<'a>(document: &'a YamlValue, key: &str) -> Result<&'a YamlValue, FcmdError> {
    if key.trim().is_empty() {
        return Err(FcmdError::data(
            "路径不能为空：传入点分路径，如 spec.template.spec.containers.0.image",
        )
        .with_code("yaml.invalid-key")
        .with_hint("传入非空的点分路径后重试"));
    }

    let mut current = document;
    for part in key.split('.') {
        if part.is_empty() {
            return Err(FcmdError::data(format!("路径不合法：{key} 含空段"))
                .with_code("yaml.invalid-key")
                .with_hint("去掉路径里的连续点号或首尾点号后重试"));
        }
        match current {
            YamlValue::Mapping(map) => {
                let exact = map.get(YamlValue::String(part.to_string()));
                let found = match exact {
                    Some(value) => value,
                    None => map
                        .iter()
                        .find(|(candidate, _)| mapping_key(candidate).ok().as_deref() == Some(part))
                        .map(|(_, value)| value)
                        .ok_or_else(|| {
                            FcmdError::data(format!("路径不存在: {key}（{part} 未找到）"))
                                .with_code("yaml.missing-key")
                                .with_hint("核对键名与大小写，或用 yaml keys 查看顶层键")
                        })?,
                };
                current = found;
            }
            YamlValue::Sequence(items) => {
                let index = part.parse::<usize>().map_err(|_| {
                    FcmdError::data(format!("路径不合法：{part} 不是数组下标（{key}）"))
                        .with_code("yaml.invalid-key")
                        .with_hint("数组下标必须是非负整数")
                })?;
                current = items.get(index).ok_or_else(|| {
                    FcmdError::data(format!(
                        "数组下标越界: {key}（{part}，长度 {}）",
                        items.len()
                    ))
                    .with_code("yaml.index-out-of-range")
                    .with_hint("检查数组长度与下标后重试")
                })?;
            }
            _ => {
                return Err(FcmdError::data(format!(
                    "路径不存在: {key}（{part} 处不是映射或数组）"
                ))
                .with_code("yaml.missing-key")
                .with_hint("核对路径中每一段是否可继续向下索引"));
            }
        }
    }
    Ok(current)
}

fn top_level_keys(document: &YamlValue) -> Result<Vec<String>, FcmdError> {
    match document {
        YamlValue::Mapping(map) => {
            let mut keys = Vec::with_capacity(map.len());
            for (candidate, _) in map {
                let key = mapping_key(candidate)?;
                if keys.contains(&key) {
                    return Err(FcmdError::data(format!(
                        "YAML 映射键重复（转换为字符串后为 {key}）"
                    ))
                    .with_code("yaml.duplicate-key")
                    .with_hint("删除或合并重复的映射键后重试"));
                }
                keys.push(key);
            }
            Ok(keys)
        }
        YamlValue::Null => Ok(Vec::new()),
        _ => Err(FcmdError::data("顶层不是映射，无法列出键")
            .with_code("yaml.not-mapping")
            .with_hint("传入顶层为映射的 YAML 文档")),
    }
}

fn to_json(value: &YamlValue) -> Result<JsonValue, FcmdError> {
    match value {
        YamlValue::Null => Ok(JsonValue::Null),
        YamlValue::Bool(flag) => Ok(JsonValue::Bool(*flag)),
        YamlValue::Number(number) => number_to_json(number).map(JsonValue::Number),
        YamlValue::String(text) => Ok(JsonValue::String(text.clone())),
        YamlValue::Sequence(items) => items
            .iter()
            .map(to_json)
            .collect::<Result<Vec<_>, FcmdError>>()
            .map(JsonValue::Array),
        YamlValue::Mapping(map) => {
            let mut object = Map::with_capacity(map.len());
            for (candidate, item) in map {
                let key = mapping_key(candidate)?;
                if object.contains_key(&key) {
                    return Err(FcmdError::data(format!(
                        "YAML 映射键重复（转换为字符串后为 {key}）"
                    ))
                    .with_code("yaml.duplicate-key")
                    .with_hint("删除或合并重复的映射键后重试"));
                }
                object.insert(key, to_json(item)?);
            }
            Ok(JsonValue::Object(object))
        }
        YamlValue::Tagged(tagged) => to_json(&tagged.value),
    }
}

fn mapping_key(key: &YamlValue) -> Result<String, FcmdError> {
    match key {
        YamlValue::String(text) => Ok(text.clone()),
        YamlValue::Null => Ok("null".to_string()),
        YamlValue::Bool(flag) => Ok(flag.to_string()),
        YamlValue::Number(number) => number_to_json(number).map(|rendered| rendered.to_string()),
        YamlValue::Tagged(tagged) => mapping_key(&tagged.value),
        YamlValue::Sequence(_) | YamlValue::Mapping(_) => {
            Err(FcmdError::data("YAML 映射键必须是标量")
                .with_code("yaml.invalid-key")
                .with_hint("把映射键改为字符串、数字或布尔标量"))
        }
    }
}

fn number_to_json(number: &serde_yaml_ng::Number) -> Result<JsonNumber, FcmdError> {
    if let Some(value) = number.as_i64() {
        return Ok(JsonNumber::from(value));
    }
    if let Some(value) = number.as_u64() {
        return Ok(JsonNumber::from(value));
    }
    if let Some(value) = number.as_f64() {
        if let Some(rendered) = JsonNumber::from_f64(value) {
            return Ok(rendered);
        }
        return Err(
            FcmdError::data(format!("YAML 中的非有限数字无法转换为 JSON：{value}"))
                .with_code("yaml.non-finite-number")
                .with_hint("把非有限数字改为有限数值或字符串后重试"),
        );
    }
    Err(FcmdError::data("不支持的 YAML 数字")
        .with_code("yaml.unsupported-number")
        .with_hint("改用标准整数或浮点数后重试"))
}

fn pretty_json(value: &JsonValue) -> Result<String, FcmdError> {
    serde_json::to_string_pretty(value)
        .map_err(|err| FcmdError::internal(format!("序列化 JSON 失败：{err}")))
}

fn scalar_text(value: &JsonValue) -> String {
    match value {
        JsonValue::Null => "null".to_string(),
        JsonValue::String(text) => text.clone(),
        JsonValue::Bool(flag) => flag.to_string(),
        JsonValue::Number(number) => number.to_string(),
        JsonValue::Array(_) | JsonValue::Object(_) => {
            pretty_json(value).unwrap_or_else(|_| "无法格式化该值".to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> YamlValue {
        serde_yaml_ng::from_str(
            r#"
name: demo
items:
  - id: 1
    tags: [a, b]
  - id: 2
spec:
  replicas: 3
  80: http
flag: true
nothing: null
"#,
        )
        .unwrap()
    }

    #[test]
    fn lookup_walks_mappings_arrays_and_scalar_keys() {
        let document = sample();
        assert_eq!(
            lookup(&document, "name").unwrap(),
            &YamlValue::String("demo".into())
        );
        assert_eq!(
            lookup(&document, "items.0.id").unwrap(),
            &YamlValue::Number(1.into())
        );
        assert_eq!(
            lookup(&document, "spec.80").unwrap(),
            &YamlValue::String("http".into())
        );
        assert!(lookup(&document, "items.9").is_err());
        assert!(lookup(&document, "items.name").is_err());
        assert!(lookup(&document, "name.nested").is_err());
        assert!(lookup(&document, "a..b").is_err());
        assert!(lookup(&document, "").is_err());
    }

    #[test]
    fn list_and_convert_values_to_json() {
        let document = sample();
        let keys = top_level_keys(&document).unwrap();
        assert_eq!(
            keys,
            ["name", "items", "spec", "flag", "nothing"].map(String::from)
        );
        let json = to_json(&document).unwrap();
        assert_eq!(json["name"], "demo");
        assert_eq!(json["items"][0]["tags"][1], "b");
        assert_eq!(json["spec"]["80"], "http");
        assert_eq!(json["flag"], true);
        assert_eq!(json["nothing"], JsonValue::Null);
    }

    #[test]
    fn tags_are_transparent_and_non_scalar_keys_rejected() {
        let document: YamlValue = serde_yaml_ng::from_str("value: !Thing x\n").unwrap();
        assert_eq!(to_json(&document).unwrap()["value"], "x");

        let document: YamlValue = serde_yaml_ng::from_str("[a, b]: value\n").unwrap();
        let err = to_json(&document).unwrap_err();
        assert_eq!(err.kind(), "data");
    }

    #[test]
    fn non_finite_numbers_are_data_errors() {
        let document: YamlValue = serde_yaml_ng::from_str("value: .nan\n").unwrap();
        let err = to_json(&document).unwrap_err();
        assert_eq!(err.kind(), "data");
        assert!(err.to_string().contains("非有限数字"));
    }

    #[test]
    fn keys_require_top_level_mapping_or_empty_document() {
        let document: YamlValue = serde_yaml_ng::from_str("").unwrap();
        assert!(top_level_keys(&document).unwrap().is_empty());
        let document: YamlValue = serde_yaml_ng::from_str("- a\n- b\n").unwrap();
        assert_eq!(top_level_keys(&document).unwrap_err().kind(), "data");
    }

    #[test]
    fn number_rendering_handles_integers_and_floats() {
        assert_eq!(
            number_to_json(&serde_yaml_ng::Number::from(3i64))
                .unwrap()
                .to_string(),
            "3"
        );
        assert_eq!(
            number_to_json(&serde_yaml_ng::Number::from(-2.5))
                .unwrap()
                .to_string(),
            "-2.5"
        );
    }
}
