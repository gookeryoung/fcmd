# ADR 0034: 工具模块分类布局、共享助手与单表注册

Status: Implemented
Date: 2026-12-16
Related: `crates/fcmd-cli/src/tools/mod.rs`、`crates/fcmd-cli/src/tools/common.rs`、`crates/fcmd-core/src/error.rs`、`crates/fcmd-core/src/output.rs`、`crates/fcmd-cli/src/lib.rs`、`crates/fcmd-cli/src/registry.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs`、[ADR 0001](0001-toolkit-architecture-and-distribution.md)、[ADR 0014](0014-binary-installer-feature-switches-and-sdk.md)、[ADR 0017](0017-command-categories.md)

## 背景

工具数量增长后，`crates/fcmd-cli/src/tools/` 变成扁平的一层文件：`release.rs`、`cmd.rs`、`adr.rs` 等单文件超过千行；`Commands` 枚举、`name()`、`dispatch()` 与 `registry.rs` 的 `CATEGORIES` 四处分别维护同一份 `#[cfg(feature = ...)]` 清单；git 调用、仓库识别、ini/env 读写、Markdown 遍历等逻辑在多个工具里重复；`tests/cli_e2e.rs` 单文件超过 150 个测试。结构臃肿且新增工具容易漏登记。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | 工具目录布局 | 按 `Category` 分为 `tools/{builtin,repo,file,data,calc,text}/`；超过约千行的工具拆成目录模块（`mod.rs` + 子模块 + `tests.rs`）；共享助手留在 `tools/` 根部 | 目录即分类，查找与边界清晰；拆分后单个文件可读；分类目录与 `Category` 一致，便于心智模型对齐 | 继续扁平维护：文件继续膨胀；按技术分层拆 `parser/format/xpath` 平级散落：找不到工具入口 | `crates/fcmd-cli/src/tools/mod.rs` |
| D2 | 工具注册单一事实源 | 用 `tools!` 声明表按分类列出每个工具的模块、`Args`、说明、`read_only`、别名、示例与 cfg；宏一次展开生成分类子模块声明、`Commands`、`name()`、`dispatch()` 与 `CATEGORIES`；`aliases` 放进 `ToolMeta` 由 `lib.rs` 的 `mut_subcommands` 注册 | 新增 / 裁剪工具只改 `Cargo.toml` feature 与 `tools!` 表一行，四处同步变成一处，漏登记被编译期挡住 | 保留枚举 + 手写 `name()` / `dispatch()` + 独立 `CATEGORIES`：四处漂移；运行时反射 / 动态插件：违背 ADR 0001 编译期枚举 | `crates/fcmd-cli/src/tools/mod.rs`、`crates/fcmd-cli/src/lib.rs`、`crates/fcmd-cli/src/registry.rs` |
| D3 | 跨工具共享助手 | `fcmd-core` 提供 `ExitCode::from_i32` / `error_kind`、`FcmdError::from_kind` / `to_json` 统一错误映射；`tools/` 根新增 `gitops`（git 命令执行与输出摘要）、`repo_profile`（fcmd / speeda 检测）、`io`（ini/env 读写错误统一）、`common::find_command`、`check::collect_markdown` | 消除各工具重复的外部命令调用、错误分类与仓库识别逻辑；行为只有一份，修一处全受益 | 各工具内部各写一份：行为漂移、修复漏改；把工具特有逻辑塞进 core：污染核心边界（H4 / AGENTS §5.2） | `crates/fcmd-core/src/error.rs`、`crates/fcmd-cli/src/tools/gitops.rs`、`crates/fcmd-cli/src/tools/repo_profile.rs`、`crates/fcmd-cli/src/tools/io.rs`、`crates/fcmd-cli/src/tools/common.rs` |
| D4 | 输出二分支助手 | `Printer::emit<T: Serialize>(data, text_fn)`：`--json` 时写标准信封，否则执行文本闭包；在明显二分支的工具中采用 | 去掉每个工具重复的 `if json { data } else { text }` 模板；统一信封路径 | 每个工具手写分支：重复且易漏写 `to_json`；改协议层：超出本轮范围 | `crates/fcmd-core/src/output.rs` |
| D5 | CLI E2E 测试组织 | `tests/cli_e2e.rs` 拆为 `tests/cli_e2e/main.rs` + 按领域划分的子模块 + `common/mod.rs` 集中放共享助手与 fixture | 单文件 150+ 测试难定位；领域模块降低冲突面；共享助手不再重复复制 | 保留单文件：继续膨胀；每个测试独立复制 helper：维护成本更高 | `crates/fcmd-cli/tests/cli_e2e/main.rs`、`crates/fcmd-cli/tests/cli_e2e/common/mod.rs` |
| D6 | 文档回填与门禁 | 同轮更新 AGENTS.md、`.agents/skills`、`docs/development.md`、S0001 / S0003 / S0004 / S0005 的来源路径与 ADR 落地表中的代码路径；新增工具步骤改写为 `tools!` 单表 + 分类目录 | H11 要求代码与文档同轮；`fcmd check adr` 校验落地表路径必须真实存在 | 只改代码不回填：门禁红且文档误导后续实现 | `docs/development.md`、`AGENTS.md` |

## 不变量

- **I1 对外契约零变化**：命令名、可见别名、`--json` 信封字段、退出码语义（H5 / H6）与既有测试覆盖项都不得因结构调整而变化；重构前已有的 E2E 测试项全部保留。
- **I2 单表注册**：新增或裁剪工具只允许改 `Cargo.toml` 的 feature 与 `tools/mod.rs` 的 `tools!` 表；`Commands`、分发、分类元数据由宏生成，不再手写第二份清单。
- **I3 目录即分类**：工具源码所在分类目录必须与 `tools!` 表中声明的 `Category` 一致；共享助手只放 `tools/` 根且不挂 builtin feature。
- **I4 依赖与安全约束不放松**：不新增第三方依赖、不引入 `unsafe`、不新增网络调用或后台服务。
- **I5 文档锚点真实**：文档与规格中引用的代码路径必须指向仓库内真实存在的文件。

## 方案

- `tools/mod.rs`：声明共享助手模块，声明唯一的工具表；声明表按 `builtin` / `repo` / `file` / `data` / `calc` / `text`（以及后续新增分类）分块组织，每项带 `#[cfg(feature = ...)]`、`Variant(module::Args)`、说明、`read_only`、别名与示例。
- `lib.rs`：`pub use tools::Commands`、`pub(crate) use tools::dispatch`，并在构造 clap 命令树时遍历 `CATEGORIES` 为子命令注册可见别名。
- `registry.rs`：`ToolMeta` 增加 `aliases`，`CATEGORIES` 改为复用 `tools::CATEGORIES`。
- 拆分后的目录模块（`adr/`、`check/`、`cmd/`、`release/`、`rename/`、`toolchain/`、`xml/`）保持原模块路径语义，跨模块引用改为 `crate::tools::...`。
- `fcmd-core/src/output.rs` 的 `Printer::emit` 集中处理 JSON 与非 JSON 二分支；`fcmd-core/src/error.rs` 的 `ExitCode::from_i32` / `error_kind` 与 `FcmdError::from_kind` / `to_json` 统一退出码与错误对象映射。
- `tests/cli_e2e/` 以 `main.rs` 为入口，`common/mod.rs` 汇聚共享助手与 fixture，领域子模块只写行为断言。

### 兼容与迁移

无对外破坏性变更。文档中的旧路径同轮替换为拆分后的真实路径；`fcmd check adr` 的落地状态锚点校验随之修复。

### 边界与例外

不统一 `json` / `toml` / `yaml` 的点路径查询语义（各自数据模型与错误口径不同，强行抽象会增加条件分支）；不为拆而拆，未超过可读规模的小工具保持单文件。

## 测试清单

- 单元：`crates/fcmd-core/src/error.rs`、`crates/fcmd-core/src/output.rs`、`crates/fcmd-cli/src/tools/repo_profile.rs` 及拆分后的工具模块 `tests` 子模块（`cargo test -p fcmd-core -p fcmd-cli --lib`）。
- CLI E2E：`crates/fcmd-cli/tests/cli_e2e/main.rs` 及各领域子模块（`cargo test -p fcmd-cli --test cli_e2e`，Windows 下 `cfg(unix)` 用例跳过）。
- 仓库自检：`make check`（含 `fcmd check adr`、`fcmd check commands`、文档与台账门禁）。

## 分期

| 期 | 内容 | 风险 |
|---|---|---|
| **P0** | 共享助手与 core 错误映射、超大文件拆分、分类目录 + `tools!` 单表注册、输出助手与 E2E 拆分、文档回填 | 中 |

## 后果

- **正向**：新增工具只改 feature 与 `tools!` 单表两处；重复逻辑集中；单个工具文件与 E2E 文件规模可控；目录结构直接对应 `fcmd tools` 分类。
- **负向**：`tools/mod.rs` 的单表较长；宏生成的符号跳转不如手写枚举直观；拆分目录增加一层模块嵌套。
- **风险与缓解**：宏语法要求分类块目录名与 `Category` 变体显式成对书写，已在 `tools!` 表中固定；移动文件后由 `cargo clippy -D warnings` + 全量测试 + `make check` 兜底。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P0 | 已落地 | `crates/fcmd-cli/src/tools/mod.rs`、`crates/fcmd-cli/src/tools/common.rs`、`crates/fcmd-cli/src/tools/gitops.rs`、`crates/fcmd-cli/src/tools/io.rs`、`crates/fcmd-cli/src/tools/repo_profile.rs`、`crates/fcmd-core/src/error.rs`、`crates/fcmd-core/src/output.rs`、`crates/fcmd-cli/src/lib.rs` | `crates/fcmd-core/src/output.rs`、`crates/fcmd-cli/src/tools/repo_profile.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs` | 430f971..d870e85 |

## 交接（会话结束更新）

- 当前阶段：P0 完成
- 已完成：共享助手、7 个超大工具拆分、分类目录与 `tools!` 单表、`Printer::emit`、E2E 拆分、文档路径回填
- 下一步：后续新工具按 `docs/development.md` §4 在分类目录落地并在 `tools!` 表登记
- 已知坑：`tools!` 分类块名（小写目录名）与 `Category` 变体名成对出现，不能省略；Windows 上 `cfg(unix)` 的 E2E 默认跳过