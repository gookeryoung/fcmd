//! 命令分类：只服务 CLI 的发现与展示，不参与任何工具逻辑。
//!
//! 分类按「工具」登记在 [`CATEGORIES`]，`fcmd tools` 与裸 `fcmd` 共用同一张表；
//! 漏登记会被 `every_subcommand_has_category` 测试挡住。展示顺序由 [`Category::ALL`]
//! 决定：按工作对象从「仓库」排到「文本」，内置命令垫底——它们是元命令，不该占住最常用的位置。
//!
//! 分类口径、归属理由与配色见 ADR 0017；新增工具先在这里选分类，再同步 S0001 的命令树表。

use fcmd_core::style::Style;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    /// 仓库治理：ADR、提交、发版、工具链。
    Repo,
    /// 文件系统对象：路径、查找、改名、差异、摘要。
    File,
    /// 内容的表示：格式、编码、标识值。
    Data,
    /// 数值与时间：表达式、统计、日期、单位。
    Calc,
    /// 文本内容：行、命名、正则、计数。
    Text,
    /// 图像处理（暂无工具，空分类不展示）。
    Image,
    /// 漏登记的兜底：正常构建里不该有工具落到这里（测试断言）。
    Other,
    /// fcmd 自身的运转命令（自检、配置、补全、索引）。
    Builtin,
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
    ("info", Category::Builtin),
    ("tools", Category::Builtin),
    ("schema", Category::Builtin),
    ("adr", Category::Repo),
    #[cfg(feature = "tool-check")]
    ("check", Category::Repo),
    ("bump", Category::Repo),
    ("release", Category::Repo),
    #[cfg(feature = "tool-git")]
    ("git", Category::Repo),
    #[cfg(feature = "tool-toolchain")]
    ("toolchain", Category::Repo),
    #[cfg(feature = "tool-diff")]
    ("diff", Category::File),
    #[cfg(feature = "tool-hash")]
    ("hash", Category::File),
    #[cfg(feature = "tool-path")]
    ("path", Category::File),
    #[cfg(feature = "tool-rename")]
    ("rename", Category::File),
    #[cfg(feature = "tool-search")]
    ("search", Category::File),
    #[cfg(feature = "tool-which")]
    ("which", Category::File),
    #[cfg(feature = "tool-code")]
    ("code", Category::Data),
    #[cfg(feature = "tool-csv")]
    ("csv", Category::Data),
    #[cfg(feature = "tool-id")]
    ("id", Category::Data),
    #[cfg(feature = "tool-json")]
    ("json", Category::Data),
    #[cfg(feature = "tool-toml")]
    ("toml", Category::Data),
    #[cfg(feature = "tool-conv")]
    ("conv", Category::Calc),
    #[cfg(feature = "tool-date")]
    ("date", Category::Calc),
    #[cfg(feature = "tool-math")]
    ("math", Category::Calc),
    #[cfg(feature = "tool-stat")]
    ("stat", Category::Calc),
    #[cfg(feature = "tool-case")]
    ("case", Category::Text),
    #[cfg(feature = "tool-regex")]
    ("regex", Category::Text),
    #[cfg(feature = "tool-text")]
    ("text", Category::Text),
    #[cfg(feature = "tool-wc")]
    ("wc", Category::Text),
];

impl Category {
    /// 展示顺序：按工作对象从仓库排到文本，兜底与内置收尾。
    pub const ALL: [Self; 8] = [
        Self::Repo,
        Self::File,
        Self::Data,
        Self::Calc,
        Self::Text,
        Self::Image,
        Self::Other,
        Self::Builtin,
    ];

    /// 稳定的机器标识，进 `--json`；改它等于改契约（ADR 0017 I2：只增不改）。
    pub fn id(self) -> &'static str {
        match self {
            Self::Repo => "repo",
            Self::File => "file",
            Self::Data => "data",
            Self::Calc => "calc",
            Self::Text => "text",
            Self::Image => "image",
            Self::Other => "other",
            Self::Builtin => "builtin",
        }
    }

    /// 人读标题。
    pub fn title(self) -> &'static str {
        match self {
            Self::Repo => "仓库",
            Self::File => "文件",
            Self::Data => "数据",
            Self::Calc => "计算",
            Self::Text => "文本",
            Self::Image => "图像",
            Self::Other => "其他",
            Self::Builtin => "内置",
        }
    }

    /// 分类色。只用基础 16 色（30–37 / 90–97）：跟随终端主题，深色与浅色都可读。
    pub fn style(self) -> Style {
        match self {
            Self::Repo => Style::fg(32),
            Self::File => Style::fg(34),
            Self::Data => Style::fg(33),
            Self::Calc => Style::fg(35),
            Self::Text => Style::fg(36),
            Self::Image => Style::fg(95),
            Self::Other => Style::fg(37),
            Self::Builtin => Style::fg(90),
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

/// `fcmd info <分类>` 用它解析位置参数：可选值就是 `--json` 里的分类 id，
/// 非法取值由 clap 报用法错误（退出 2），不给工具层再造一套校验。
impl clap::ValueEnum for Category {
    fn value_variants<'a>() -> &'a [Self] {
        &Self::ALL
    }

    fn to_possible_value(&self) -> Option<clap::builder::PossibleValue> {
        Some(clap::builder::PossibleValue::new(self.id()))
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
    fn no_tool_falls_into_other() {
        // `other` 只是漏登记时的兜底：真实工具落到这里说明分类表写错了。
        for sub in crate::command().get_subcommands() {
            assert_ne!(
                Category::of(sub.get_name()),
                Some(Category::Other),
                "子命令 {} 被登记成了兜底分类 other",
                sub.get_name()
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

    #[test]
    fn every_title_is_two_hanzi() {
        // `list.rs` 按「标题 4 列 + `[id]` + 2 空格」对齐名称（`prefix_width`）。
        for category in Category::ALL {
            assert_eq!(
                category.title().chars().count(),
                2,
                "分类 {} 的标题不是两个汉字",
                category.id()
            );
        }
    }

    #[test]
    fn value_enum_exposes_every_id() {
        use clap::ValueEnum;
        for category in Category::value_variants() {
            assert_eq!(
                category
                    .to_possible_value()
                    .map(|value| value.get_name().to_string()),
                Some(category.id().to_string()),
                "分类 {} 的可选值不一致",
                category.id()
            );
        }
    }
}
