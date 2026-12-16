//! XML 输出：转义、紧凑与缩进渲染。

use super::*;

pub(super) fn escape_text(text: &str) -> String {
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

pub(super) fn escape_attr(value: &str) -> String {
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

pub(super) fn write_open_start(element: &Element, out: &mut String) {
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

pub(super) fn write_self_closing(element: &Element, out: &mut String) {
    write_open_start(element, out);
    out.push_str(" />");
}

pub(super) fn render_minify(element: &Element, out: &mut String) {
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

pub(super) fn render_inline(element: &Element, out: &mut String) {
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

pub(super) fn push_indent(out: &mut String, indent_unit: &str, level: usize) {
    for _ in 0..level {
        out.push_str(indent_unit);
    }
}

pub(super) fn render_pretty(element: &Element, indent_unit: &str, level: usize, out: &mut String) {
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

pub(super) fn pretty_xml(root: &Element, indent: usize) -> String {
    let indent_unit = " ".repeat(indent);
    let mut out = String::new();
    render_pretty(root, &indent_unit, 0, &mut out);
    out
}

pub(super) fn minify_xml(root: &Element) -> String {
    let mut out = String::new();
    render_minify(root, &mut out);
    out
}
