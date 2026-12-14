//! `fcmd tools` 与裸 `fcmd` 共用的命令索引。
//!
//! 名称与说明不手工维护——直接遍历 clap 命令树，帮助里有的索引里一定有；
//! 分类来自 [`crate::registry::Category`]，按「工具分类在前、内置垫底」分组，
//! 组内按名称排序。空分类不渲染，等工具有了自动出现。

use std::fmt::Write as _;

use fcmd_core::{Ctx, Printer, ToolResult, VERSION};
use serde::Serialize;

use crate::registry::Category;

pub const NAME: &str = "tools";

const TAGLINE: &str = "Rust + Python 的命令行工具集";

#[derive(Debug, Serialize)]
struct ToolInfo {
    name: String,
    category: &'static str,
    about: String,
}

#[derive(Debug, Serialize)]
struct Report {
    tools: Vec<ToolInfo>,
}

#[derive(Debug)]
struct Entry {
    name: String,
    about: String,
    category: Category,
}

fn entries() -> Vec<Entry> {
    let command = crate::command();
    let mut entries: Vec<Entry> = command
        .get_subcommands()
        .filter(|sub| sub.get_name() != "help")
        .map(|sub| Entry {
            name: sub.get_name().to_string(),
            about: sub
                .get_about()
                .map(|about| about.to_string())
                .unwrap_or_default(),
            // 漏登记会被 registry 的 `every_subcommand_has_category` 挡住；
            // 真漏了也把命令归到「开发」，索引不能因此少一行。
            category: Category::of(sub.get_name()).unwrap_or(Category::Dev),
        })
        .collect();

    entries.sort_by(|a, b| {
        a.category
            .rank()
            .cmp(&b.category.rank())
            .then_with(|| a.name.cmp(&b.name))
    });
    entries
}

/// 渲染分类索引。`color` 通常取 `ctx.color`；测试用它固定无色/有色两种形态。
pub fn render_index(color: bool) -> String {
    let entries = entries();
    let width = entries
        .iter()
        .map(|entry| entry.name.chars().count())
        .max()
        .unwrap_or(0);

    let mut out = String::new();
    let _ = writeln!(out, "fcmd {VERSION} · {TAGLINE}");

    for category in Category::ALL {
        let group: Vec<&Entry> = entries
            .iter()
            .filter(|entry| entry.category == category)
            .collect();
        if group.is_empty() {
            continue;
        }

        out.push('\n');
        let title = category.style().bold().paint(category.title(), color);
        let _ = writeln!(out, "{title}");
        for entry in group {
            let name = format!("{:<width$}", entry.name, width = width);
            let name = category.style().paint(&name, color);
            let _ = writeln!(out, "  {name}  {}", entry.about);
        }
    }

    out.push('\n');
    let _ = writeln!(
        out,
        "fcmd <命令> --help 查看用法 · fcmd tools --json 输出机器可读索引"
    );
    out
}

pub fn run(ctx: &Ctx) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let entries = entries();

    if printer.is_json() {
        let tools: Vec<ToolInfo> = entries
            .iter()
            .map(|entry| ToolInfo {
                name: entry.name.clone(),
                category: entry.category.id(),
                about: entry.about.clone(),
            })
            .collect();
        printer.data(&Report { tools });
    } else {
        printer.block(&render_index(ctx.color));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_puts_builtin_last_and_indents_tools() {
        let text = render_index(false);
        let dev = text.find("开发").expect("缺少开发分组");
        let text_group = text.find("文本").expect("缺文本分组");
        let builtin = text.find("内置").expect("缺少内置分组");
        assert!(dev < text_group, "开发应在文本之前：\n{text}");
        assert!(text_group < builtin, "内置应垫底：\n{text}");
        assert!(text.contains("\n  hash "), "命令应缩进两格：\n{text}");
    }

    #[test]
    fn index_is_plain_without_color() {
        assert!(!render_index(false).contains('\u{1b}'));
    }

    #[test]
    fn index_colors_headers_and_names() {
        let text = render_index(true);
        assert!(
            text.contains("\u{1b}[1;34m"),
            "分组标题应为加粗蓝色：\n{text}"
        );
        assert!(text.contains("\u{1b}[34m"), "开发命令应为蓝色：\n{text}");
    }

    #[test]
    fn every_entry_has_about() {
        for entry in entries() {
            assert!(!entry.about.is_empty(), "{} 缺少一句话说明", entry.name);
        }
    }
}
