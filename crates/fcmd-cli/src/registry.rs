//! 命令分类：只服务 CLI 的发现与展示，不参与任何工具逻辑。
//!
//! 分类按「工具」登记在 [`CATEGORIES`]，`fcmd tools` 与裸 `fcmd` 共用同一张表；
//! 漏登记会被 `every_subcommand_has_category` 测试挡住。展示顺序由 [`Category::ALL`]
//! 决定：内置命令垫底——它们是元命令，不该占住最常用的位置。

use fcmd_core::style::Style;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    /// fcmd 自身的运转命令（自检、配置、补全、索引）。
    Builtin,
    /// 开发与数据加工。
    Dev,
    /// 文本统计与处理。
    Text,
    /// 图像处理（暂无工具，空分类不展示）。
    Image,
}

/// 新增工具时在这里选分类；名称与 clap 子命令一致。
/// 工具级 feature 与 `Commands` / `tools/mod.rs` 用同一组 cfg（ADR 0014 P1）。
const CATEGORIES: &[(&str, Category)] = &[
    #[cfg(feature = "tool-doctor")]
    ("doctor", Category::Builtin),
    #[cfg(feature = "tool-config")]
    ("config", Category::Builtin),
    #[cfg(feature = "tool-completions")]
    ("completions", Category::Builtin),
    ("tools", Category::Builtin),
    ("adr", Category::Dev),
    ("release", Category::Dev),
    #[cfg(feature = "tool-git")]
    ("git", Category::Dev),
    #[cfg(feature = "tool-toolchain")]
    ("toolchain", Category::Dev),
    #[cfg(feature = "tool-hash")]
    ("hash", Category::Dev),
    #[cfg(feature = "tool-json")]
    ("json", Category::Dev),
    #[cfg(feature = "tool-math")]
    ("math", Category::Dev),
    #[cfg(feature = "tool-case")]
    ("case", Category::Text),
    #[cfg(feature = "tool-code")]
    ("code", Category::Text),
    #[cfg(feature = "tool-conv")]
    ("conv", Category::Dev),
    #[cfg(feature = "tool-csv")]
    ("csv", Category::Dev),
    #[cfg(feature = "tool-date")]
    ("date", Category::Dev),
    #[cfg(feature = "tool-diff")]
    ("diff", Category::Dev),
    #[cfg(feature = "tool-id")]
    ("id", Category::Dev),
    #[cfg(feature = "tool-toml")]
    ("toml", Category::Dev),
    #[cfg(feature = "tool-path")]
    ("path", Category::Dev),
    #[cfg(feature = "tool-search")]
    ("search", Category::Dev),
    #[cfg(feature = "tool-rename")]
    ("rename", Category::Dev),
    #[cfg(feature = "tool-regex")]
    ("regex", Category::Text),
    #[cfg(feature = "tool-which")]
    ("which", Category::Dev),
    #[cfg(feature = "tool-stat")]
    ("stat", Category::Text),
    #[cfg(feature = "tool-text")]
    ("text", Category::Text),
    #[cfg(feature = "tool-wc")]
    ("wc", Category::Text),
];

impl Category {
    /// 展示顺序：先工具分类，内置最后。
    pub const ALL: [Self; 4] = [Self::Dev, Self::Text, Self::Image, Self::Builtin];

    /// 稳定的机器标识，进 `--json`；改它等于改契约。
    pub fn id(self) -> &'static str {
        match self {
            Self::Builtin => "builtin",
            Self::Dev => "dev",
            Self::Text => "text",
            Self::Image => "image",
        }
    }

    /// 人读标题。
    pub fn title(self) -> &'static str {
        match self {
            Self::Builtin => "内置",
            Self::Dev => "开发",
            Self::Text => "文本",
            Self::Image => "图像",
        }
    }

    /// 分类色。只用基础 16 色：跟随终端主题，深色与浅色都可读。
    pub fn style(self) -> Style {
        match self {
            Self::Builtin => Style::fg(36),
            Self::Dev => Style::fg(34),
            Self::Text => Style::fg(33),
            Self::Image => Style::fg(35),
        }
    }

    /// 排序键，与 [`ALL`](Self::ALL) 的顺序一致。
    pub fn rank(self) -> usize {
        Self::ALL
            .iter()
            .position(|category| *category == self)
            .unwrap_or(usize::MAX)
    }

    /// 按工具名查分类；未登记返回 `None`，由调用方决定如何兜底。
    pub fn of(tool: &str) -> Option<Self> {
        CATEGORIES
            .iter()
            .find(|(name, _)| *name == tool)
            .map(|(_, category)| *category)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_subcommand_has_category() {
        for sub in crate::command().get_subcommands() {
            if sub.get_name() == "help" {
                continue;
            }
            assert!(
                Category::of(sub.get_name()).is_some(),
                "子命令 {} 没登记分类（见 registry.rs 的 CATEGORIES）",
                sub.get_name()
            );
        }
    }

    #[test]
    fn category_table_has_no_stale_names() {
        for (name, _) in CATEGORIES {
            assert!(
                crate::command().find_subcommand(name).is_some(),
                "CATEGORIES 里的 {name} 已不是子命令"
            );
        }
    }

    #[test]
    fn ids_and_titles_are_unique() {
        for (index, category) in Category::ALL.iter().enumerate() {
            assert!(!category.id().is_empty());
            assert!(!category.title().is_empty());
            assert_eq!(category.rank(), index);
            for other in &Category::ALL[index + 1..] {
                assert_ne!(category.id(), other.id());
                assert_ne!(category.title(), other.title());
            }
        }
    }

    #[test]
    fn builtin_is_last() {
        assert_eq!(Category::ALL.last(), Some(&Category::Builtin));
    }
}
