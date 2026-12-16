//! XPath 子集：路径解析、谓词过滤与求值。

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StepAxis {
    SelfAxis,
    Child,
    Descendant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Predicate {
    Index(usize),
    Last,
    HasAttr(String),
    AttrEquals(String, String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Step {
    pub(super) axis: StepAxis,
    pub(super) name: String,
    pub(super) predicates: Vec<Predicate>,
}

impl Step {
    pub(super) fn matches(&self, element: &Element) -> bool {
        self.name == "*" || element.name == self.name
    }
}

pub(super) fn extract_xml(root: &Element, xpath: &str) -> Result<Vec<String>, FcmdError> {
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

pub(super) fn parse_xpath(path: &str) -> Result<(bool, Vec<Step>), FcmdError> {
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

pub(super) fn parse_predicate(path: &str, start: usize) -> Result<(Predicate, usize), FcmdError> {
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

pub(super) fn parse_predicate_content(content: &str) -> Result<Predicate, FcmdError> {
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

pub(super) fn parse_quoted_literal(raw: &str) -> Result<String, FcmdError> {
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

pub(super) fn evaluate_xpath<'a>(
    root: &'a Element,
    absolute: bool,
    steps: &[Step],
) -> Vec<&'a Element> {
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

pub(super) fn collect_descendants<'a>(
    element: &'a Element,
    step: &Step,
    out: &mut Vec<&'a Element>,
) {
    for child in element.child_elements() {
        if step.matches(child) {
            out.push(child);
        }
        collect_descendants(child, step, out);
    }
}

pub(super) fn dedupe_elements(nodes: &mut Vec<&Element>) {
    let mut seen = HashSet::new();
    nodes.retain(|node| seen.insert((*node as *const Element) as usize));
}

pub(super) fn apply_predicates(nodes: &mut Vec<&Element>, predicates: &[Predicate]) {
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
