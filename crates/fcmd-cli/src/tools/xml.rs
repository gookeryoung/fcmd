//! `fcmd xml`：XML 格式化、压缩、XPath 子集提取与良构校验。
//!
//! 零新增依赖，内置严格 XML 子集解析器：支持 XML 声明 / 处理指令、注释、CDATA、
//! 简单 DOCTYPE 跳过、预定义实体与数字字符引用、元素 / 属性 / 文本与混合内容；
//! 不展开自定义实体，不解析命名空间 URI（标签按字面前缀匹配）。
//! XPath 只覆盖旧版 ElementTree 常用子集：子元素 / 后代路径、`*`、位置与属性谓词、
//! 以及 `/@attr` 属性提取。

use std::collections::HashSet;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use fcmd_core::paths::machine_path;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde_json::json;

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
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    Ok((source, normalized))
}

fn read_xml(path: &Path) -> Result<(String, Element), FcmdError> {
    let (source, text) = read_source(path)?;
    let root = parse_document(&source, &text)?;
    Ok((source, root))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Element {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<Node>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Node {
    Element(Element),
    Text(String),
}

impl Element {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(candidate, _)| candidate == name)
            .map(|(_, value)| value.as_str())
    }

    fn child_elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|node| match node {
            Node::Element(child) => Some(child),
            Node::Text(_) => None,
        })
    }

    fn direct_text(&self) -> Option<&str> {
        match self.children.first() {
            Some(Node::Text(text)) => Some(text.as_str()),
            _ => None,
        }
    }
}

fn is_name_start(ch: char) -> bool {
    ch.is_alphabetic() || ch == '_' || ch == ':'
}

fn is_name_char(ch: char) -> bool {
    is_name_start(ch) || ch.is_numeric() || matches!(ch, '.' | '-' | '\u{b7}')
}

fn is_valid_xml_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    is_name_start(first) && chars.all(is_name_char)
}

fn is_xml_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x09 | 0x0A | 0x0D | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF
    )
}

fn parse_document(source: &str, input: &str) -> Result<Element, FcmdError> {
    let mut parser = Parser::new(source, input);
    if let Some((pos, ch)) = input.char_indices().find(|(_, ch)| !is_xml_char(*ch)) {
        return Err(parser.err_at(pos, format!("包含非法 XML 字符 U+{:04X}", ch as u32)));
    }
    parser.parse_document()
}

struct Parser<'a> {
    source: &'a str,
    input: &'a str,
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(source: &'a str, input: &'a str) -> Self {
        Self {
            source,
            input,
            pos: 0,
        }
    }

    fn rest(&self) -> &'a str {
        &self.input[self.pos..]
    }

    fn starts_with(&self, text: &str) -> bool {
        self.rest().starts_with(text)
    }

    fn advance(&mut self, bytes: usize) {
        self.pos += bytes;
    }

    fn err_at(&self, pos: usize, message: impl Into<String>) -> FcmdError {
        let prefix = &self.input[..pos.min(self.input.len())];
        let line = prefix.matches('\n').count() + 1;
        let column = prefix.rsplit('\n').next().unwrap_or("").chars().count() + 1;
        FcmdError::data(format!(
            "{} 不是合法 XML（第 {line} 行第 {column} 列）：{}",
            self.source,
            message.into()
        ))
        .with_code("xml.invalid-syntax")
        .with_hint("检查标签闭合、属性引号与实体引用后重试")
    }

    fn err(&self, message: impl Into<String>) -> FcmdError {
        self.err_at(self.pos, message)
    }

    fn skip_whitespace(&mut self) {
        let trimmed = self.rest().trim_start_matches([' ', '\t', '\n']);
        let consumed = self.rest().len() - trimmed.len();
        self.advance(consumed);
    }

    fn parse_document(&mut self) -> Result<Element, FcmdError> {
        self.skip_prolog()?;
        if self.pos >= self.input.len() {
            return Err(self.err("缺少根元素"));
        }
        if !self.starts_with("<") || self.starts_with("</") || self.starts_with("<!") {
            return Err(self.err("根元素之前存在非空白文本"));
        }
        let root = self.parse_element(0)?;
        self.skip_misc_after_root()?;
        if self.pos < self.input.len() {
            return Err(self.err("根元素之后存在多余内容"));
        }
        Ok(root)
    }

    fn skip_prolog(&mut self) -> Result<(), FcmdError> {
        loop {
            self.skip_whitespace();
            if self.starts_with("<!--") {
                self.skip_comment()?;
            } else if self.starts_with("<?") {
                self.skip_processing_instruction()?;
            } else if self.starts_with("<!DOCTYPE") {
                self.skip_doctype()?;
            } else {
                return Ok(());
            }
        }
    }

    fn skip_misc_after_root(&mut self) -> Result<(), FcmdError> {
        loop {
            self.skip_whitespace();
            if self.starts_with("<!--") {
                self.skip_comment()?;
            } else if self.starts_with("<?") {
                self.skip_processing_instruction()?;
            } else {
                return Ok(());
            }
        }
    }

    fn skip_comment(&mut self) -> Result<(), FcmdError> {
        self.advance(4);
        let body_start = self.pos;
        let Some(end) = self.rest().find("-->") else {
            return Err(self.err("注释未闭合"));
        };
        if self.input[body_start..body_start + end].contains("--") {
            return Err(self.err_at(body_start, "注释中不能包含 --"));
        }
        self.advance(end + 3);
        Ok(())
    }

    fn skip_processing_instruction(&mut self) -> Result<(), FcmdError> {
        self.advance(2);
        let Some(end) = self.rest().find("?>") else {
            return Err(self.err("处理指令未闭合"));
        };
        self.advance(end + 2);
        Ok(())
    }

    fn skip_doctype(&mut self) -> Result<(), FcmdError> {
        self.advance("<!DOCTYPE".len());
        let mut bracket_depth = 0usize;
        let mut quote = None;
        while let Some(ch) = self.rest().chars().next() {
            self.advance(ch.len_utf8());
            if let Some(active) = quote {
                if ch == active {
                    quote = None;
                }
                continue;
            }
            match ch {
                '"' | '\'' => quote = Some(ch),
                '[' => bracket_depth += 1,
                ']' => {
                    if bracket_depth == 0 {
                        return Err(self.err("DOCTYPE 中出现多余的 ]"));
                    }
                    bracket_depth -= 1;
                }
                '>' if bracket_depth == 0 => return Ok(()),
                _ => {}
            }
        }
        Err(self.err("DOCTYPE 未闭合"))
    }

    fn parse_name(&mut self) -> Result<String, FcmdError> {
        let start = self.pos;
        let Some(first) = self.rest().chars().next() else {
            return Err(self.err("缺少名称"));
        };
        if !is_name_start(first) {
            return Err(self.err("标签或属性名不合法"));
        }
        self.advance(first.len_utf8());
        while let Some(ch) = self.rest().chars().next() {
            if !is_name_char(ch) {
                break;
            }
            self.advance(ch.len_utf8());
        }
        Ok(self.input[start..self.pos].to_string())
    }

    fn parse_element(&mut self, depth: usize) -> Result<Element, FcmdError> {
        if depth > MAX_DEPTH {
            return Err(self.err(format!("元素嵌套超过上限 {MAX_DEPTH} 层")));
        }
        if !self.starts_with("<") || self.starts_with("</") {
            return Err(self.err("预期元素起始标签"));
        }
        self.advance(1);
        let name = self.parse_name()?;
        let mut attrs = Vec::new();

        loop {
            self.skip_whitespace();
            if self.starts_with("/>") {
                self.advance(2);
                return Ok(Element {
                    name,
                    attrs,
                    children: Vec::new(),
                });
            }
            if self.starts_with(">") {
                self.advance(1);
                break;
            }
            if self.pos >= self.input.len() {
                return Err(self.err(format!("起始标签 <{name}> 未闭合")));
            }
            let attr_name = self.parse_name()?;
            if attrs.iter().any(|(existing, _)| existing == &attr_name) {
                return Err(self.err(format!("元素 <{name}> 存在重复属性 {attr_name}")));
            }
            self.skip_whitespace();
            if !self.starts_with("=") {
                return Err(self.err(format!("属性 {attr_name} 缺少 =")));
            }
            self.advance(1);
            self.skip_whitespace();
            let quote = match self.rest().chars().next() {
                Some('"') => '"',
                Some('\'') => '\'',
                _ => return Err(self.err(format!("属性 {attr_name} 的值必须用引号包裹"))),
            };
            self.advance(1);
            let value_start = self.pos;
            while let Some(ch) = self.rest().chars().next() {
                if ch == quote {
                    break;
                }
                if ch == '<' {
                    return Err(self.err("属性值中不能包含 <"));
                }
                self.advance(ch.len_utf8());
            }
            let raw_value = &self.input[value_start..self.pos];
            if !self.starts_with(&quote.to_string()) {
                return Err(self.err(format!("属性 {attr_name} 的引号未闭合")));
            }
            let value = decode_entities(raw_value, self, value_start)?;
            self.advance(1);
            attrs.push((attr_name, value));
        }

        let mut children = Vec::new();
        loop {
            if self.pos >= self.input.len() {
                return Err(self.err(format!("元素 <{name}> 未闭合")));
            }
            if self.starts_with("</") {
                self.advance(2);
                let close_name = self.parse_name()?;
                self.skip_whitespace();
                if !self.starts_with(">") {
                    return Err(self.err(format!("结束标签 </{close_name}> 缺少 >")));
                }
                self.advance(1);
                if close_name != name {
                    return Err(self.err(format!("标签不匹配：<{name}> 与 </{close_name}>")));
                }
                return Ok(Element {
                    name,
                    attrs,
                    children,
                });
            }
            if self.starts_with("<!--") {
                self.skip_comment()?;
                continue;
            }
            if self.starts_with("<![CDATA[") {
                let text = self.parse_cdata()?;
                push_text(&mut children, text);
                continue;
            }
            if self.starts_with("<?") {
                self.skip_processing_instruction()?;
                continue;
            }
            if self.starts_with("<!") {
                return Err(self.err("元素内容中不支持 DOCTYPE 或其他声明"));
            }
            if self.starts_with("<") {
                let child = self.parse_element(depth + 1)?;
                children.push(Node::Element(child));
                continue;
            }
            let text_start = self.pos;
            let next_tag = self.rest().find('<').unwrap_or(self.rest().len());
            self.advance(next_tag);
            let raw_text = &self.input[text_start..self.pos];
            if raw_text.contains("]]>") {
                return Err(self.err_at(text_start, "文本中不能出现 ]]>"));
            }
            let text = decode_entities(raw_text, self, text_start)?;
            push_text(&mut children, text);
        }
    }

    fn parse_cdata(&mut self) -> Result<String, FcmdError> {
        self.advance("<![CDATA[".len());
        let start = self.pos;
        let Some(end) = self.rest().find("]]>") else {
            return Err(self.err_at(start, "CDATA 未闭合"));
        };
        let text = self.input[start..start + end].to_string();
        self.advance(end + 3);
        Ok(text)
    }
}

fn push_text(children: &mut Vec<Node>, text: String) {
    if text.is_empty() {
        return;
    }
    if let Some(Node::Text(existing)) = children.last_mut() {
        existing.push_str(&text);
    } else {
        children.push(Node::Text(text));
    }
}

fn decode_entities(raw: &str, parser: &Parser<'_>, base_pos: usize) -> Result<String, FcmdError> {
    let mut out = String::with_capacity(raw.len());
    let mut index = 0;
    while let Some(relative) = raw[index..].find('&') {
        let amp = index + relative;
        out.push_str(&raw[index..amp]);
        let Some(semicolon_relative) = raw[amp + 1..].find(';') else {
            return Err(parser.err_at(base_pos + amp, "实体引用缺少分号"));
        };
        let semicolon = amp + 1 + semicolon_relative;
        let entity = &raw[amp + 1..semicolon];
        let ch = match entity {
            "lt" => '<',
            "gt" => '>',
            "amp" => '&',
            "quot" => '"',
            "apos" => '\'',
            "" => return Err(parser.err_at(base_pos + amp, "实体引用为空")),
            numeric if numeric.starts_with("#x") || numeric.starts_with("#X") => {
                let digits = &numeric[2..];
                if digits.is_empty() {
                    return Err(parser.err_at(base_pos + amp, "十六进制字符引用为空"));
                }
                let code = u32::from_str_radix(digits, 16).map_err(|_| {
                    parser.err_at(base_pos + amp, format!("字符引用不合法：&{entity};"))
                })?;
                numeric_char(parser, base_pos + amp, entity, code)?
            }
            numeric if numeric.starts_with('#') => {
                let digits = &numeric[1..];
                if digits.is_empty() {
                    return Err(parser.err_at(base_pos + amp, "十进制字符引用为空"));
                }
                let code = digits.parse::<u32>().map_err(|_| {
                    parser.err_at(base_pos + amp, format!("字符引用不合法：&{entity};"))
                })?;
                numeric_char(parser, base_pos + amp, entity, code)?
            }
            other => {
                return Err(parser.err_at(
                    base_pos + amp,
                    format!("未知实体引用 &{other};（不展开自定义实体）"),
                ));
            }
        };
        out.push(ch);
        index = semicolon + 1;
    }
    out.push_str(&raw[index..]);
    Ok(out)
}

fn numeric_char(
    parser: &Parser<'_>,
    pos: usize,
    entity: &str,
    code: u32,
) -> Result<char, FcmdError> {
    let ch = char::from_u32(code)
        .ok_or_else(|| parser.err_at(pos, format!("字符引用超出 Unicode 范围：&{entity};")))?;
    if !is_xml_char(ch) {
        return Err(parser.err_at(pos, format!("字符引用不是合法 XML 字符：&{entity};")));
    }
    Ok(ch)
}

fn escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\r' => out.push_str("&#13;"),
            _ => out.push(ch),
        }
    }
    out
}

fn escape_attr(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            '\t' => out.push_str("&#9;"),
            _ => out.push(ch),
        }
    }
    out
}

fn write_open_start(element: &Element, out: &mut String) {
    out.push('<');
    out.push_str(&element.name);
    for (name, value) in &element.attrs {
        out.push(' ');
        out.push_str(name);
        out.push_str("=\"");
        out.push_str(&escape_attr(value));
        out.push('"');
    }
}

fn write_self_closing(element: &Element, out: &mut String) {
    write_open_start(element, out);
    out.push_str(" />");
}

fn render_minify(element: &Element, out: &mut String) {
    let has_content = element.children.iter().any(|node| match node {
        Node::Element(_) => true,
        Node::Text(text) => !text.trim().is_empty(),
    });
    if !has_content {
        write_self_closing(element, out);
        return;
    }
    write_open_start(element, out);
    out.push('>');
    for node in &element.children {
        match node {
            Node::Element(child) => render_minify(child, out),
            Node::Text(text) => {
                if !text.trim().is_empty() {
                    out.push_str(&escape_text(text));
                }
            }
        }
    }
    out.push_str("</");
    out.push_str(&element.name);
    out.push('>');
}

fn render_inline(element: &Element, out: &mut String) {
    let has_content = !element.children.is_empty();
    if !has_content {
        write_self_closing(element, out);
        return;
    }
    write_open_start(element, out);
    out.push('>');
    for node in &element.children {
        match node {
            Node::Element(child) => render_inline(child, out),
            Node::Text(text) => out.push_str(&escape_text(text)),
        }
    }
    out.push_str("</");
    out.push_str(&element.name);
    out.push('>');
}

fn push_indent(out: &mut String, indent_unit: &str, level: usize) {
    for _ in 0..level {
        out.push_str(indent_unit);
    }
}

fn render_pretty(element: &Element, indent_unit: &str, level: usize, out: &mut String) {
    let has_elements = element
        .children
        .iter()
        .any(|node| matches!(node, Node::Element(_)));
    let has_non_whitespace_text = element
        .children
        .iter()
        .any(|node| matches!(node, Node::Text(text) if !text.trim().is_empty()));

    if !has_elements {
        let text = element
            .children
            .iter()
            .filter_map(|node| match node {
                Node::Text(text) => Some(text.as_str()),
                Node::Element(_) => None,
            })
            .collect::<String>();
        if text.is_empty() {
            write_self_closing(element, out);
        } else {
            write_open_start(element, out);
            out.push('>');
            out.push_str(&escape_text(&text));
            out.push_str("</");
            out.push_str(&element.name);
            out.push('>');
        }
        return;
    }

    if has_non_whitespace_text {
        render_inline(element, out);
        return;
    }

    write_open_start(element, out);
    out.push('>');
    for child in element.child_elements() {
        out.push('\n');
        push_indent(out, indent_unit, level + 1);
        render_pretty(child, indent_unit, level + 1, out);
    }
    out.push('\n');
    push_indent(out, indent_unit, level);
    out.push_str("</");
    out.push_str(&element.name);
    out.push('>');
}

fn pretty_xml(root: &Element, indent: usize) -> String {
    let indent_unit = " ".repeat(indent);
    let mut out = String::new();
    render_pretty(root, &indent_unit, 0, &mut out);
    out
}

fn minify_xml(root: &Element) -> String {
    let mut out = String::new();
    render_minify(root, &mut out);
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StepAxis {
    SelfAxis,
    Child,
    Descendant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Predicate {
    Index(usize),
    Last,
    HasAttr(String),
    AttrEquals(String, String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    axis: StepAxis,
    name: String,
    predicates: Vec<Predicate>,
}

impl Step {
    fn matches(&self, element: &Element) -> bool {
        self.name == "*" || element.name == self.name
    }
}

fn extract_xml(root: &Element, xpath: &str) -> Result<Vec<String>, FcmdError> {
    if xpath.trim().is_empty() {
        return Err(invalid_xpath("表达式不能为空"));
    }

    let (element_path, attr_name) = if let Some(index) = xpath.rfind("/@") {
        let attr = &xpath[index + 2..];
        if attr.is_empty() || !is_valid_xml_name(attr) {
            return Err(invalid_xpath(format!("属性名不合法：{xpath}")));
        }
        let path = &xpath[..index];
        let path = if path.is_empty() { "." } else { path };
        (path, Some(attr.to_string()))
    } else {
        (xpath, None)
    };

    let (absolute, steps) = parse_xpath(element_path)?;
    let elements = evaluate_xpath(root, absolute, &steps);
    let values = if let Some(attr_name) = attr_name {
        elements
            .into_iter()
            .filter_map(|element| element.attr(&attr_name).map(str::to_string))
            .collect()
    } else {
        elements
            .into_iter()
            .map(|element| {
                element
                    .direct_text()
                    .map(|text| text.trim().to_string())
                    .unwrap_or_default()
            })
            .collect()
    };
    Ok(values)
}

fn parse_xpath(path: &str) -> Result<(bool, Vec<Step>), FcmdError> {
    if path.is_empty() {
        return Err(invalid_xpath("表达式不能为空"));
    }
    if path == "." {
        return Ok((
            false,
            vec![Step {
                axis: StepAxis::SelfAxis,
                name: "*".to_string(),
                predicates: Vec::new(),
            }],
        ));
    }

    let bytes = path.as_bytes();
    let len = bytes.len();
    let mut pos = 0usize;
    let mut absolute = false;
    let mut axis = StepAxis::Child;

    if path.starts_with("//") {
        absolute = true;
        axis = StepAxis::Descendant;
        pos = 2;
    } else if path.starts_with('/') {
        absolute = true;
        axis = StepAxis::Child;
        pos = 1;
    } else if path.starts_with(".//") {
        axis = StepAxis::Descendant;
        pos = 3;
    } else if path.starts_with("./") {
        axis = StepAxis::Child;
        pos = 2;
    } else if path.starts_with('.') {
        return Err(invalid_xpath(format!("不支持的表达式：{path}")));
    }

    if pos >= len {
        return Err(invalid_xpath(format!("路径不完整：{path}")));
    }

    let mut steps = Vec::new();
    loop {
        let name_start = pos;
        while pos < len && !matches!(bytes[pos], b'/' | b'[') {
            pos += 1;
        }
        let name = &path[name_start..pos];
        if name.is_empty() {
            return Err(invalid_xpath(format!("路径缺少节点名：{path}")));
        }
        if name == ".." || name == "." {
            return Err(invalid_xpath(format!("不支持父级或当前节点段：{path}")));
        }
        if name != "*" && !is_valid_xml_name(name) {
            return Err(invalid_xpath(format!("节点名不合法：{name}")));
        }

        let mut predicates = Vec::new();
        while pos < len && bytes[pos] == b'[' {
            let (predicate, next) = parse_predicate(path, pos)?;
            predicates.push(predicate);
            pos = next;
        }
        steps.push(Step {
            axis,
            name: name.to_string(),
            predicates,
        });

        if pos >= len {
            break;
        }
        if bytes[pos] != b'/' {
            return Err(invalid_xpath(format!("路径中包含意外字符：{path}")));
        }
        if path[pos..].starts_with("//") {
            axis = StepAxis::Descendant;
            pos += 2;
        } else {
            axis = StepAxis::Child;
            pos += 1;
        }
        if pos >= len {
            return Err(invalid_xpath(format!("路径不能以 / 结尾：{path}")));
        }
    }

    Ok((absolute, steps))
}

fn parse_predicate(path: &str, start: usize) -> Result<(Predicate, usize), FcmdError> {
    let mut index = start + 1;
    let mut quote = None;
    while index < path.len() {
        let Some(ch) = path[index..].chars().next() else {
            break;
        };
        if let Some(active) = quote {
            if ch == active {
                quote = None;
            }
            index += ch.len_utf8();
            continue;
        }
        match ch {
            '\'' | '"' => {
                quote = Some(ch);
                index += ch.len_utf8();
            }
            '[' => return Err(invalid_xpath("谓词不支持嵌套")),
            ']' => {
                let content = path[start + 1..index].trim();
                let predicate = parse_predicate_content(content)?;
                return Ok((predicate, index + 1));
            }
            _ => index += ch.len_utf8(),
        }
    }
    Err(invalid_xpath("谓词缺少 ]"))
}

fn parse_predicate_content(content: &str) -> Result<Predicate, FcmdError> {
    if content.is_empty() {
        return Err(invalid_xpath("谓词不能为空"));
    }
    if content == "last()" {
        return Ok(Predicate::Last);
    }
    if content.chars().all(|ch| ch.is_ascii_digit()) {
        let index = content
            .parse::<usize>()
            .map_err(|_| invalid_xpath("位置谓词超出范围"))?;
        return Ok(Predicate::Index(index));
    }
    if let Some(rest) = content.strip_prefix('@') {
        if let Some(equal) = rest.find('=') {
            let name = rest[..equal].trim();
            if !is_valid_xml_name(name) {
                return Err(invalid_xpath(format!("属性名不合法：{name}")));
            }
            let raw_value = rest[equal + 1..].trim();
            let value = parse_quoted_literal(raw_value)?;
            return Ok(Predicate::AttrEquals(name.to_string(), value));
        }
        let name = rest.trim();
        if !is_valid_xml_name(name) {
            return Err(invalid_xpath(format!("属性名不合法：{name}")));
        }
        return Ok(Predicate::HasAttr(name.to_string()));
    }
    Err(invalid_xpath(format!("不支持的谓词：[{content}]")))
}

fn parse_quoted_literal(raw: &str) -> Result<String, FcmdError> {
    let mut chars = raw.chars();
    let Some(quote) = chars.next() else {
        return Err(invalid_xpath("属性谓词缺少比较值"));
    };
    if quote != '\'' && quote != '"' {
        return Err(invalid_xpath("属性谓词的比较值必须用引号包裹"));
    }
    if !raw.ends_with(quote) || raw.len() < 2 {
        return Err(invalid_xpath("属性谓词比较值的引号未闭合"));
    }
    let inner = &raw[quote.len_utf8()..raw.len() - quote.len_utf8()];
    if inner.contains(quote) {
        return Err(invalid_xpath("属性谓词的比较值包含未转义引号"));
    }
    Ok(inner.to_string())
}

fn evaluate_xpath<'a>(root: &'a Element, absolute: bool, steps: &[Step]) -> Vec<&'a Element> {
    let mut current: Vec<&Element> = vec![root];
    for (index, step) in steps.iter().enumerate() {
        let mut next: Vec<&Element> = Vec::new();
        if absolute && index == 0 {
            match step.axis {
                StepAxis::Child => {
                    if step.matches(root) {
                        next.push(root);
                    }
                }
                StepAxis::Descendant => collect_descendants(root, step, &mut next),
                StepAxis::SelfAxis => {
                    if step.matches(root) {
                        next.push(root);
                    }
                }
            }
        } else {
            for node in &current {
                match step.axis {
                    StepAxis::SelfAxis => {
                        if step.matches(node) {
                            next.push(node);
                        }
                    }
                    StepAxis::Child => {
                        for child in node.child_elements() {
                            if step.matches(child) {
                                next.push(child);
                            }
                        }
                    }
                    StepAxis::Descendant => collect_descendants(node, step, &mut next),
                }
            }
        }
        dedupe_elements(&mut next);
        apply_predicates(&mut next, &step.predicates);
        current = next;
        if current.is_empty() {
            break;
        }
    }
    current
}

fn collect_descendants<'a>(element: &'a Element, step: &Step, out: &mut Vec<&'a Element>) {
    for child in element.child_elements() {
        if step.matches(child) {
            out.push(child);
        }
        collect_descendants(child, step, out);
    }
}

fn dedupe_elements(nodes: &mut Vec<&Element>) {
    let mut seen = HashSet::new();
    nodes.retain(|node| seen.insert((*node as *const Element) as usize));
}

fn apply_predicates(nodes: &mut Vec<&Element>, predicates: &[Predicate]) {
    for predicate in predicates {
        match predicate {
            Predicate::Index(index) => {
                if *index >= 1 && *index <= nodes.len() {
                    let chosen = nodes[*index - 1];
                    *nodes = vec![chosen];
                } else {
                    nodes.clear();
                }
            }
            Predicate::Last => {
                if let Some(last) = nodes.last().copied() {
                    *nodes = vec![last];
                } else {
                    nodes.clear();
                }
            }
            Predicate::HasAttr(name) => {
                nodes.retain(|element| element.attr(name).is_some());
            }
            Predicate::AttrEquals(name, value) => {
                nodes.retain(|element| element.attr(name) == Some(value.as_str()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(input: &str) -> Element {
        parse_document("test.xml", input).expect("解析 XML")
    }

    #[test]
    fn parses_elements_attributes_text_comments_and_entities() {
        let root = parse(
            "<?xml version=\"1.0\"?>\n<!-- note -->\n<root a=\"1 &amp; 2\" b='x'>\n  <item id=\"A\">hello &lt;world&gt; &#x4E2D;</item>\n  <empty/>\n</root>",
        );
        assert_eq!(root.name, "root");
        assert_eq!(root.attr("a"), Some("1 & 2"));
        assert_eq!(root.attr("b"), Some("x"));
        let items = root.child_elements().collect::<Vec<_>>();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].name, "item");
        assert_eq!(items[0].attr("id"), Some("A"));
        assert_eq!(items[0].direct_text(), Some("hello <world> 中"));
        assert_eq!(items[1].name, "empty");
        assert!(items[1].children.is_empty());
    }

    #[test]
    fn parses_cdata_doctype_and_preserves_mixed_content() {
        let root = parse(
            "<!DOCTYPE root [<!ELEMENT root ANY>]><root><p>Hello <b>world</b> <![CDATA[<x>]]></p></root>",
        );
        let p = root.child_elements().next().expect("p");
        assert_eq!(p.name, "p");
        assert!(pretty_xml(&root, 2).contains("<p>Hello <b>world</b> &lt;x&gt;</p>"));
    }

    #[test]
    fn rejects_malformed_xml_with_line_and_column() {
        let cases = [
            "",
            "<root>",
            "<root></other>",
            "<root><a></root>",
            "<root a=\"1\" a=\"2\"/>",
            "<root>&unknown;</root>",
            "<root><a/></root><extra/>",
            "<root><!-- a -- b --></root>",
            "<?xml version=\"1.0\"?>",
        ];
        for bad in cases {
            let err = parse_document("bad.xml", bad).expect_err("应解析失败");
            assert_eq!(err.exit_code().as_i32(), 4, "{bad:?}");
            assert_eq!(err.code(), Some("xml.invalid-syntax"), "{bad:?}");
        }
        let err = parse_document("bad.xml", "<root>\n  <a>\n</root>").expect_err("行号");
        assert!(err.to_string().contains("第 3 行"), "{err}");
    }

    #[test]
    fn pretty_and_minify_match_expected_format() {
        let root = parse("<root>\n  <item id=\"1\"> text </item>\n  <empty>   </empty>\n</root>");
        assert_eq!(
            pretty_xml(&root, 2),
            "<root>\n  <item id=\"1\"> text </item>\n  <empty>   </empty>\n</root>"
        );
        assert_eq!(
            minify_xml(&root),
            "<root><item id=\"1\"> text </item><empty /></root>"
        );
        assert_eq!(
            pretty_xml(&parse("<a b=\"&quot;\">&amp;&lt;</a>"), 4),
            "<a b=\"&quot;\">&amp;&lt;</a>"
        );
    }

    #[test]
    fn extract_supports_descendant_attribute_and_predicates() {
        let root = parse(
            "<root><item id=\"1\"><title> One </title></item><item id=\"2\"><title>Two</title></item><empty/></root>",
        );
        assert_eq!(
            extract_xml(&root, ".//item/@id").expect("属性"),
            vec!["1", "2"]
        );
        assert_eq!(
            extract_xml(&root, ".//item/title").expect("文本"),
            vec!["One", "Two"]
        );
        assert_eq!(
            extract_xml(&root, "/root/item[1]/@id").expect("位置"),
            vec!["1"]
        );
        assert_eq!(
            extract_xml(&root, ".//item[@id='2']/@id").expect("属性谓词"),
            vec!["2"]
        );
        assert_eq!(
            extract_xml(&root, ".//item[last()]/title").expect("last"),
            vec!["Two"]
        );
        assert_eq!(
            extract_xml(&root, ".//missing").expect("无命中"),
            Vec::<String>::new()
        );
        assert_eq!(extract_xml(&root, ".//empty").expect("空文本"), vec![""]);
        assert_eq!(
            extract_xml(&root, ".//item[@missing]").expect("HasAttr"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn extract_rejects_invalid_xpath() {
        let root = parse("<root><item id=\"1\"/></root>");
        for bad in [
            "",
            ".//item/@",
            ".//item[",
            ".//item[]",
            ".//item[foo]",
            ".//..",
            "item/",
        ] {
            let err = extract_xml(&root, bad).expect_err("应报 XPath 错误");
            assert_eq!(err.exit_code().as_i32(), 4, "{bad:?}");
            assert_eq!(err.code(), Some("xml.invalid-xpath"), "{bad:?}");
        }
    }
}
