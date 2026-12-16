//! 工具目录与总表。
//!
//! 工具按 [`crate::registry::Category`] 分组放在子目录里（`builtin/`、`repo/`、`file/`、
//! `data/`、`calc/`、`text/`、`system/`）；跨工具复用的助手（`common` / `io` / `gitops` /
//! `repo_profile` / `fnmatch` / `replacement`）留在本层。每个工具模块暴露 `NAME` / `Args` /
//! `run(ctx, args)`。
//!
//! 新增一个工具只改两处：
//! 1. 在 `crates/fcmd-cli/Cargo.toml` 加 `tool-<name>` feature；
//! 2. 按分类建好模块文件，并在本文件底部的 `tools!` 表里加一行（模块、Args、说明、别名、
//!    只读标记与示例）。
//!
//! 模块声明、`Commands` 枚举与 `name`、`dispatch` 分发、`CATEGORIES` 分类表都由这张表展开；
//! 不再需要逐处同步，漏填会被 `every_subcommand_has_category` 等测试挡下来。
//! 不要在这里做动态加载：工具是编译期固定的，帮助、版本、`--json` 才能保持一致。
//! 命令树或分类变化时同轮更新 S0001 与 ADR 0017 的记录。

// 跨工具复用的助手：不属于任何单个工具，feature 门控按被谁使用来定（ADR 0014 P1）。
pub(crate) mod common;
#[cfg(any(feature = "tool-search", feature = "tool-diff", feature = "tool-taskk"))]
pub(crate) mod fnmatch;
pub(crate) mod gitops;
pub(crate) mod io;
#[cfg(any(feature = "tool-regex", feature = "tool-rename"))]
pub(crate) mod replacement;
pub(crate) mod repo_profile;

/// 单表声明全部工具：一次展开模块树、clap 子命令、名称 / 分发与分类元数据。
///
/// 每个分类块对应一个同名目录，块内列该分类的工具；`#[cfg(...)]` 原样贴到模块声明、
/// 枚举变体、匹配分支与分类表项上，保证 feature 裁剪时四处一致。
macro_rules! tools {
    (
        $(
            $dir:ident : $category:ident {
                $(
                    $(#[$attr:meta])*
                    $variant:ident($module:ident :: $args:ident) {
                        doc: $doc:literal,
                        read_only: $read_only:literal,
                        aliases: [$($alias:literal),* $(,)?],
                        examples: [$($example:literal),+ $(,)?] $(,)?
                    }
                )*
            }
        )*
    ) => {
        $(
            pub mod $dir {
                $(
                    $(#[$attr])*
                    pub mod $module;
                )*
            }
        )*

        /// 顶层子命令：由 `tools!` 表生成，变体的文档即 clap 的一句话说明。
        #[derive(Debug, clap::Subcommand)]
        pub enum Commands {
            $(
                $(
                    $(#[$attr])*
                    #[doc = $doc]
                    $variant($dir::$module::$args),
                )*
            )*
        }

        impl Commands {
            /// 工具注册名，与 clap 子命令一致（`--json` 信封的 `tool` 字段）。
            pub fn name(&self) -> &'static str {
                match self {
                    $(
                        $(
                            $(#[$attr])*
                            Self::$variant(_) => $dir::$module::NAME,
                        )*
                    )*
                }
            }
        }

        /// 把已解析的子命令分发到工具实现；`cmd run` 的进程内转派也走这里。
        pub(crate) fn dispatch(
            ctx: &::fcmd_core::Ctx,
            subcommand: &Commands,
        ) -> ::fcmd_core::ToolResult {
            match subcommand {
                $(
                    $(
                        $(#[$attr])*
                        Commands::$variant(args) => $dir::$module::run(ctx, args),
                    )*
                )*
            }
        }

        /// 分类元数据：`fcmd tools` / `fcmd info` 与 `registry::meta` 共用这一张表。
        pub(crate) const CATEGORIES: &[crate::registry::ToolMeta] = &[
            $(
                $(
                    $(#[$attr])*
                    crate::registry::ToolMeta {
                        name: $dir::$module::NAME,
                        category: crate::registry::Category::$category,
                        read_only: $read_only,
                        aliases: &[$($alias),*],
                        examples: &[$($example),+],
                    },
                )*
            )*
        ];
    };
}

tools! {
    builtin: Builtin {
        #[cfg(feature = "tool-doctor")]
        Doctor(doctor::DoctorArgs) {
            doc: "环境自检：运行形态、数据目录、解释器",
            read_only: false,
            aliases: [],
            examples: ["fcmd doctor --json"],
        }
        #[cfg(feature = "tool-config")]
        Config(config::ConfigArgs) {
            doc: "读写 $FCMD_HOME/config.toml",
            read_only: false,
            aliases: [],
            examples: ["fcmd config set output json"],
        }
        #[cfg(feature = "tool-cmd")]
        Cmd(cmd::CmdArgs) {
            doc: "持久化用户命令库：列出、校验与运行命令预设（commands.yaml / commands/）",
            read_only: false,
            aliases: [],
            examples: ["fcmd cmd list", "fcmd cmd path"],
        }
        #[cfg(feature = "tool-completions")]
        Completions(completions::CompletionsArgs) {
            doc: "生成 bash / zsh / fish / PowerShell 补全脚本",
            read_only: true,
            aliases: [],
            examples: ["fcmd completions bash"],
        }
        Info(info::InfoArgs) {
            doc: "列出全部工具及一句话说明（可按分类筛选）",
            read_only: true,
            aliases: [],
            examples: ["fcmd info repo"],
        }
        Tools(list::ToolsArgs) {
            doc: "列出全部工具名称（说明见 `info`，可按分类筛选）",
            read_only: true,
            aliases: [],
            examples: ["fcmd tools --json"],
        }
        Schema(schema::SchemaArgs) {
            doc: "机器可读的工具 schema（参数、默认值、可选值与子命令）",
            read_only: true,
            aliases: [],
            examples: ["fcmd schema search --json"],
        }
    }
    repo: Repo {
        Adr(adr::AdrArgs) {
            doc: "ADR 一览、落地校验与起草（docs/adr）",
            read_only: false,
            aliases: [],
            examples: ["fcmd adr", "fcmd adr check"],
        }
        #[cfg(feature = "tool-check")]
        Check(check::CheckArgs) {
            doc: "仓库治理门禁：文档链接 / 锚点 / 表格 / 引用，硬约束台账，ADR 落地表",
            read_only: true,
            aliases: [],
            examples: ["fcmd check"],
        }
        Bump(bump::BumpArgs) {
            doc: "同步版本号：workspace 版本与 Cargo.lock（默认 patch+1）",
            read_only: false,
            aliases: [],
            examples: ["fcmd bump --dry-run"],
        }
        Release(release::ReleaseArgs) {
            doc: "发布新版本：预检、版本同步、说明骨架、门禁、提交、tag、推送",
            read_only: false,
            aliases: [],
            examples: ["fcmd release --check"],
        }
        #[cfg(feature = "tool-git")]
        Git(git::GitArgs) {
            doc: "Git 仓库：初始化、提交、清理、推送、拉取",
            read_only: false,
            aliases: ["gitt", "gittool"],
            examples: ["fcmd git clean --dry-run"],
        }
        #[cfg(feature = "tool-toolchain")]
        Toolchain(toolchain::ToolchainArgs) {
            doc: "外部工具链体检：按仓库画像检查 make 目标需要的命令与版本",
            read_only: true,
            aliases: [],
            examples: ["fcmd toolchain"],
        }
    }
    file: File {
        #[cfg(feature = "tool-diff")]
        Diff(diff::DiffArgs) {
            doc: "文本文件 unified diff 与目录差异",
            read_only: true,
            aliases: ["textdiff"],
            examples: ["fcmd diff file a.txt b.txt"],
        }
        #[cfg(feature = "tool-filetime")]
        Filetime(filetime::FiletimeArgs) {
            doc: "读取与设置文件时间戳（modified / accessed / created）",
            read_only: false,
            aliases: [],
            examples: [
                "fcmd filetime get README.md",
                "fcmd filetime set README.md --mtime @0 --dry-run",
            ],
        }
        #[cfg(feature = "tool-hash")]
        Hash(hash::HashArgs) {
            doc: "计算摘要：文件、目录批量或标准输入",
            read_only: true,
            aliases: [],
            examples: ["fcmd hash README.md"],
        }
        #[cfg(feature = "tool-path")]
        Path(path::PathArgs) {
            doc: "路径：拼接、规范化、相对化、拆分与差异比较",
            read_only: true,
            aliases: ["pathtool"],
            examples: ["fcmd path join a b"],
        }
        #[cfg(feature = "tool-rename")]
        Rename(rename::RenameArgs) {
            doc: "批量重命名文件名主干",
            read_only: false,
            aliases: ["filerename"],
            examples: [
                "fcmd rename replace old new *.txt --dry-run",
                "fcmd rename rules ./photos --rules @rename.json --dry-run",
            ],
        }
        #[cfg(feature = "tool-search")]
        Search(search::SearchArgs) {
            doc: "按文件名或内容递归搜索目录",
            read_only: true,
            aliases: ["filesearch"],
            examples: ["fcmd search content src TODO"],
        }
        #[cfg(feature = "tool-which")]
        Which(which::WhichArgs) {
            doc: "查找可执行命令路径",
            read_only: true,
            aliases: ["wch"],
            examples: ["fcmd which git cargo"],
        }
    }
    data: Data {
        #[cfg(feature = "tool-code")]
        Code(code::CodeArgs) {
            doc: "Base64 / Hex / URL / HTML / ROT13 编解码",
            read_only: true,
            aliases: ["codetool"],
            examples: ["fcmd code base64 hello"],
        }
        #[cfg(feature = "tool-csv")]
        Csv(csv::CsvArgs) {
            doc: "CSV 预览、JSON 转换、列筛选与合并",
            read_only: false,
            aliases: ["csvtool"],
            examples: ["fcmd csv show data.csv"],
        }
        #[cfg(feature = "tool-id")]
        Id(id::IdArgs) {
            doc: "UUID、时间戳与随机字符串",
            read_only: true,
            aliases: ["idtool"],
            examples: ["fcmd id uuid"],
        }
        #[cfg(feature = "tool-ini")]
        Ini(ini::IniArgs) {
            doc: "读写 INI 文件：取值、段列表、键列表与设置",
            read_only: false,
            aliases: ["inifile"],
            examples: [
                "fcmd ini list app.ini",
                "fcmd ini set app.ini server port 8080",
            ],
        }
        #[cfg(feature = "tool-ip")]
        Ip(ip::IpArgs) {
            doc: "IP 地址解析、子网计算与格式校验",
            read_only: true,
            aliases: ["iptool"],
            examples: [
                "fcmd ip parse 192.168.1.10",
                "fcmd ip subnet 192.168.1.0 24",
            ],
        }
        #[cfg(feature = "tool-json")]
        Json(json::JsonArgs) {
            doc: "校验、格式化或压缩 JSON",
            read_only: true,
            aliases: [],
            examples: [
                "fcmd json data.json",
                "fcmd json data.json --get data.items.0 --indent 4",
            ],
        }
        #[cfg(feature = "tool-rand")]
        Rand(rand::RandArgs) {
            doc: "强密码、随机整数、随机字符串与随机字节",
            read_only: true,
            aliases: ["randtool"],
            examples: ["fcmd rand password --length 20", "fcmd rand number 1 100"],
        }
        #[cfg(feature = "tool-toml")]
        Toml(toml::TomlArgs) {
            doc: "TOML 取值、顶层键、JSON 格式化与语法校验",
            read_only: true,
            aliases: ["tomltool"],
            examples: ["fcmd toml get Cargo.toml package.version"],
        }
        #[cfg(feature = "tool-url")]
        Url(url::UrlArgs) {
            doc: "URL 拆分、查询参数与基础 URL 提取",
            read_only: true,
            aliases: ["urltool"],
            examples: [
                "fcmd url parse https://example.com/a?x=1",
                "fcmd url query https://example.com/?a=1 a",
            ],
        }
        #[cfg(feature = "tool-xml")]
        Xml(xml::XmlArgs) {
            doc: "XML 格式化、压缩、XPath 子集提取与良构校验",
            read_only: true,
            aliases: ["xmltool"],
            examples: [
                "fcmd xml pretty data.xml",
                "fcmd xml extract data.xml .//item/@id",
            ],
        }
        #[cfg(feature = "tool-yaml")]
        Yaml(yaml::YamlArgs) {
            doc: "YAML 取值、顶层键、JSON 转换与语法校验",
            read_only: true,
            aliases: ["yamltool"],
            examples: ["fcmd yaml get deploy.yaml spec.replicas"],
        }
        #[cfg(feature = "tool-env")]
        Env(env::EnvArgs) {
            doc: "管理项目 .env 环境变量：列出、读取、设置、删除、导出与校验",
            read_only: false,
            aliases: [],
            examples: ["fcmd env list", "fcmd env set API_KEY --stdin"],
        }
    }
    calc: Calc {
        #[cfg(feature = "tool-color")]
        Color(color::ColorArgs) {
            doc: "HEX / RGB / HSL 颜色换算",
            read_only: true,
            aliases: ["colortool"],
            examples: [
                "fcmd color rgb2hex 255 136 0",
                "fcmd color hsl2rgb 30 100 50",
            ],
        }
        #[cfg(feature = "tool-conv")]
        Conv(conv::ConvArgs) {
            doc: "长度、重量、温度与数据大小换算",
            read_only: true,
            aliases: ["convtool"],
            examples: ["fcmd conv temp 100 c f"],
        }
        #[cfg(feature = "tool-date")]
        Date(date::DateArgs) {
            doc: "ISO 日期加减、工作日、差值与比较",
            read_only: true,
            aliases: ["calcdate"],
            examples: ["fcmd date add 2026-01-01 30"],
        }
        #[cfg(feature = "tool-math")]
        Math(math::MathArgs) {
            doc: "安全表达式求值、平方根、幂与阶乘",
            read_only: true,
            aliases: ["mathtool"],
            examples: ["fcmd math sqrt 16"],
        }
        #[cfg(feature = "tool-stat")]
        Stat(stat::StatArgs) {
            doc: "统计数据：均值、中位数、百分位、样本方差与标准差",
            read_only: true,
            aliases: ["stattool"],
            examples: ["fcmd stat summarize data.txt"],
        }
        #[cfg(feature = "tool-time")]
        Time(time::TimeArgs) {
            doc: "当前时间、解析、Unix 时间戳、时区转换与系统时区（默认 UTC+8）",
            read_only: true,
            aliases: ["timetool"],
            examples: ["fcmd time now", "fcmd time fromunix 0", "fcmd time tz"],
        }
    }
    text: Text {
        #[cfg(feature = "tool-ascii")]
        Ascii(ascii::AsciiArgs) {
            doc: "字符与 Unicode 码点互查、码点表",
            read_only: true,
            aliases: ["asciitool"],
            examples: ["fcmd ascii char A", "fcmd ascii table"],
        }
        #[cfg(feature = "tool-case")]
        Case(case::CaseArgs) {
            doc: "命名风格转换：snake / camel / pascal / kebab",
            read_only: true,
            aliases: ["casetool"],
            examples: ["fcmd case snake HelloWorld"],
        }
        #[cfg(feature = "tool-pad")]
        Pad(pad::PadArgs) {
            doc: "文本左 / 右 / 居中 / 两端对齐",
            read_only: true,
            aliases: ["padtool"],
            examples: ["fcmd pad left hi --width 10", "fcmd pad center hi --width 10"],
        }
        #[cfg(feature = "tool-regex")]
        Regex(regex::RegexArgs) {
            doc: "正则匹配、整串匹配、查找、替换与分割（支持 i / m / s 标志）",
            read_only: true,
            aliases: ["regextool"],
            examples: ["fcmd regex find [0-9]+ notes.txt"],
        }
        #[cfg(feature = "tool-text")]
        Text(text::TextArgs) {
            doc: "文本文件行排序、去重与大小写转换",
            read_only: true,
            aliases: ["txttool"],
            examples: ["fcmd text sort notes.txt"],
        }
        #[cfg(feature = "tool-wc")]
        Wc(wc::WcArgs) {
            doc: "统计行数、词数、字节数",
            read_only: true,
            aliases: [],
            examples: ["fcmd wc README.md"],
        }
    }
    system: System {
        #[cfg(feature = "tool-sysinfo")]
        Sysinfo(sysinfo::SysinfoArgs) {
            doc: "收集并打印系统信息：操作系统、CPU、内存、交换区、磁盘与开机时间",
            read_only: true,
            aliases: [],
            examples: ["fcmd sysinfo", "fcmd sysinfo --json"],
        }
        #[cfg(feature = "tool-taskk")]
        Taskk(taskk::TaskkArgs) {
            doc: "按命令名模式、监听端口或 PID 终止进程",
            read_only: false,
            aliases: [],
            examples: [
                "fcmd taskk py --dry-run",
                "fcmd taskk -P 8080",
                "fcmd taskk -I 12345",
            ],
        }
    }
}
