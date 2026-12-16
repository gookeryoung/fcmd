# ADR 0023: 工具自描述链路：`schema`、`info` 元数据与文档命令门禁

Status: Implemented
Date: 2026-12-16
Related: `crates/fcmd-cli/src/tools/builtin/schema.rs`、`crates/fcmd-cli/src/tools/builtin/info.rs`、`crates/fcmd-cli/src/tools/builtin/list.rs`、`crates/fcmd-cli/src/tools/repo/check/commands.rs`、`crates/fcmd-cli/src/registry.rs`、[S0001](../specs/0001-cli-contract.md)、[S0005](../specs/0005-tool-contracts-governance.md)、[ADR 0014](0014-binary-installer-feature-switches-and-sdk.md)、[ADR 0017](0017-command-categories.md)、[ADR 0020](0020-check-command.md)

## 背景

v0.5.5 的工具清单只回答「有哪些工具、属于哪个分类、一句话做什么」。agent 与脚本要发现参数、默认值、可选值或子命令，只能解析 `fcmd <tool> --help` 的文本；文本会随 clap 版本与文案变化，不是稳定契约。`info` 也没有标注哪些工具只读、哪些会写盘，更没有可直接照跑的示例。

与此同时，工具重命名或删除子命令后，`README.md`、`AGENTS.md`、`docs/**` 与 `.agents/skills/**` 里的 `fcmd ...` 示例不会自动报错，只能靠人工发现漂移。`check` 已有文档 / 台账 / ADR 三项门禁（ADR 0020），缺的是命令引用这一面。

目标是在不改变既有工具行为与 `tools --json` 形状的前提下，补上「机器可读命令树 → 工具元数据 → 文档命令引用」的自描述链路。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
| --- | --- | --- | --- | --- | --- |
| D1 | 机器可读 schema | 新增常编译命令 `fcmd schema [TOOL] [--json]`，从 clap 命令树实时导出，`schema_version` 为 `fcmd-schema/1` | clap 树是唯一真源；新工具无需单独维护 schema 文件；机器可读且随二进制同版本 | ①手写 JSON schema 文件：与命令树必然漂移；②让每个工具自带 schema 片段：注册负担大且仍会和 clap 参数漂移；③只提供表格型 `info`：无法表达参数默认值与可选值 | `crates/fcmd-cli/src/tools/builtin/schema.rs`、`crates/fcmd-cli/src/lib.rs` |
| D2 | schema 形状与过滤 | 节点固定字段 `name` / `about` / `usage` / `aliases` / `args` / `subcommands`，参数固定 9 个字段；隐藏参数、自动帮助 / 版本参数、根级全局开关不进工具节点；未知工具退出 4、`error.kind="data"` | 固定键让消费者按 schema 解码；`root.build()` 先把 `fcmd <tool>` 的 bin_name 传播给子命令；退出码沿用 H6 | ①省略空字段：消费端要区分缺键与 null；②直接序列化 clap 内部 Debug：随 clap 版本泄露内部结构；③未知工具静默返回空列表：把拼写错误藏起来 | `crates/fcmd-cli/src/tools/builtin/schema.rs`、S0005 |
| D3 | `info` 元数据与 `--brief` | registry 的 `CATEGORIES` 升级为 `ToolMeta`，每工具登记 `read_only` 与 `examples`；`info --json` 追加 `read_only` / `mutates` / `usage` / `examples`；`--brief` 文本退化为名称索引、JSON 只留 `name` / `category` / `read_only` / `mutates`；`tools --json` 保持三字段不变 | `read_only` 明确写盘边界；`usage` 由 clap 生成；`examples` 是一两行可直接执行的命令；`tools` 旧形状不变，避免破坏现有调用 | ①让 `tools --json` 一起膨胀：破坏既有兼容形状；②自动从代码推断 `read_only`：无法可靠覆盖间接写盘；③示例写成占位符模板：agent 不能直接照跑 | `crates/fcmd-cli/src/registry.rs`、`crates/fcmd-cli/src/tools/builtin/list.rs`、`crates/fcmd-cli/src/tools/builtin/info.rs`、S0005 |
| D4 | 文档命令漂移门禁 | `check` 增加第四项 `commands`，默认四项都跑；扫描 README / AGENTS / docs / `.agents/skills` 的行内代码与围栏代码块，识别 `fcmd <工具> [子命令]`，检查工具存在与子命令属于该工具，接受可见别名；跳过 ADR / releases / benchmarks 等历史目录 | 门禁规则留在 CLI 一份（ADR 0020 I1）；历史记录允许保留旧命令；只查工具与子命令不校验参数和文件名，避免把示例当可执行测试 | ①外部脚本单独扫文档：第二套实现必然漂移；②连参数 / 文件名校验：示例会误报且难以维护；③扫描 ADR 与发布说明：历史文档会被新命令反向判红 | `crates/fcmd-cli/src/tools/repo/check/commands.rs`、`crates/fcmd-cli/src/tools/repo/check/mod.rs`、S0005 |
| D5 | 契约与兼容 | `schema` 与 `info` 都是兼容扩展；`check` 失败仍用退出 5、`error.kind="check_failed"`；`commands` 的 `checked` 是扫描文件数；S0001 / S0005 / README 同轮更新 | H5 / H6 不变；新字段只增不改；`info` 仍是 clap 树的展示视图 | ①为 commands 新增独立退出码：违反 H6 的 ABI 表；②把扫描命令数混进 `checked`：与其余三项「处理对象数」语义不一致 | S0001、S0005、README |

## 不变量

- **I1 schema 单一真源**：`fcmd schema` 只从 clap 命令树生成，不读取外部手写 schema 文件；新增工具只改命令树与注册表即可被发现。
- **I2 schema 版本稳定**：`schema_version` 为 `fcmd-schema/1`；字段只增不改，破坏性变化必须升版本号并写新 ADR；节点与参数键不省略。
- **I3 旧形状兼容**：`fcmd tools --json` 的每项仍只含 `name` / `category` / `about`；`info --json` 的新增字段是相容追加。
- **I4 命令门禁边界**：只判定工具名与子命令是否存在；接受工具可见别名；不解析参数、选项值或文件名；跳过历史目录。
- **I5 失败语义**：命令门禁发现未知工具 / 子命令时退出 5、`error.kind="check_failed"`，明细进入 `error.details[]`，`rule` 取 `unknown-tool` / `unknown-subcommand`。

## 方案

### 命令面

```text
fcmd schema [TOOL] [--json]
fcmd info [CATEGORY] [--brief] [--json]
fcmd check [--root DIR] [docs|constraints|adr|commands]
```

- `schema`、`info`、`tools` 与 `check` 一样常编译，不受工具级 feature 裁剪影响；
- `schema` 不给 `TOOL` 时按名称排序返回当前构建的全部工具；给定时只返回该工具，未知工具退出 4；
- `info --brief` 仅压缩展示字段，不改变 `info` 的数据来源与顺序；
- `check commands` 在文本模式输出 `✓ 命令门禁通过：<文件数> 个文件 · <命令数> 条命令`；默认不加 scope 时四项都跑，任何一项失败按 `check_failed` 汇总。

### schema 节点

- 工具节点字段：`name`、`about`、`usage`、`aliases`、`args`、`subcommands`；
- 参数节点字段：`name`、`long`、`short`、`value_name`、`required`、`default`、`possible_values`、`help`、`position`；
- 缺省值统一序列化为 `null` 或数组，不省略键；根级全局开关与 clap 自动生成的帮助 / 版本参数不进入各工具节点；
- 参数位置用 `position: true` 标记，选项用 `false` 标记。

### 命令门禁规则

- 扫描文件：`README.md`、`AGENTS.md`、`docs/**/*.md`、`.agents/skills/**/*.md`（存在才扫）；
- 解析范围：行内反引号代码与围栏代码块中的 `fcmd <工具> [子命令]`；
- 跳过历史目录：`docs/adr/**`、`docs/releases/**`、`docs/benchmarks/**`；
- 工具名与可见别名均可命中；工具存在但子命令未知报 `unknown-subcommand`；工具根命令不存在报 `unknown-tool`；
- token 必须以 ASCII 小写字母开头，避免把 `fcmd --version` 误判成工具；按字符边界扫描，中文 UTF-8 文本不会触发切片 panic。

### 兼容与迁移

- `tools --json` 与既有工具输出不变；`info --json` 只是增加字段；`schema` 与 `check commands` 是新命令 / 新 scope；
- 既有仓库无需迁移；文档里出现旧命令或已删除子命令时，`fcmd check` 会给出文件与规则明细，按提示修改即可；
- 回滚：删除 `schema` 命令与 `check commands` scope，恢复 `check` 为三项；`info` 的追加字段可保留不影响旧消费者（若需回退则旧消费者忽略未知字段）。

### 边界与例外

- schema 不承诺 clap 的 usage 文案跨版本稳定，只承诺字段结构稳定；`usage` 用于展示与调试，不用于参数解析；
- `info` 的 `read_only` 表示「任何调用都不写用户文件 / 仓库 / 配置」：`doctor`、`adr`、`bump`、`release`、`git`、`rename`、`csv`、`config` 为 false；
- `check commands` 不校验反引号之外的行内文本，也不校验命令参数语义；
- 语法错误、文件读取失败仍按 `check` 原有分类：非 UTF-8 退出 4、I/O 失败退出 1。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| 单元 | schema 导出过滤隐藏 / 帮助 / 全局参数与 bin_name 传播；`info` 元数据字段与 `--brief` 形状；`ToolMeta` 漏登记检查；命令扫描中的中文 UTF-8 边界、别名与跳过目录 | `crates/fcmd-cli/src/tools/builtin/schema.rs`、`crates/fcmd-cli/src/tools/builtin/list.rs`、`crates/fcmd-cli/src/tools/repo/check/commands.rs` |
| CLI E2E | `schema` 全量 / 单工具 / 未知工具退出 4；`info --json` 元数据与 `--brief`；`check` 四项默认与 `check commands` 成功 / 失败（5）及规则明细 | `crates/fcmd-cli/tests/cli_e2e/main.rs` |
| 仓库自检 | 本仓库 `fcmd check` 四项全绿；`scripts/ci/expected-tools.sh` 与 feature 矩阵把 `schema` 视为常编译命令 | `crates/fcmd-cli/tests/check_repo.rs`、`scripts/ci/check-features.sh` |

## 分期

| 期 | 内容 | 风险 |
| --- | --- | --- |
| **P0** | 新增 `schema` 命令、常编译注册、feature 矩阵断言、S0001 / S0005 契约与 E2E | 低：仅新增只读命令 |
| **P1** | registry 升级 `ToolMeta`，`info` 输出 `read_only` / `examples` / `usage`，新增 `--brief`，保持 `tools --json` 不变 | 低：兼容扩展字段 |
| **P2** | `check` 增加 `commands` scope 与文档命令扫描规则，补 E2E 与规格说明 | 中：文档扫描需避免 UTF-8 字节切片与误报历史文档 |

## 后果

- **正向**：工具能力可由机器读取，agent 不必解析帮助文本；`info` 明示读写边界与可运行示例；文档里的命令漂移在 `make check-fast` 就会暴露。
- **负向**：`check` 默认多扫一批 Markdown 文件，耗时略增；`schema` 输出依赖 clap 的结构变更，clap 大版本升级时需要复跑契约测试。
- **风险与缓解**：schema 字段变化 → `schema_version` 与 E2E 断言守住；文档命令误报 → 只查工具 / 子命令、跳过历史目录并接受别名。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
| --- | --- | --- | --- | --- |
| P0 | 已落地 | `crates/fcmd-cli/src/tools/builtin/schema.rs`、`crates/fcmd-cli/src/lib.rs`、`crates/fcmd-cli/src/registry.rs` | `crates/fcmd-cli/tests/cli_e2e/main.rs` | `22de548` |
| P1 | 已落地 | `crates/fcmd-cli/src/registry.rs`、`crates/fcmd-cli/src/tools/builtin/list.rs`、`crates/fcmd-cli/src/tools/builtin/info.rs` | `crates/fcmd-cli/src/tools/builtin/list.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs` | `e2e371f` |
| P2 | 已落地 | `crates/fcmd-cli/src/tools/repo/check/commands.rs`、`crates/fcmd-cli/src/tools/repo/check/mod.rs` | `crates/fcmd-cli/src/tools/repo/check/commands.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs` | `fcf2609` |

## 交接（会话结束更新）

- 当前阶段：P0 / P1 / P2 均已落地
- 已完成：`schema` 机器可读命令树、`info` 元数据与 `--brief`、`check commands` 文档命令漂移门禁；S0001 / S0005 / README 与 feature 矩阵同步
- 下一步：后续新增工具只改 clap 树与 `ToolMeta` 即可自动进入 `schema` / `info` / `check commands`，无需手写名单
- 已知坑：`schema` 过滤根级全局开关，工具参数若声明 `global = true` 也会被当作全局参数隐藏；`check commands` 不校验参数与文件名；历史文档目录保持跳过