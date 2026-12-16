//! `fcmd xml`：XML 格式化、压缩、XPath 子集提取与良构校验。
//!
//! 零新增依赖，内置严格 XML 子集解析器：支持 XML 声明 / 处理指令、注释、CDATA、
//! 简单 DOCTYPE 跳过、预定义实体与数字字符引用、元素 / 属性 / 文本与混合内容；
//! 不展开自定义实体，不解析命名空间 URI（标签按字面前缀匹配）。
//! XPath 只覆盖旧版 ElementTree 常用子集：子元素 / 后代路径、`*`、位置与属性谓词、
//! 以及 `/@attr` 属性提取。

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use fcmd_core::paths::machine_path;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde_json::json;

use crate::tools::common;
mod format;
mod parser;
mod xpath;

use format::*;
use parser::*;
use xpath::*;

#[cfg(test)]
mod tests;

pub const NAME: &str = "xml";

const MAX_DEPTH: usize = 256;

#[derive(Debug, Args)]
pub struct XmlArgs {
    #[command(subcommand)]
    pub command: XmlCommand,
}

#[derive(Debug, Subcommand)]
pub enum XmlCommand {
    /// 格式化打印 XML（默认缩进 2 空格）
    Pretty {
        /// XML 文件路径；`-` 表示标准输入
        file: PathBuf,
        /// 缩进空格数（默认 2）
        #[arg(long, default_value_t = 2)]
        indent: u8,
    },
    /// 压缩 XML 为单行
    Minify {
        /// XML 文件路径；`-` 表示标准输入
        file: PathBuf,
    },
    /// 按 XPath 子集提取文本或属性值
    Extract {
        /// XML 文件路径；`-` 表示标准输入
        file: PathBuf,
        /// XPath 表达式（如 `.//item/@id` 或 `.//item/title`）
        xpath: String,
    },
    /// 校验 XML 良构性
    Validate {
        /// XML 文件路径；`-` 表示标准输入
        file: PathBuf,
    },
}

pub fn run(ctx: &Ctx, args: &XmlArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);

    match &args.command {
        XmlCommand::Pretty { file, indent } => {
            let (source, root) = read_xml(file)?;
            let result = pretty_xml(&root, *indent as usize);
            if printer.is_json() {
                printer.data(&json!({
                    "action": "pretty",
                    "file": machine_path(Path::new(&source)),
                    "indent": indent,
                    "result": result,
                }));
            } else {
                printer.line(result);
            }
        }
        XmlCommand::Minify { file } => {
            let (source, root) = read_xml(file)?;
            let result = minify_xml(&root);
            if printer.is_json() {
                printer.data(&json!({
                    "action": "minify",
                    "file": machine_path(Path::new(&source)),
                    "result": result,
                }));
            } else {
                printer.line(result);
            }
        }
        XmlCommand::Extract { file, xpath } => {
            let (source, root) = read_xml(file)?;
            let values = extract_xml(&root, xpath)?;
            if printer.is_json() {
                printer.data(&json!({
                    "action": "extract",
                    "file": machine_path(Path::new(&source)),
                    "xpath": xpath,
                    "result": values,
                }));
            } else if values.is_empty() {
                printer.line(format!("无命中: {xpath}"));
            } else {
                for value in values {
                    printer.line(value);
                }
            }
        }
        XmlCommand::Validate { file } => {
            let (source, _root) = read_xml(file)?;
            if printer.is_json() {
                printer.data(&json!({
                    "action": "validate",
                    "file": machine_path(Path::new(&source)),
                    "valid": true,
                }));
            } else {
                printer.line(format!("良构校验通过: {source}"));
            }
        }
    }
    Ok(())
}

fn invalid_xpath(message: impl Into<String>) -> FcmdError {
    FcmdError::data(format!("XPath 语法错误：{}", message.into()))
        .with_code("xml.invalid-xpath")
        .with_hint("支持子元素 / 后代路径、*、位置与属性谓词，以及 /@attr 属性提取")
}

fn read_source(path: &Path) -> Result<(String, String), FcmdError> {
    let (source, text) = common::read_source(path)?;
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    Ok((source, normalized))
}

fn read_xml(path: &Path) -> Result<(String, Element), FcmdError> {
    let (source, text) = read_source(path)?;
    let root = parse_document(&source, &text)?;
    Ok((source, root))
}
