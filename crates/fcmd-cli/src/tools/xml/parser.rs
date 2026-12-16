//! XML 解析：字符校验、实体解码与元素树构建。

use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Element {
    pub(super) name: String,
    pub(super) attrs: Vec<(String, String)>,
    pub(super) children: Vec<Node>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Node {
    Element(Element),
    Text(String),
}

impl Element {
    pub(super) fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(candidate, _)| candidate == name)
            .map(|(_, value)| value.as_str())
    }

    pub(super) fn child_elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|node| match node {
            Node::Element(child) => Some(child),
            Node::Text(_) => None,
        })
    }

    pub(super) fn direct_text(&self) -> Option<&str> {
        match self.children.first() {
            Some(Node::Text(text)) => Some(text.as_str()),
            _ => None,
        }
    }
}

pub(super) fn is_name_start(ch: char) -> bool {
    ch.is_alphabetic() || ch == '_' || ch == ':'
}

pub(super) fn is_name_char(ch: char) -> bool {
    is_name_start(ch) || ch.is_numeric() || matches!(ch, '.' | '-' | '\u{b7}')
}

pub(super) fn is_valid_xml_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    is_name_start(first) && chars.all(is_name_char)
}

pub(super) fn is_xml_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x09 | 0x0A | 0x0D | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF
    )
}

pub(super) fn parse_document(source: &str, input: &str) -> Result<Element, FcmdError> {
    let mut parser = Parser::new(source, input);
    if let Some((pos, ch)) = input.char_indices().find(|(_, ch)| !is_xml_char(*ch)) {
        return Err(parser.err_at(pos, format!("包含非法 XML 字符 U+{:04X}", ch as u32)));
    }
    parser.parse_document()
}

pub(super) struct Parser<'a> {
    pub(super) source: &'a str,
    pub(super) input: &'a str,
    pub(super) pos: usize,
}

impl<'a> Parser<'a> {
    pub(super) fn new(source: &'a str, input: &'a str) -> Self {
        Self {
            source,
            input,
            pos: 0,
        }
    }

    pub(super) fn rest(&self) -> &'a str {
        &self.input[self.pos..]
    }

    pub(super) fn starts_with(&self, text: &str) -> bool {
        self.rest().starts_with(text)
    }

    pub(super) fn advance(&mut self, bytes: usize) {
        self.pos += bytes;
    }

    pub(super) fn err_at(&self, pos: usize, message: impl Into<String>) -> FcmdError {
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

    pub(super) fn err(&self, message: impl Into<String>) -> FcmdError {
        self.err_at(self.pos, message)
    }

    pub(super) fn skip_whitespace(&mut self) {
        let trimmed = self.rest().trim_start_matches([' ', '\t', '\n']);
        let consumed = self.rest().len() - trimmed.len();
        self.advance(consumed);
    }

    pub(super) fn parse_document(&mut self) -> Result<Element, FcmdError> {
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

    pub(super) fn skip_prolog(&mut self) -> Result<(), FcmdError> {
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

    pub(super) fn skip_misc_after_root(&mut self) -> Result<(), FcmdError> {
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

    pub(super) fn skip_comment(&mut self) -> Result<(), FcmdError> {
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

    pub(super) fn skip_processing_instruction(&mut self) -> Result<(), FcmdError> {
        self.advance(2);
        let Some(end) = self.rest().find("?>") else {
            return Err(self.err("处理指令未闭合"));
        };
        self.advance(end + 2);
        Ok(())
    }

    pub(super) fn skip_doctype(&mut self) -> Result<(), FcmdError> {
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

    pub(super) fn parse_name(&mut self) -> Result<String, FcmdError> {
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

    pub(super) fn parse_element(&mut self, depth: usize) -> Result<Element, FcmdError> {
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

    pub(super) fn parse_cdata(&mut self) -> Result<String, FcmdError> {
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

pub(super) fn push_text(children: &mut Vec<Node>, text: String) {
    if text.is_empty() {
        return;
    }
    if let Some(Node::Text(existing)) = children.last_mut() {
        existing.push_str(&text);
    } else {
        children.push(Node::Text(text));
    }
}

pub(super) fn decode_entities(
    raw: &str,
    parser: &Parser<'_>,
    base_pos: usize,
) -> Result<String, FcmdError> {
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

pub(super) fn numeric_char(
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
