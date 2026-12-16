//! `fcmd tools`（名称索引）与 `fcmd info`（带说明的清单）共用同一棵 clap 命令树。
//!
//! 名称与说明不手工维护——直接遍历 clap 命令树，帮助里有的索引里一定有；
//! 分类来自 [`crate::registry::Category`]，按「工具分类在前、内置垫底」分组，
//! 组内按名称排序，空分类不渲染（ADR 0017 I3）。
//!
//! 命令多起来后「一条命令一行」会把第一屏撑满，所以 `tools` 只平铺名字
//! （一个分类一行，超宽按前缀缩进续行），说明归 `info`。名称是 ASCII，
//! `chars().count()` 就是显示宽度，因此这里不引 `unicode-width`。
//!
//! 分组标签带英文 id（`仓库[repo]`）：`fcmd info` 与 `tools --category` 收的都是 id，
//! 标题旁边得能查到。

use std::fmt::Write as _;

use clap::Args;
use fcmd_core::{Ctx, Printer, ToolResult, VERSION};
use serde::Serialize;

use crate::registry::Category;

pub const NAME: &str = "tools";

const TAGLINE: &str = "Rust + Python 的命令行工具集";

#[derive(Debug, Args)]
pub struct ToolsArgs {
    /// 只看一个分类（默认全部）
    #[arg(long, value_enum)]
    pub category: Option<Category>,
}

/// 读不到 `COLUMNS` 时的兜底：传统 80 列，保证 CI 与重定向输出可复现。
const FALLBACK_WIDTH: usize = 80;
/// 过窄的 `COLUMNS`（有的 CI 会设成个位数）不可信，按兜底走。
const MIN_WIDTH: usize = 40;
const MAX_WIDTH: usize = 400;

/// 分组标签的显示宽度：标题两个汉字（4 列）+ `[id]` + 两个空格。折行续行也缩进这么多。
fn prefix_width(category: Category) -> usize {
    4 + category.id().chars().count() + 2 + 2
}

/// `仓库[repo]`：标题加粗上分类色，id 只上色不加粗，方括号负责把它和名字区分开。
fn paint_label(category: Category, color: bool) -> String {
    let style = category.style();
    format!(
        "{}{}",
        style.bold().paint(category.title(), color),
        style.paint(&format!("[{}]", category.id()), color)
    )
}

#[derive(Debug, Serialize)]
pub(crate) struct ToolInfo {
    name: String,
    category: &'static str,
    about: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct Report {
    tools: Vec<ToolInfo>,
}

/// `info --json` 的载荷：在 `tools` 的三字段之上补动作元数据与示例。
#[derive(Debug, Serialize)]
pub(crate) struct InfoTool {
    name: String,
    category: &'static str,
    about: String,
    read_only: bool,
    mutates: bool,
    usage: String,
    examples: Vec<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct InfoReport {
    tools: Vec<InfoTool>,
}

#[derive(Debug, Serialize)]
pub(crate) struct BriefTool {
    name: String,
    category: &'static str,
    read_only: bool,
    mutates: bool,
}

#[derive(Debug, Serialize)]
pub(crate) struct BriefReport {
    tools: Vec<BriefTool>,
}

#[derive(Debug)]
struct Entry {
    name: String,
    about: String,
    category: Category,
    read_only: bool,
    usage: String,
    examples: Vec<String>,
}

fn entries() -> Vec<Entry> {
    let mut command = crate::command();
    command.build();
    let mut entries: Vec<Entry> = command
        .get_subcommands()
        .filter(|sub| sub.get_name() != "help")
        .map(|sub| {
            let meta = crate::registry::meta(sub.get_name());
            let mut clone = sub.clone();
            let rendered = clone.render_usage().to_string();
            let usage = rendered
                .strip_prefix("Usage: ")
                .unwrap_or(&rendered)
                .to_string();
            Entry {
                name: sub.get_name().to_string(),
                about: sub
                    .get_about()
                    .map(|about| about.to_string())
                    .unwrap_or_default(),
                // 漏登记会被 registry 的 `every_subcommand_has_category` 挡住；
                // 真漏了归「其他」，索引不能因此少一行，也不会藏进某个真实分类。
                category: Category::of(sub.get_name()).unwrap_or(Category::Other),
                read_only: meta.is_some_and(|entry| entry.read_only),
                usage,
                examples: meta
                    .map(|entry| entry.examples.iter().map(|item| item.to_string()).collect())
                    .unwrap_or_default(),
            }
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

/// 终端宽度：优先 `COLUMNS`，否则 80。只影响人读布局，坏值静默回落。
pub fn terminal_width() -> usize {
    std::env::var("COLUMNS")
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .filter(|width| (MIN_WIDTH..=MAX_WIDTH).contains(width))
        .unwrap_or(FALLBACK_WIDTH)
}

/// 名称索引：一个分类一行，名字之间两空格；超过 `width` 时缩进到名字列续行。
///
/// 只放名字、不放说明：说明占 18–59 个显示列，塞进同一行就只剩两三个命令，
/// 命令一多又要滚屏。说明由 [`render_detail`] 承担（`fcmd info`）。
///
/// `only` 给定时只渲染该分类（`tools --category`）；空分类留一行提示，
/// 因为过滤是用户明确点的名，静默输出空白看不出是「没工具」还是「命令坏了」。
pub fn render_map(color: bool, width: usize, only: Option<Category>) -> String {
    let entries = entries();
    let limit = width.max(MIN_WIDTH).saturating_sub(1);

    let mut out = String::new();
    let _ = writeln!(out, "fcmd {VERSION} · {TAGLINE}");
    out.push('\n');
    let mut rendered = 0usize;

    for category in Category::ALL {
        if only.is_some_and(|wanted| wanted != category) {
            continue;
        }
        let group: Vec<&Entry> = entries
            .iter()
            .filter(|entry| entry.category == category)
            .collect();
        if group.is_empty() {
            continue;
        }
        rendered += 1;

        // 先按宽度把名字分到各行，再统一上色：颜色转义不参与宽度计算。
        let prefix = prefix_width(category);
        let mut rows: Vec<Vec<&str>> = Vec::new();
        let mut row: Vec<&str> = Vec::new();
        let mut used = prefix;
        for entry in group {
            let name = entry.name.as_str();
            let name_width = name.chars().count();
            if !row.is_empty() {
                if used + 2 + name_width > limit {
                    rows.push(std::mem::take(&mut row));
                    used = prefix;
                    row.push(name);
                    used += name_width;
                    continue;
                }
                used += 2;
            }
            row.push(name);
            used += name_width;
        }
        rows.push(row);

        let style = category.style();
        for (index, row) in rows.iter().enumerate() {
            if index == 0 {
                out.push_str(&paint_label(category, color));
                out.push_str("  ");
            } else {
                out.push_str(&" ".repeat(prefix));
            }
            for (position, name) in row.iter().enumerate() {
                if position > 0 {
                    out.push_str("  ");
                }
                out.push_str(&style.paint(name, color));
            }
            out.push('\n');
        }
    }

    if rendered == 0 {
        out.push_str("（该分类暂无工具）\n");
    }

    let _ = writeln!(out, "\nfcmd info 看说明 · fcmd <命令> --help 看用法");
    out
}

/// 带一句话说明的清单。`only` 给定时只渲染该分类；空分类留一行提示（I3）。
pub fn render_detail(color: bool, only: Option<Category>) -> String {
    let entries = entries();
    let name_column = entries
        .iter()
        .map(|entry| entry.name.chars().count())
        .max()
        .unwrap_or(0);

    let mut out = String::new();
    let _ = writeln!(out, "fcmd {VERSION} · {TAGLINE}");
    let mut rendered = 0usize;

    for category in Category::ALL {
        if only.is_some_and(|wanted| wanted != category) {
            continue;
        }
        let group: Vec<&Entry> = entries
            .iter()
            .filter(|entry| entry.category == category)
            .collect();
        if group.is_empty() {
            continue;
        }
        rendered += 1;

        out.push('\n');
        let title = paint_label(category, color);
        let _ = writeln!(out, "{title}");
        for entry in group {
            let name = format!("{:<name_column$}", entry.name);
            let name = category.style().paint(&name, color);
            let _ = writeln!(out, "  {name}  {}", entry.about);
        }
    }

    if rendered == 0 {
        out.push('\n');
        out.push_str("（该分类暂无工具）\n");
    }

    out.push('\n');
    let _ = writeln!(
        out,
        "fcmd <命令> --help 查看用法 · fcmd tools --json 输出机器可读索引"
    );
    out
}

/// `--json` 的载荷：`tools` 与 `info` 同一份形状，脚本可以互换。
pub(crate) fn report(only: Option<Category>) -> Report {
    let tools = entries()
        .into_iter()
        .filter(|entry| match only {
            Some(wanted) => entry.category == wanted,
            None => true,
        })
        .map(|entry| ToolInfo {
            name: entry.name,
            category: entry.category.id(),
            about: entry.about,
        })
        .collect();
    Report { tools }
}

fn keep_category(entry: &Entry, only: Option<Category>) -> bool {
    match only {
        Some(wanted) => entry.category == wanted,
        None => true,
    }
}

/// `info --json`：带动作元数据与示例的完整清单。
pub(crate) fn info_report(only: Option<Category>) -> InfoReport {
    let tools = entries()
        .into_iter()
        .filter(|entry| keep_category(entry, only))
        .map(|entry| InfoTool {
            name: entry.name,
            category: entry.category.id(),
            about: entry.about,
            read_only: entry.read_only,
            mutates: !entry.read_only,
            usage: entry.usage,
            examples: entry.examples,
        })
        .collect();
    InfoReport { tools }
}

/// `info --json --brief`：只留名字、分类与读写属性，给上下文敏感的 agent 省 token。
pub(crate) fn info_brief_report(only: Option<Category>) -> BriefReport {
    let tools = entries()
        .into_iter()
        .filter(|entry| keep_category(entry, only))
        .map(|entry| BriefTool {
            name: entry.name,
            category: entry.category.id(),
            read_only: entry.read_only,
            mutates: !entry.read_only,
        })
        .collect();
    BriefReport { tools }
}

pub fn run(ctx: &Ctx, args: &ToolsArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    printer.emit(&report(args.category), |printer| {
        printer.block(&render_map(ctx.color, terminal_width(), args.category));
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 地图里非空行的顺序：标题、七个分类、页脚。
    fn map_rows(text: &str) -> Vec<&str> {
        text.lines().filter(|line| !line.is_empty()).collect()
    }

    #[test]
    fn map_has_one_row_per_category() {
        let text = render_map(false, 120, None);
        let rows = map_rows(&text);
        assert_eq!(rows.len(), 9, "应为「标题 + 七个分类 + 页脚」：\n{text}");
        assert!(rows[1].starts_with("仓库[repo]  adr"), "仓库行：\n{text}");
        assert!(rows[2].starts_with("文件[file]  diff"), "文件行：\n{text}");
        assert!(
            rows[6].starts_with("系统[system]  sysinfo  taskk"),
            "系统行：\n{text}"
        );
        assert!(rows[7].starts_with("内置[builtin]  "), "内置行：\n{text}");
        assert!(rows[8].starts_with("fcmd info "), "页脚：\n{text}");
    }

    #[test]
    fn map_keeps_category_order() {
        let text = render_map(false, 120, None);
        let position = |prefix: &str| {
            text.find(prefix)
                .unwrap_or_else(|| panic!("缺少 {prefix}：\n{text}"))
        };
        assert!(position("仓库[repo]  ") < position("文件[file]  "));
        assert!(position("文件[file]  ") < position("数据[data]  "));
        assert!(position("文本[text]  ") < position("系统[system]  "));
        assert!(position("系统[system]  ") < position("内置[builtin]  "));
    }

    #[test]
    fn map_is_plain_without_color() {
        let text = render_map(false, 80, None);
        assert!(!text.contains('\u{1b}'), "无色模式不应有 ANSI：\n{text}");
        for line in text.lines() {
            assert!(!line.ends_with(' '), "不要尾随空格：{line:?}");
        }
    }

    #[test]
    fn map_colors_titles_and_names() {
        let text = render_map(true, 80, None);
        assert!(text.contains("\u{1b}[1;32m仓库"), "仓库标题应为加粗绿色");
        assert!(text.contains("\u{1b}[32m[repo]"), "分类 id 应上分类色");
        assert!(text.contains("\u{1b}[34mhash"), "文件命令应为蓝色");
        assert!(text.contains("\u{1b}[90mtools"), "内置命令应为亮黑");
    }

    #[test]
    fn map_fits_width_and_wraps_when_narrow() {
        for width in [40usize, 60, 80, 120] {
            let text = render_map(false, width, None);
            for line in text.lines().filter(|line| !line.starts_with("fcmd info")) {
                assert!(line.chars().count() <= width, "{width} 列下超宽：{line:?}");
            }
        }

        // 40 列下文件分类放不下，必须缩进续行。
        let text = render_map(false, 40, None);
        let wrapped = text
            .lines()
            .filter(|line| line.starts_with("      "))
            .count();
        assert!(wrapped > 0, "窄终端应折行：\n{text}");
    }

    #[test]
    fn map_can_filter_one_category() {
        let text = render_map(false, 120, Some(Category::File));
        assert!(text.contains("文件[file]  "), "缺少文件分组：\n{text}");
        assert!(text.contains("hash"), "缺少 hash：\n{text}");
        assert!(!text.contains("仓库[repo]"), "不该出现其他分组：\n{text}");
        assert!(
            !text.contains("内置[builtin]"),
            "不该出现其他分组：\n{text}"
        );
    }

    #[test]
    fn map_of_empty_category_says_so() {
        // 过滤是用户点的名：空分类要留一行提示，不能静静输出空白。
        let text = render_map(false, 120, Some(Category::Image));
        assert!(text.contains("暂无工具"), "空分类应留提示：\n{text}");
        assert!(!text.contains("仓库[repo]"), "不该出现其他分组：\n{text}");
    }

    #[test]
    fn detail_puts_builtin_last_and_indents_tools() {
        let text = render_detail(false, None);
        let repo = text.find("\n仓库[repo]\n").expect("缺少仓库分组");
        let file = text.find("\n文件[file]\n").expect("缺少文件分组");
        let text_group = text.find("\n文本[text]\n").expect("缺文本分组");
        let system = text.find("\n系统[system]\n").expect("缺系统分组");
        let builtin = text.find("\n内置[builtin]\n").expect("缺少内置分组");
        assert!(repo < file, "仓库应在文件之前：\n{text}");
        assert!(file < text_group, "文件应在文本之前：\n{text}");
        assert!(text_group < system, "系统应在文本之后：\n{text}");
        assert!(system < builtin, "内置应垫底：\n{text}");
        assert!(text.contains("\n  hash "), "命令应缩进两格：\n{text}");
    }

    #[test]
    fn detail_is_plain_without_color() {
        assert!(!render_detail(false, None).contains('\u{1b}'));
    }

    #[test]
    fn detail_colors_headers_and_names() {
        let text = render_detail(true, None);
        assert!(
            text.contains("\u{1b}[1;32m"),
            "分组标题应为加粗绿色：\n{text}"
        );
        assert!(text.contains("\u{1b}[34m"), "文件命令应为蓝色：\n{text}");
        assert!(text.contains("\u{1b}[90m"), "内置命令应为亮黑：\n{text}");
    }

    #[test]
    fn detail_skips_empty_categories() {
        let text = render_detail(false, None);
        // image / other 当前没有工具，标题不该出现。
        assert!(
            !text.contains("\n图像[image]\n"),
            "空分类图像不应渲染：\n{text}"
        );
        assert!(
            !text.contains("\n其他[other]\n"),
            "兜底分类不应渲染：\n{text}"
        );
    }

    #[test]
    fn detail_can_filter_one_category() {
        let text = render_detail(false, Some(Category::Repo));
        assert!(text.contains("\n仓库[repo]\n"), "缺少仓库分组：\n{text}");
        assert!(text.contains("\n  adr "), "缺少 adr：\n{text}");
        assert!(
            !text.contains("\n文件[file]\n"),
            "不该出现其他分组：\n{text}"
        );
        assert!(
            !text.contains("\n内置[builtin]\n"),
            "不该出现其他分组：\n{text}"
        );
    }

    #[test]
    fn detail_of_empty_category_says_so() {
        let text = render_detail(false, Some(Category::Image));
        assert!(text.contains("暂无工具"), "空分类应留提示：\n{text}");
    }

    #[test]
    fn report_filters_by_category() {
        let all = report(None).tools.len();
        let repo = report(Some(Category::Repo)).tools.len();
        assert!(repo > 0 && repo < all, "全量 {all}，仓库 {repo}");
        assert!(
            report(Some(Category::Repo))
                .tools
                .iter()
                .all(|tool| tool.category == "repo")
        );
    }

    #[test]
    fn info_report_adds_action_metadata_and_examples() {
        let all = info_report(None);
        let hash = all.tools.iter().find(|tool| tool.name == "hash").unwrap();
        assert!(hash.read_only && !hash.mutates);
        assert_eq!(hash.usage, "fcmd hash [OPTIONS] [FILE]...");
        assert!(
            hash.examples
                .iter()
                .any(|item| item == "fcmd hash README.md")
        );

        let bump = all.tools.iter().find(|tool| tool.name == "bump").unwrap();
        assert!(!bump.read_only && bump.mutates);
        assert!(all.tools.iter().all(|tool| tool.read_only != tool.mutates));
        assert!(all.tools.iter().all(|tool| !tool.examples.is_empty()));
    }

    #[test]
    fn info_brief_report_drops_details() {
        let brief = info_brief_report(Some(Category::Data));
        assert!(!brief.tools.is_empty());
        assert!(brief.tools.iter().all(|tool| tool.category == "data"));
        let value = serde_json::to_value(&brief).unwrap();
        let first = &value["tools"][0];
        assert!(first.get("about").is_none());
        assert!(first.get("usage").is_none());
        assert!(first.get("examples").is_none());
        assert!(first.get("read_only").is_some());
        assert!(first.get("mutates").is_some());
    }

    #[test]
    fn every_entry_has_about() {
        for entry in entries() {
            assert!(!entry.about.is_empty(), "{} 缺少一句话说明", entry.name);
        }
    }
}
