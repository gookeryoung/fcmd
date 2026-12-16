# ADR 0032: 用户命令多步执行（steps 顺序编排）

Status: Implemented
Date: 2026-12-16
Related: `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs`、`crates/fcmd-cli/src/lib.rs`、`crates/fcmd-core/src/output.rs`、`crates/fcmd-core/src/error.rs`、[ADR 0031](0031-user-command-library.md)、[S0001](../specs/0001-cli-contract.md)、[S0005](../specs/0005-tool-contracts-governance.md)、[ADR 0012](0012-cli-output-contract.md)、[ADR 0019](0019-dry-run-apply-convention.md)、[ADR 0028](0028-error-self-correction.md)

## 背景

ADR 0031 的 P0 只允许一条命令对应单个内置工具调用（`fcmd: [tool, args...]`），并把 `steps` 多步执行明确列为非目标。实际使用中经常需要一次执行多条内置工具命令（例如先检查 JSON 再取值，或先校验再格式化），希望在 `$FCMD_HOME` 的命令库里以命名命令保存并按序执行，同时继续复用 fcmd 的 clap 校验、JSON 信封（H5）与退出码（H6）。

本 ADR 在 ADR 0031 的命令库与严格 schema 之上扩展 `steps` 多步执行；单步 `fcmd:` 命令的既有契约不变。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | 范围与 schema | 命令体在 `description` 之外必须有且只能有 `fcmd`（单步，保持原 schema）或 `steps`（多步，非空数组）之一；`steps` 每项只能是只含 `fcmd` 键的映射，`fcmd` 仍为非空字符串数组，首项是当前构建已编译的内置工具名或可见别名且不能是 `cmd`；未知字段、两者并存、两者皆无、空 `steps`、空/非字符串 `fcmd` 一律 `invalid-schema`（退出 4），未知工具 `unknown-tool`（消息带步骤序号） | 与 ADR 0031 的严格 schema 一致；单步/多步显式二选一，避免字段优先级歧义；每步只封装单条内置工具调用，继续不引入 shell 与外部程序 | ①把单步写成 `steps: [{fcmd: ...}]` 也可接受但保留 `fcmd` 旧形态：兼容既有命令库且单步保持零包装；②允许 `steps` 里再引用用户命令（嵌套）：需要环检测、调用栈与输出聚合递归，P0 不做；③步骤支持 `shell` / `run` / `cwd` / `env` / `if` / `retry`：扩大信任边界与跨平台差异，超出本轮 | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs` |
| D2 | 执行与失败语义 | 按 `steps` 数组顺序在进程内逐条转派；任一步退出码非 0 即停止，后续步骤不再执行，命令最终退出码取失败步骤的退出码（未失败为 0）；P0 不提供 `continue_on_error` / 条件分支 / 并行 / 重试；`{args}` 整元素占位符在每一步都生效，替换为 `--` 后的全部附加参数；如果所有步骤都没有 `{args}` 却给了附加参数，仍报 `cmd.unexpected-args`（退出 4）；步骤间不共享变量、不传递 stdout | 语义最少且可预测；退出码沿用失败步骤，保持 H6 与「同源转派」；不做跨步数据流，避免引入脚本语言与转义规则；全部步骤统一展开参数比「只展开第一步」更少特例 | ①继续执行剩余步骤并汇总失败：调用方难以判断是否应回滚，且退出码要自选；②只把 `{args}` 展开到第一步：规则不对称；③把步骤 stdout 作为下一步参数：需要插值语法和二进制/编码边界；④子进程执行：`uvx fcmd` 形态下入口不稳定且多一次启动 | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs`、`crates/fcmd-cli/src/lib.rs` |
| D3 | 输出契约（文本 / JSON） | 文本模式按顺序流式输出各步骤原有文本，外层不追加汇总；单步 `fcmd:` 在 JSON 模式下保持逐字节同源透传（ADR 0031 I3）。多步 `steps` 在 JSON 模式下捕获各步信封，最终只输出**一个** `tool:"cmd"` 信封：成功 `data` 为 `action:"run"` / `name` / `source` / `steps[]` / `summary`，每项 `{index(1 起), fcmd(已展开), tool, status:"ok", exit_code:0, data}`；失败时外层 `ok:false`，`error.kind` 与退出码沿用失败步骤，`error.code:"cmd.step-failed"`，`error.details[]` 含全部步骤记录：成功项同 `steps[]`，失败项 `status:"failed"` 带 `exit_code` 与 `error`，未执行项仅 `{index, fcmd, status:"skipped"}` | H5 要求一次调用一个可解析信封；外层 `tool:"cmd"` + `steps[]` 能同时给出每步状态与聚合结果，消费方不用猜测多文档边界；失败步骤的 `kind` 与退出码透传避免新增退出码；捕获在进程内完成，不污染普通输出路径 | ①直接逐行输出多个内层信封（JSON Lines）：单次调用不再是单个 JSON 文档，SDK / `parse_json` 一类消费方会失败，也丢失步骤 skipped 信息；②外层固定 `ok:true` 把失败放进 `data`：违背 H5 成功/失败语义与退出码对应关系；③失败统一退出 4：掩盖内层 `precondition` / `check_failed` 语义；④把成功/失败步骤输出到 stderr 或丢弃成功步骤的 `data`：丢失可观测性 | `crates/fcmd-cli/src/lib.rs`、`crates/fcmd-cli/src/tools/builtin/cmd/mod.rs`、`crates/fcmd-core/src/output.rs` |
| D4 | 预览、查询与错误 | 单步 `--dry-run` 保持原 `data`（`action` / `name` / `source` / `dry_run:true` / `fcmd`）；多步 `--dry-run` 不调用任何工具，`data` 为 `action:"run"` / `name` / `source` / `dry_run:true` / `steps:[{index, fcmd}]`，文本模式逐行打印 `fcmd <展开后的参数>`；`list` / `show` 的单步 JSON 形状不变，多步项用 `steps:[{fcmd:[…]}]` 代替 `fcmd`（不出现 `fcmd` 键），`show` 文本按 `步骤 N：fcmd …` 逐行输出；`validate` 不增新规则，步骤问题消息带步骤序号；多步失败的错误码为 `cmd.step-failed`，`kind` / 退出码继承失败步骤，`details[]` 为步骤记录；内层 clap 用法错误保持退出 2 且只走 stderr（不输出外层 JSON 信封，与直接调用一致） | ADR 0019 的 dry-run 只预览不执行；单步查询反向兼容；错误带稳定 code/hint（ADR 0028）；clap 用法错误在 JSON 下本来就不产生信封（ADR 0012），多步保持一致 | ①多步 dry-run 复用 `fcmd` 字段：一次只能表示一条命令，无法预览多步；②`show` 只输出一个拼接字符串：丢失步骤结构，脚本无法解析；③内层用法错误包装成 `cmd.step-failed`：会改变 clap 契约与退出码 2 的既有语义 | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs`、`docs/specs/0005-tool-contracts-governance.md` |
| D5 | JSON 捕获实现方式 | 在 `fcmd-core` 的 `Printer` 增加仅在 `cmd run` 多步 JSON 执行期间启用的线程局部捕获（`capture_json`）：`Printer::data` / `Printer::error` 在 `json=true` 且捕获激活时把信封行收集到内存而不写 stdout；`fcmd-cli` 新增 `run_embedded_capture` 与 `run_embedded` 共享同一棵 clap 命令树与 `dispatch`，返回每步工具名、`data` / 错误分类与错误对象；普通调用路径、文本模式与单步命令不启用捕获；不新增第三方依赖，不改变 feature 划分 | 捕获集中在一处且只影响 `cmd` 多步 JSON，避免改 30+ 工具签名或解析子进程输出；保持同源转派与 `uvx` 可用；文本模式逐字流式输出不受影响 | ①让每个工具返回结构化 `Value`：需要重写所有工具的打印层，改动面过大；②启动子进程并解析 stdout：多一次启动、`uvx` 依赖 PATH、两种形态可能分叉；③解析人类文本输出：格式不稳定且不可逆 | `crates/fcmd-core/src/output.rs`、`crates/fcmd-core/src/error.rs`、`crates/fcmd-cli/src/lib.rs`、`crates/fcmd-cli/src/tools/builtin/cmd/mod.rs` |
| D6 | 文档、规格与测试 | 同轮更新 S0001（命令说明）、S0005 `cmd` 小节（schema、执行、JSON、错误）、README 自定义命令示例与 ADR 0031 边界说明；单元测试覆盖 `steps` 解析/互斥/步骤序号/目标校验/`{args}` 展开与捕获；CLI E2E 覆盖多步成功聚合、失败停止与 skipped、dry-run、文本顺序输出、内层用法错误、单步兼容；全部用临时 `FCMD_HOME`（H7） | H11 / H7；文档命令门禁要求文档中的 `fcmd <工具>` 真实存在；单步兼容必须有回归测试 | ①只改代码不回填规格；②只为多步另起工具而不扩展现有 `cmd`：同一概念两个入口且命令库无法共用 | `docs/specs/0001-cli-contract.md`、`docs/specs/0005-tool-contracts-governance.md`、`README.md`、`docs/adr/0031-user-command-library.md`、`crates/fcmd-cli/tests/cli_e2e/main.rs` |

## 不变量

- **I1 单步兼容**：`fcmd:` 单步命令的 schema、`list` / `show` JSON 形状、`run` 的文本与 JSON 输出（含内层 `tool` 字段与退出码）与 ADR 0031 完全一致。
- **I2 schema 互斥且严格**：命令体必须有且仅有 `fcmd` 或 `steps` 之一；`steps` 非空且每项只含非空 `fcmd` 字符串数组；目标为已编译内置工具或可见别名且不能是 `cmd` 自身；未知字段/未知工具必须失败。
- **I3 顺序停错**：多步按声明顺序执行；首个失败步骤之后的步骤不得执行；最终退出码等于失败步骤的退出码（全部成功为 0）。
- **I4 无 shell 与无嵌套**：多步不启动 shell 或外部程序，不解析管道/重定向/环境变量，不允许 `steps` 调用 `cmd` 或其他用户命令，步骤之间不做变量替换或输出传递。
- **I5 单信封**：多步 `run --json` 只输出一个 `ok:true` 且 `tool:"cmd"` 的成功信封，或一个 `ok:false` 且 `tool:"cmd"` 的失败信封；步骤结果放在 `data.steps[]` 或 `error.details[]`；单步仍由内层工具直接出信封。
- **I6 预览无副作用**：`--dry-run` 不调用任何工具，不产生文件写入或其他副作用，只返回展开后的计划。
- **I7 懒加载与隔离**：命令库只由 `cmd` 读取，损坏不影响其它工具；路径基于 `ctx.home`，JSON 路径用 `/`；错误带稳定 `code` 与 `hint`。
- **I8 退出码与用法错误**：外层多步失败沿用失败步骤的 `kind` 与退出码；内层 clap 用法错误保持退出 2 且只走 stderr，不产生外层 JSON 信封。

## 方案

### 命令体 schema

`fcmd` 单步形态不变；新增 `steps` 多步形态，二者互斥：

```yaml
# $FCMD_HOME/commands.yaml
commands:
  check-and-get:
    description: 校验 JSON 后读取字段
    steps:
      - fcmd: [json, --check, "{args}"]
      - fcmd: [json, --get, "a", "{args}"]
```

目录形态 `$FCMD_HOME/commands/check-and-get.yaml` 的正文相同（不含命令名）：

```yaml
description: 校验 JSON 后读取字段
steps:
  - fcmd: [json, --check, "{args}"]
  - fcmd: [json, --get, "a", "{args}"]
```

| 字段 | 必填 | 类型 | 规则 |
| --- | --- | --- | --- |
| `description` | 否 | string | 单行文本（trim 后为空视为缺省）；换行拒绝 |
| `fcmd` | 与 `steps` 二选一 | string[] | 非空；首项为内置工具名或可见别名（不能是 `cmd`）；整元素 `{args}` 为占位符 |
| `steps` | 与 `fcmd` 二选一 | object[] | 非空；每项只能有 `fcmd` 键（规则同上）；按数组顺序执行 |

### 执行与输出

- 文本模式：按顺序调用各步骤并流式输出原有文本；某步失败立即停止，后续不执行，内层错误已输出，外层不重复打印。
- 单步 JSON：`fcmd cmd run <name>` 仍只输出内层工具的原样信封，`tool` 字段为内层工具名。
- 多步 JSON 成功：

```json
{
  "ok": true,
  "tool": "cmd",
  "version": "0.6.0",
  "data": {
    "action": "run",
    "name": "check-and-get",
    "source": "commands.yaml",
    "steps": [
      {"index": 1, "fcmd": ["json", "--check", "data.json"], "tool": "json", "status": "ok", "exit_code": 0, "data": {"valid": true}},
      {"index": 2, "fcmd": ["json", "--get", "a", "data.json"], "tool": "json", "status": "ok", "exit_code": 0, "data": {"action": "get", "value": 1}}
    ],
    "summary": {"total": 2, "ok": 2, "failed": 0, "skipped": 0}
  }
}
```

- 多步 JSON 失败（第 1 步即失败）：

```json
{
  "ok": false,
  "tool": "cmd",
  "version": "0.6.0",
  "error": {
    "kind": "data",
    "message": "命令 `check-and-get` 第 1 步失败：…",
    "code": "cmd.step-failed",
    "hint": "查看 error.details 中失败步骤的输出并修复后重试",
    "details": [
      {"index": 1, "fcmd": ["json", "--check", "bad.json"], "tool": "json", "status": "failed", "exit_code": 4, "error": {"kind": "data", "message": "…", "code": "json.invalid-syntax", "hint": "…"}},
      {"index": 2, "fcmd": ["json", "--get", "a", "bad.json"], "status": "skipped"}
    ]
  }
}
```

- 多步 `--dry-run` JSON：`data` 为 `{"action":"run","name":"…","source":"…","dry_run":true,"steps":[{"index":1,"fcmd":[…]}]}`；文本模式逐行打印 `fcmd <展开后的参数>`。
- `list` / `show` 多步项形状为 `{"name","description","source","steps":[{"fcmd":[…]}]}`，不出现 `fcmd` 键；`show` 文本按 `步骤 1：fcmd …` 输出。

### 边界与例外

- 非目标：外部程序/脚本执行、shell 管道与重定向、`cwd` / `env` / 条件 / 重试 / 并行 / 跨步变量、`steps` 嵌套用户命令、命令库写入子命令、项目本地命令库。这些扩展需要新的决策，不得顺手加字段。其中 `exec` 外部程序、步骤间数据传递、条件与重试已由 [ADR 0033](0033-orchestration-data-conditions-retries-exec.md) 扩展并取代本 ADR 对应限制；其余约束仍有效。
- 每个步骤仍不启动 shell；`{args}` 是唯一占位符，多个步骤可同时含 `{args}`，均展开为同一组附加参数。
- 多步 JSON 捕获只覆盖 `Printer` 输出的信封；工具在文本模式直接写 stdout 的路径不受影响；JSON 模式下所有工具都经 `Printer::data` / `Printer::error` 输出信封。
- 内层 clap 用法错误（退出 2）在捕获路径直接输出 clap 的 stderr 并以退出码 2 结束，之前步骤已捕获的输出被丢弃，不输出外层信封。
- 多步失败的外层 `error.kind` 只取被调工具既有五类之一，`cmd.step-failed` 是稳定 `code` 不是新退出码；`code` 统一为 `cmd.step-failed`，失败步骤原始错误保留在 `details[].error`。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| 单元 | `steps` 两种布局解析、与 `fcmd` 互斥、空/类型/未知字段、步骤序号、目标工具与 `cmd` 递归校验、每步 `{args}` 展开与无占位符拒绝、单步序列化保持原形、JSON 捕获不写 stdout | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs`、`crates/fcmd-core/src/output.rs` |
| CLI E2E | 多步成功单信封与 `steps[]` / `summary`、失败停止与 `skipped` / 退出码透传、文本顺序输出、dry-run 两种输出、`show` 多步 JSON / 文本、内层用法错误退出 2、附加参数拒绝、单步既有契约回归 | `crates/fcmd-cli/tests/cli_e2e/main.rs` |
| 分发 | `tool-cmd` feature 裁剪构建下代码能编译，`full` 与 wheel 形态一致 | `make feature-matrix`、`make check` |
| 文档 | S0001 / S0005 / README / ADR 0031 边界同轮更新；`make check-fast` 通过 | `fcmd check` |

## 分期

| 期 | 内容 | 风险 |
|---|---|---|
| **P0** | `steps` schema、严格校验、顺序执行与停错、单信封 JSON 聚合、dry-run、`list`/`show` 适配、捕获实现、单测 / E2E、文档与规格回填 | 中：JSON 捕获需保持普通输出路径零影响；多步失败退出码与 `error.kind` 必须和失败步骤一致 |

## 后果

- **正向**：用户命令库可以保存并复用多步内置工具流程；单步命令保持零包装与逐字节同源；多步在 JSON 模式下提供单一可解析信封与完整步骤状态；不引入 shell、外部进程或新依赖。
- **负向**：多步执行在失败时不再继续，不能做数据传递或条件分支；`cmd` 的 schema、输出聚合与 `fcmd-core` 输出层复杂度增加；JSON 聚合捕获依赖线程局部状态（只在 CLI 同步执行路径使用）。
- **风险与缓解**：捕获状态泄漏 → RAII `Reset` 保证函数返回或 panic 展开时清理；步骤工具误用文本 stdout → 多步 JSON 固定把内层 `json` 设为 `true`，所有工具在 JSON 模式均经 `Printer`；失败步骤映射 `kind` 遗漏 → 单元/E2E 覆盖 data 与用法错误，并使用既有五类构造器。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P0 | 已落地 | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs`、`crates/fcmd-core/src/output.rs` | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs`、`crates/fcmd-core/src/output.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs` | b0403e9 |

## 交接（会话结束更新）

- 当前阶段：P0 已落地并提交（ADR Implemented）
- 已完成：`steps` schema 与严格校验、顺序执行与停错、单信封 JSON 聚合、dry-run、`list`/`show` 适配、`fcmd-core` JSON 捕获层、单元与 E2E 测试、S0001 / S0005 / README / ADR 0031 边界更新
- 下一步：无；后续若需步骤间数据传递、shell / 外部程序、条件或重试，需另立 ADR 并更新边界
- 已知坑：单步命令必须继续走 `run_embedded` 保持字节级同源；多步失败必须把外层 `error.kind` 与退出码绑定到失败步骤；内层 clap 用法错误不要包装为 `cmd.step-failed`；避免在 `fcmd-core` 普通输出路径启用捕获