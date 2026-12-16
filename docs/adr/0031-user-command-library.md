# ADR 0031: 持久化用户命令库（commands.yaml 与 commands/ 双形态）

Status: Implemented
Date: 2026-12-16
Related: `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs`、`crates/fcmd-cli/src/lib.rs`、`crates/fcmd-cli/src/registry.rs`、`crates/fcmd-cli/src/tools/mod.rs`、`crates/fcmd-cli/Cargo.toml`、[S0001](../specs/0001-cli-contract.md)、[S0005](../specs/0005-tool-contracts-governance.md)、[ADR 0004](0004-config-file-toml-schema.md)、[ADR 0014](0014-binary-installer-feature-switches-and-sdk.md)、[ADR 0019](0019-dry-run-apply-convention.md)、[ADR 0026](0026-yaml-tool.md)、[ADR 0027](0027-portable-machine-output.md)、[ADR 0028](0028-error-self-correction.md)、[ADR 0030](0030-env-tool-and-wsl-config-writes.md)

## 背景

当前 `$FCMD_HOME` 下唯一的持久化配置是 `config.toml`，只允许 `output` / `color` / `quiet` 三个全局扁平键（ADR 0004 D2 / I5），而且 ADR 0004 明确「配置不参与工具级参数」。用户反复执行同一条带固定参数的命令（例如 `fcmd check`、`fcmd search content . TODO`、`fcmd json --indent 2 file.json`）时，没有地方保存，只能靠 shell alias（跨平台不一致、`uvx fcmd` 下不可见）或手工重敲。

需要增加一个**持久化用户命令库**：用户把命名好的 fcmd 命令组合写入 `$FCMD_HOME`，之后按名字执行，并继续复用 fcmd 的 clap 校验、JSON 信封（H5）与退出码（H6）。存储按两种形态等价支持：

- 单文件 `$FCMD_HOME/commands.yaml`（一个文件里多条命令，适合少量命令与整文件版本化）；
- 目录 `$FCMD_HOME/commands/<name>.yaml`（一命令一文件，适合命令多、按文件拆分与脚本生成）。

> 文件名采用 ASCII 的 `commands.yaml` / `commands/`（等价于需求里说的 `命令.yaml` / `命令/` 模式）：
> 仓库约定文件名用英文（AGENTS §5.1），也避开 Windows 旧控制台与 WSL/Windows 共用 `FCMD_HOME` 时的中文路径编码风险。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | 范围与命名 | 新增顶层工具 `fcmd cmd`（分类 `builtin`，feature `tool-cmd`）管理 `$FCMD_HOME` 下的用户命令库；同时支持 `commands.yaml` 与 `commands/<name>.yaml` 两种布局；P0 的命令是**内置 fcmd 工具调用的命名预设**（`fcmd: [tool, args...]`），由 `fcmd cmd run <NAME>` 进程内转派 | 需要持久化常用命令组合；预设可原样复用 clap 校验、上下文、信封与退出码；进程内转派不依赖 PATH 上有 `fcmd`（`uvx fcmd` 形态下也可用）；不改 `config.toml` 的三键边界 | ①给内置工具隐式注入默认参数：改变既有命令行为，优先级与覆盖难推理，破坏 ADR 0004「配置不参与工具级参数」；②把自定义命令动态挂成顶层 `fcmd <name>`：与内置工具/别名冲突，`info` / `schema` / 补全无法静态枚举，拼错语义漂移；③并入 `config`：`config` 必须能在坏配置下运行且只管三键；④项目本地 `.fcmd/commands.yaml` 自动加载：打开任意仓库即执行仓库内命令，缺信任边界；⑤字面中文文件名 `命令.yaml` / `命令/`：违背仓库英文文件名约定，Windows 控制台与共享 `FCMD_HOME` 有编码风险 | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs`、`crates/fcmd-cli/src/lib.rs`、`crates/fcmd-cli/src/registry.rs`、`crates/fcmd-cli/Cargo.toml` |
| D2 | 存储布局与合并 | `commands.yaml` 顶层只允许 `commands:` 映射（键为命令名，值为命令体）；`commands/` 只扫描直接子级、非隐藏、扩展名为 `.yaml` 的普通文件，文件名主干为命令名，文件内容即命令体；两处加载后合并为同一张 `name -> 定义` 表；同名（同文件重复键、目录内或跨来源）一律数据错误 `cmd.duplicate-name`（退出 4），不覆盖；两处都不存在视为空库；其它条目忽略 | 双形态是用户要求；一命令一文件便于 dotfiles 拆分与脚本生成；文件名即命令名避免内容与文件名漂移；同名报错沿用 ADR 0004 D3「坏配置不静默忽略」 | ①目录覆盖单文件或按读取顺序后者覆盖前者：改了不生效且难排查；②递归扫描子目录：命名空间、排序与冲突来源复杂；③同时接受 `.yml` / `.yaml`：同 stem 两个文件语义不明；④目录文件内再写 `name` 字段：与文件名不一致时以谁为准 | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs` |
| D3 | 命令体 schema 与校验 | 命令体严格两字段（`deny_unknown_fields`）：`description` 为可选单行字符串（trim 后为空视为缺省，含换行拒绝）；`fcmd` 为必填非空字符串数组，第 1 项是当前构建已编译的内置工具名或可见别名，其余为固定参数；仅支持整元素 `{args}` 占位符（不拆分、不插值、不经 shell）；目标不能是 `cmd` 自身（按 `invalid-schema` 拒绝）。命令名匹配 `^[a-z][a-z0-9_-]{0,31}$`，不得与内置工具名、可见别名或 `help` 同名（`cmd.reserved-name`）。YAML 只接受单文档 UTF-8（剥 BOM）；未知字段、缺字段、空 `fcmd`、未知工具、非法名、重复名均为数据错误（退出 4，`kind="data"`） | 严格 schema 防拼写静默失效（ADR 0004 D3、ADR 0028）；数组形式避免 shell 方言与跨平台转义；ASCII 小写名规避大小写不敏感文件系统与补全问题；整元素替换不引入注入面 | ①`command: "shell 字符串"`：shell 方言、引号转义、注入与 Windows/Unix 差异；②容忍未知字段：拼错看起来成功；③任意 Unicode 或大写名称：文件名大小写与终端宽度问题；④整串参数模板插值：需要额外的转义与拆分规则 | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs` |
| D4 | 命令面与执行契约 | 子命令：`path` / `list` / `show <NAME>` / `validate` / `run <NAME> [--dry-run] [-- <ARG>...]`。`run` 把每个 `{args}` 元素替换为 `--` 后的全部参数；命令没有 `{args}` 却给了附加参数则退出 4（`cmd.unexpected-args`）。随后按展开后的 `fcmd: [tool, ...]` 经同一棵 clap 命令树与工具实现**进程内转派**，继承外层全局开关；对 `fcmd:` 命令，输出、JSON 信封的 `tool` 字段与退出码必须与直接执行展开后的命令一致，`cmd` 不二次包装。仅转派前失败由 `tool:"cmd"` 报错（退出 4）。`--dry-run` 只输出展开结果、不调用工具（ADR 0019）；`path` 永不解析命令库；`list` 按名排序；`show` 输出单条；`validate` 汇总全部问题，失败时明细放 `error.details[]` | 显式子命令避免顶层污染；进程内转派保证 H3/H5/H6，不依赖子进程 PATH 或 Python/二进制形态；`validate` 与 `yaml validate` 同为输入数据校验，退出 4 | ①子进程调用 `fcmd`：`uvx` 下入口不稳定、多一次启动、两种运行形态易分叉；②`cmd run --json` 外层再包一份内层结果：与直接调用不同源，消费方要解两层；③把 `run` 单独做成工具而管理放 `cmd`：同一功能两个入口；④`validate` 失败用退出 5：5 是治理门禁已执行但结论不合规，不是输入数据不合法 | `crates/fcmd-cli/src/lib.rs`、`crates/fcmd-cli/src/tools/builtin/cmd/mod.rs` |
| D5 | 加载时机与错误隔离 | 命令库只由 `fcmd cmd` 按需加载（懒加载）；`commands.yaml` / `commands/` 损坏不影响其它工具（`hash`、`config`、`doctor`、`tools`、`schema` 等）。在 `cmd` 内采用整库严格模式：任一文件或条目非法即失败（退出 4，指明文件与命令名）；`cmd path` 不加载不报错。P0 的 `cmd` 只读，不写任何文件（没有 `set` / `new` / `edit`） | 可选用户数据不应把整个 CLI 锁死（ADR 0004 D5 的例外只给全局 config）；懒加载让未用 `cmd` 的调用零解析成本（ADR 0029）；只读范围最小，写盘能力另行设计 | ①随 `config.toml` 一起在启动时加载：一个笔误让所有命令退出 3；②忽略坏条目继续运行：静默失败；③P0 提供 `cmd set` 写 YAML：要处理注释保留、覆盖与原子写，超出本轮需求 | `crates/fcmd-cli/src/lib.rs`、`crates/fcmd-cli/src/tools/builtin/cmd/mod.rs` |
| D6 | 输出、错误与路径 | `path` / `list` / `show` / `validate` / `run --dry-run` 的 JSON 信封为 `tool:"cmd"`，字段见方案；`run` 实际执行时保持被调工具的 `tool`、信封与退出码。路径字段按 ADR 0027 用 `/` 分隔；`source` 相对 `$FCMD_HOME` 展示。错误带稳定 `code` 与单句 `hint`（ADR 0028）：`cmd.invalid-yaml` / `cmd.invalid-schema` / `cmd.invalid-utf8` / `cmd.invalid-name` / `cmd.reserved-name` / `cmd.unknown-tool` / `cmd.duplicate-name` / `cmd.unknown-command` / `cmd.unexpected-args` / `cmd.validate-failed`（退出 4，`kind="data"`）；`cmd.read-failed`（读取 IO 失败，退出 1，`kind="failure"`）；`cmd.invalid-path`（`commands.yaml` 不是普通文件或 `commands` 不是目录，退出 3，`kind="precondition"`）。`cmd validate` 聚合多个问题时错误码为 `cmd.validate-failed`，`error.details[]` 每项 `{file, name?, rule, message}`，`rule` 取 `invalid-utf8` / `invalid-yaml` / `invalid-schema` / `invalid-name` / `reserved-name` / `unknown-tool` / `duplicate-name`；其它子命令遇坏库时取首个问题的 `cmd.<rule>`。不新增退出码与信封字段 | H5 / H6 / ADR 0027 / ADR 0028；未知工具等输入类错误沿用 `schema` 退出 4 的既有口径 | ①自造退出码或新增顶层信封字段；②错误只给文案不给 code/hint；③未知命令用退出 3：3 表示前置条件（缺工具、目录不可写），不是名称不存在 | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs`、`docs/specs/0005-tool-contracts-governance.md` |
| D7 | 依赖、feature 与性能 | 复用既有 `serde_yaml_ng`（ADR 0026 的 workspace 依赖），新增 feature `tool-cmd = ["dep:serde_yaml_ng"]` 并加入 `full`，不新增第三方 crate；`cmd` 登记为 `builtin`、`read_only = false`（`run` 可转派写盘工具），示例用无需配置即可跑的 `fcmd cmd list` / `fcmd cmd path`；懒加载保证其它命令启动不变 | 复用 YAML 工具已有依赖；ADR 0014 的 feature 模式；ADR 0029 启动预算；ADR 0004 D1 否决 YAML 是针对 `config.toml` 的扁平三键与逐行编辑，命令库是独立的只读结构化数据文件，且本次按用户指定采用 YAML，二者不冲突 | ①再引入第二个 YAML 库；②把命令库改用 TOML：用户指定 YAML 模式且已有 YAML 解析器；③`cmd` 不设 feature：违背 ADR 0014 工具级裁剪；④把 `cmd` 标成只读：转派可执行 `git` / `release` 等写盘工具 | `crates/fcmd-cli/Cargo.toml`、`crates/fcmd-cli/src/tools/mod.rs`、`crates/fcmd-cli/src/registry.rs`、`crates/fcmd-cli/src/lib.rs` |
| D8 | 规格、文档与测试 | 实现同轮更新 S0001 命令树（`cmd` 归 `builtin`）、S0005 增加 `cmd` 小节（`data`、错误码、退出码）与 README；单元测试放 `tools/builtin/cmd/mod.rs`，CLI E2E 放 `crates/fcmd-cli/tests/cli_e2e/main.rs`，全部使用临时 `FCMD_HOME`（H7）；本 ADR 处于 Proposed 时不提前改 S0001 / README（`fcmd check commands` 会报未知工具 `cmd`） | H11 / H7 / ADR 0020 / ADR 0023；文档命令门禁要求文档里出现的 `fcmd <工具>` 真实存在 | ①只写代码不回填规格；②实现前先把 `fcmd cmd` 写进规格与 README：文档命令门禁会红 | `docs/specs/0001-cli-contract.md`、`docs/specs/0005-tool-contracts-governance.md`、`README.md`、`crates/fcmd-cli/tests/cli_e2e/main.rs` |

## 不变量

- **I1 双形态等价**：`commands.yaml` 里 `commands.<name>` 的值与 `commands/<name>.yaml` 的正文使用同一 schema；同名命令的解析结果与来源无关；同名重复必须报错，不静默覆盖。
- **I2 不污染其它命令**：只有 `fcmd cmd` 读取命令库；命令库损坏不影响其它工具；`cmd path` 不解析命令库。
- **I3 同源转派**：`fcmd cmd run <name>` 对 `fcmd:` 预设的实际输出（含 JSON 信封的 `tool` 字段）与退出码，与直接执行展开后的 `fcmd <tool> <args...>` 一致（在相同全局开关下）。
- **I4 严格 schema**：未知字段、未知工具、非法名称、重复名称一律失败，不忽略。
- **I5 无 shell**：P0 不启动 shell，不做字符串拆分、变量展开或参数插值；`{args}` 只在「整个 argv 元素等于 `{args}`」时替换为参数列表。
- **I6 只读与预览**：P0 的 `cmd` 不写任何文件；`--dry-run` 不调用任何工具、不产生副作用。
- **I7 路径与隔离**：全部路径基于 `ctx.home`（`FCMD_HOME`，缺省 `~/.fcmd`），不读写真实用户目录；JSON 路径用 `/`（ADR 0027）；错误带 `code` / `hint`（ADR 0028）。
- **I8 退出码与信封**：沿用 H5 / H6；转派前失败退出 4 且 `tool:"cmd"`，转派后沿用被调工具的结果。

## 方案

### 存储布局

```text
$FCMD_HOME/                       # 缺省 ~/.fcmd，可用 FCMD_HOME 覆盖
├── config.toml                   # 既有三键，不变（ADR 0004）
├── commands.yaml                 # 形态 A：单文件聚合
└── commands/                     # 形态 B：一命令一文件
    └── todo.yaml
```

`commands.yaml`（形态 A）：

```yaml
commands:
  check-all:
    description: 跑仓库全套治理门禁
    fcmd: [check]
  todo:
    description: 搜仓库里的 TODO
    fcmd: [search, content, ".", "TODO"]
```

`commands/todo.yaml`（形态 B，正文与上面的 `commands.todo` 值同形）：

```yaml
description: 搜仓库里的 TODO
fcmd: [search, content, ".", "TODO"]
```

带附加参数占位符的命令：

```yaml
# $FCMD_HOME/commands/json.yaml
description: 格式化 JSON 文件
fcmd: [json, --indent, "2", "{args}"]
```

```bash
fcmd cmd run json -- data.json     # 展开为 fcmd json --indent 2 data.json
```

### 命令体 schema

| 字段 | 必填 | 类型 | 规则 |
| --- | --- | --- | --- |
| `description` | 否 | string | 单行文本（trim 后为空视为缺省）；换行按 schema 错误拒绝 |
| `fcmd` | 是 | string[] | 非空；第 1 项为当前构建已编译的内置工具名或可见别名（不能是 `cmd`）；其余为固定参数；整元素 `{args}` 为占位符 |

- 命令名：`^[a-z][a-z0-9_-]{0,31}$`；不得等于内置工具名、任一可见别名或 `help`。
- 目录形态的文件名主干必须满足同一命令名规则；文件里的其它字段按未知字段拒绝。
- 只接受单个 YAML 文档、UTF-8（可带 BOM）；`commands.yaml` 缺 `commands` 键、空文件、条目不是映射均报 `cmd.invalid-schema`。

### 命令面

| 子命令 | 作用 | 成功时 `data` |
| --- | --- | --- |
| `cmd path` | 打印两个存储位置及是否存在（不解析） | `home`、`file{path,exists}`、`dir{path,exists}` |
| `cmd list` | 列出全部命令，按 `name` 排序 | `commands[]`，每项 `name` / `description` / `source` / `fcmd` |
| `cmd show <NAME>` | 展示单个解析后的命令 | `name` / `description` / `source` / `fcmd` |
| `cmd validate` | 校验整库并汇总问题 | `valid` / `count`；失败退出 4，明细进 `error.details[]`（`file` / `name` / `rule` / `message`） |
| `cmd run <NAME> [--dry-run] [-- <ARG>...]` | 执行命令；`--dry-run` 只打印展开结果 | `--dry-run` 为 `action:"run"` / `name` / `source` / `dry_run:true` / `fcmd`；实际执行沿用被调工具的信封与退出码 |

- `cmd` 不设 `--file` 覆盖：测试用临时 `FCMD_HOME` 隔离（H7）。
- 文本模式：`path` 输出两行路径；`list` 每行 `name  说明  [source]`（无说明省略）；`validate` 成功打印一行摘要；`run --dry-run` 打印展开后的 `fcmd <tool> ...`。
- 空库：`list` 成功并给空数组，`validate` 成功且 `count:0`，`run` / `show` 报 `cmd.unknown-command`（退出 4）。
- 错误信封示例：

```json
{"ok":false,"tool":"cmd","version":"0.6.0","error":{"kind":"data","message":"commands/todo.yaml 无法解析：…","code":"cmd.invalid-yaml","hint":"修正 YAML 缩进或字段拼写后重试"}}
```

### 边界与例外

- 非目标（P0 不做）：外部程序或脚本执行、shell 语法（管道 / 重定向 / 变量展开）、环境变量与工作目录字段、交互式命令、命令库写入子命令、项目本地命令库、命令名动态补全、`doctor` 检查命令库。`steps` 多步已由 [ADR 0032](0032-multi-step-commands.md) 扩展，`exec` 外部程序、步骤间数据传递、条件与重试已由 [ADR 0033](0033-orchestration-data-conditions-retries-exec.md) 扩展，不再属于本 ADR 的非目标；其余扩展仍需要新的决策，不得用「顺手加字段」的方式塞进当前 schema。
- `commands.yaml` 与 `commands/` 可以并存；同名冲突报错并列出两个来源路径。
- 只读文件：跟随符号链接读取；不写命令库，不涉及 ADR 0030 的写盘/符号链接替换规则。
- `FCMD_HOME` / WSL / Windows 边界沿用 ADR 0030：不自动探测、不翻译路径；命令名统一小写以避免大小写不敏感文件系统的折叠冲突。
- `cmd run` 转派时若内层工具报用法错误（退出 2），原样保留；`cmd` 不把它改写成 4。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| 单元 | 两种布局解析、BOM / CRLF、未知字段与缺字段、名称规则、内置名/别名保留、目录文件名与内容、重复名（文件内与跨来源）、`{args}` 替换（零个 / 多个 / 多处 / 无占位符拒绝）、空库、机器路径 | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs` |
| CLI E2E | `cmd path/list/show/validate/run` 的文本与 JSON 信封；`run` 与直接执行的成功和失败结果逐字节 / 退出码一致；`--dry-run` 无副作用；未知命令 / 非法 YAML / 重复名的退出码与 `error.code`；坏命令库不影响其它工具；`FCMD_HOME` 隔离 | `crates/fcmd-cli/tests/cli_e2e/main.rs` |
| 分发 | 新增 feature `tool-cmd` 在 `full` 与裁剪构建下都一致；wheel 与独立二进制 `cmd run` 输出一致（H3） | `make feature-matrix`、`make wheel-smoke` |
| 文档 | S0001 / S0005 / README 同轮更新；`make check-fast` 通过（文档命令门禁不报未知工具） | `fcmd check` |

## 分期

| 期 | 内容 | 风险 |
|---|---|---|
| **P0** | 命令库模型与双布局加载、严格校验、`cmd path/list/show/validate/run`、进程内转派、`--dry-run`、feature 与注册表、单测 / E2E、S0001 / S0005 / README | 中：需要把子命令分发抽成可重入入口，确保内层工具的 `tool` 字段与退出码不被外层改写 |

## 后果

- **正向**：常用 fcmd 组合可以持久化并按名字复用；单文件与目录两种维护方式都可用；严格校验与同源转派保持 JSON 信封与退出码契约；复用既有 YAML 依赖，未用 `cmd` 时无启动成本。
- **负向**：新增一个工具与一套命令库 schema 契约需要长期维护；P0 只封装 fcmd 内置工具，不能跑任意 shell / 外部程序，表达力有限；命令库坏时 `cmd` 除 `path` 外的子命令都会失败。
- **风险与缓解**：与未来内置工具撞名 → 保留内置名与别名，且只在 `cmd run` 命名空间内解析；YAML 解析歧义 → 严格 schema + `serde_yaml_ng` + 双形态测试；`uvx` 下没有 PATH 上的 `fcmd` → 进程内转派，不 spawn 子进程。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P0 | 已落地 | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs` | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs` | 6163db9 |

## 交接（会话结束更新）

- 当前阶段：P0 已落地并提交（ADR Implemented）
- 已完成：`cmd` 工具与双布局严格校验、`run` 进程内转派（`fcmd-core` 错误透传 + `fcmd-cli` `run_embedded`）、feature `tool-cmd` 与注册表、13 项单元测试与 4 项 CLI E2E、S0001 / S0005 / README 回填
- 下一步：无；`steps` 多步已由 [ADR 0032](0032-multi-step-commands.md) 扩展，外部程序、步骤间数据传递、条件与重试已由 [ADR 0033](0033-orchestration-data-conditions-retries-exec.md) 扩展；命令库写入或项目本地命令库仍需另立 ADR 并更新本 ADR 的边界
- 已知坑：`cmd run` 内层错误必须保持被调工具的 `tool` 字段与退出码且不重复打印；`validate` 多问题统一用 `cmd.validate-failed` + `details[]`；测试必须设临时 `FCMD_HOME`；`cmd` 目标允许可见别名但禁止 `cmd` 自身