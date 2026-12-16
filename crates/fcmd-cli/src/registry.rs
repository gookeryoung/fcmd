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

/// 工具元数据：分类口径见 ADR 0017；`read_only` 为真表示该工具的**任何调用**都不写用户文件、
/// 仓库或配置（`doctor` 会写数据目录探针、`adr new` 会建文件，因此都不算只读）。
/// 新增工具时在这里登记；示例是一两行能直接照着跑的命令，不写占位符尖括号。
pub struct ToolMeta {
    pub name: &'static str,
    pub category: Category,
    pub read_only: bool,
    pub examples: &'static [&'static str],
}

/// 新增工具时在这里选分类并补元数据；名称与 clap 子命令一致。
/// 工具级 feature 与 `Commands` / `tools/mod.rs` 用同一组 cfg（ADR 0014 P1）。
const CATEGORIES: &[ToolMeta] = &[
    #[cfg(feature = "tool-doctor")]
    ToolMeta {
        name: "doctor",
        category: Category::Builtin,
        read_only: false,
        examples: &["fcmd doctor --json"],
    },
    #[cfg(feature = "tool-config")]
    ToolMeta {
        name: "config",
        category: Category::Builtin,
        read_only: false,
        examples: &["fcmd config set output json"],
    },
    #[cfg(feature = "tool-cmd")]
    ToolMeta {
        name: "cmd",
        category: Category::Builtin,
        read_only: false,
        examples: &["fcmd cmd list", "fcmd cmd path"],
    },
    #[cfg(feature = "tool-completions")]
    ToolMeta {
        name: "completions",
        category: Category::Builtin,
        read_only: true,
        examples: &["fcmd completions bash"],
    },
    ToolMeta {
        name: "info",
        category: Category::Builtin,
        read_only: true,
        examples: &["fcmd info repo"],
    },
    ToolMeta {
        name: "tools",
        category: Category::Builtin,
        read_only: true,
        examples: &["fcmd tools --json"],
    },
    ToolMeta {
        name: "schema",
        category: Category::Builtin,
        read_only: true,
        examples: &["fcmd schema search --json"],
    },
    ToolMeta {
        name: "adr",
        category: Category::Repo,
        read_only: false,
        examples: &["fcmd adr", "fcmd adr check"],
    },
    #[cfg(feature = "tool-check")]
    ToolMeta {
        name: "check",
        category: Category::Repo,
        read_only: true,
        examples: &["fcmd check"],
    },
    ToolMeta {
        name: "bump",
        category: Category::Repo,
        read_only: false,
        examples: &["fcmd bump --dry-run"],
    },
    ToolMeta {
        name: "release",
        category: Category::Repo,
        read_only: false,
        examples: &["fcmd release --check"],
    },
    #[cfg(feature = "tool-git")]
    ToolMeta {
        name: "git",
        category: Category::Repo,
        read_only: false,
        examples: &["fcmd git clean --dry-run"],
    },
    #[cfg(feature = "tool-toolchain")]
    ToolMeta {
        name: "toolchain",
        category: Category::Repo,
        read_only: true,
        examples: &["fcmd toolchain"],
    },
    #[cfg(feature = "tool-diff")]
    ToolMeta {
        name: "diff",
        category: Category::File,
        read_only: true,
        examples: &["fcmd diff file a.txt b.txt"],
    },
    #[cfg(feature = "tool-filetime")]
    ToolMeta {
        name: "filetime",
        category: Category::File,
        read_only: false,
        examples: &[
            "fcmd filetime get README.md",
            "fcmd filetime set README.md --mtime @0 --dry-run",
        ],
    },
    #[cfg(feature = "tool-hash")]
    ToolMeta {
        name: "hash",
        category: Category::File,
        read_only: true,
        examples: &["fcmd hash README.md"],
    },
    #[cfg(feature = "tool-path")]
    ToolMeta {
        name: "path",
        category: Category::File,
        read_only: true,
        examples: &["fcmd path join a b"],
    },
    #[cfg(feature = "tool-rename")]
    ToolMeta {
        name: "rename",
        category: Category::File,
        read_only: false,
        examples: &[
            "fcmd rename replace old new *.txt --dry-run",
            "fcmd rename rules ./photos --rules @rename.json --dry-run",
        ],
    },
    #[cfg(feature = "tool-search")]
    ToolMeta {
        name: "search",
        category: Category::File,
        read_only: true,
        examples: &["fcmd search content src TODO"],
    },
    #[cfg(feature = "tool-which")]
    ToolMeta {
        name: "which",
        category: Category::File,
        read_only: true,
        examples: &["fcmd which git cargo"],
    },
    #[cfg(feature = "tool-code")]
    ToolMeta {
        name: "code",
        category: Category::Data,
        read_only: true,
        examples: &["fcmd code base64 hello"],
    },
    #[cfg(feature = "tool-csv")]
    ToolMeta {
        name: "csv",
        category: Category::Data,
        read_only: false,
        examples: &["fcmd csv show data.csv"],
    },
    #[cfg(feature = "tool-id")]
    ToolMeta {
        name: "id",
        category: Category::Data,
        read_only: true,
        examples: &["fcmd id uuid"],
    },
    #[cfg(feature = "tool-ini")]
    ToolMeta {
        name: "ini",
        category: Category::Data,
        read_only: false,
        examples: &[
            "fcmd ini list app.ini",
            "fcmd ini set app.ini server port 8080",
        ],
    },
    #[cfg(feature = "tool-ip")]
    ToolMeta {
        name: "ip",
        category: Category::Data,
        read_only: true,
        examples: &[
            "fcmd ip parse 192.168.1.10",
            "fcmd ip subnet 192.168.1.0 24",
        ],
    },
    #[cfg(feature = "tool-json")]
    ToolMeta {
        name: "json",
        category: Category::Data,
        read_only: true,
        examples: &[
            "fcmd json data.json",
            "fcmd json data.json --get data.items.0 --indent 4",
        ],
    },
    #[cfg(feature = "tool-rand")]
    ToolMeta {
        name: "rand",
        category: Category::Data,
        read_only: true,
        examples: &["fcmd rand password --length 20", "fcmd rand number 1 100"],
    },
    #[cfg(feature = "tool-toml")]
    ToolMeta {
        name: "toml",
        category: Category::Data,
        read_only: true,
        examples: &["fcmd toml get Cargo.toml package.version"],
    },
    #[cfg(feature = "tool-url")]
    ToolMeta {
        name: "url",
        category: Category::Data,
        read_only: true,
        examples: &[
            "fcmd url parse https://example.com/a?x=1",
            "fcmd url query https://example.com/?a=1 a",
        ],
    },
    #[cfg(feature = "tool-xml")]
    ToolMeta {
        name: "xml",
        category: Category::Data,
        read_only: true,
        examples: &[
            "fcmd xml pretty data.xml",
            "fcmd xml extract data.xml .//item/@id",
        ],
    },
    #[cfg(feature = "tool-yaml")]
    ToolMeta {
        name: "yaml",
        category: Category::Data,
        read_only: true,
        examples: &["fcmd yaml get deploy.yaml spec.replicas"],
    },
    #[cfg(feature = "tool-env")]
    ToolMeta {
        name: "env",
        category: Category::Data,
        read_only: false,
        examples: &["fcmd env list", "fcmd env set API_KEY --stdin"],
    },
    #[cfg(feature = "tool-color")]
    ToolMeta {
        name: "color",
        category: Category::Calc,
        read_only: true,
        examples: &[
            "fcmd color rgb2hex 255 136 0",
            "fcmd color hsl2rgb 30 100 50",
        ],
    },
    #[cfg(feature = "tool-conv")]
    ToolMeta {
        name: "conv",
        category: Category::Calc,
        read_only: true,
        examples: &["fcmd conv temp 100 c f"],
    },
    #[cfg(feature = "tool-date")]
    ToolMeta {
        name: "date",
        category: Category::Calc,
        read_only: true,
        examples: &["fcmd date add 2026-01-01 30"],
    },
    #[cfg(feature = "tool-math")]
    ToolMeta {
        name: "math",
        category: Category::Calc,
        read_only: true,
        examples: &["fcmd math sqrt 16"],
    },
    #[cfg(feature = "tool-stat")]
    ToolMeta {
        name: "stat",
        category: Category::Calc,
        read_only: true,
        examples: &["fcmd stat summarize data.txt"],
    },
    #[cfg(feature = "tool-case")]
    ToolMeta {
        name: "case",
        category: Category::Text,
        read_only: true,
        examples: &["fcmd case snake HelloWorld"],
    },
    #[cfg(feature = "tool-regex")]
    ToolMeta {
        name: "regex",
        category: Category::Text,
        read_only: true,
        examples: &["fcmd regex find [0-9]+ notes.txt"],
    },
    #[cfg(feature = "tool-text")]
    ToolMeta {
        name: "text",
        category: Category::Text,
        read_only: true,
        examples: &["fcmd text sort notes.txt"],
    },
    #[cfg(feature = "tool-wc")]
    ToolMeta {
        name: "wc",
        category: Category::Text,
        read_only: true,
        examples: &["fcmd wc README.md"],
    },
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
        meta(tool).map(|entry| entry.category)
    }
}

/// 按工具名取完整元数据；未登记返回 `None`。
pub fn meta(tool: &str) -> Option<&'static ToolMeta> {
    CATEGORIES.iter().find(|entry| entry.name == tool)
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
        for entry in CATEGORIES {
            assert!(
                crate::command().find_subcommand(entry.name).is_some(),
                "CATEGORIES 里的 {} 已不是子命令",
                entry.name
            );
        }
    }

    #[test]
    fn every_tool_has_metadata_with_examples() {
        for sub in crate::command().get_subcommands() {
            if sub.get_name() == "help" {
                continue;
            }
            let entry = meta(sub.get_name())
                .unwrap_or_else(|| panic!("子命令 {} 没登记元数据", sub.get_name()));
            assert!(
                !entry.examples.is_empty(),
                "{} 缺少用法示例",
                sub.get_name()
            );
            assert!(
                entry
                    .examples
                    .iter()
                    .all(|example| example.starts_with("fcmd ")),
                "{} 的示例应以 fcmd 开头",
                sub.get_name()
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
