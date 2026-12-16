# ADR 0012: CLI 输出契约：JSON 信封与退出码

Status: Implemented
Date: 2026-12-14
Related: `crates/fcmd-core/src/output.rs`、`crates/fcmd-core/src/error.rs`、`crates/fcmd-cli/src/lib.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs`、[S0001](../specs/0001-cli-contract.md)、[ADR 0001](0001-toolkit-architecture-and-distribution.md)

## 背景

fcmd 的主要消费者除了人，还有脚本与 agent。人读文案可以改，字段与退出码不能改；
一旦每个工具自定义 JSON，消费方就要写 N 套解析。原 ADR 0001 D6 最初定了这件事；
工具从 3 个增到 7 个后，字段、错误路由与退出码的细节已足够独立成 ADR。
本 ADR 由 ADR 0001 拆出，决策内容不变，不引入新契约。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | 输出形态 | 每个工具都支持 `--json`；默认仍输出人读文本 | 同一命令既能给人看，也能被程序消费；不需要为自动化另做一套命令 | 只输出 JSON：终端可读性差；只输出文本：脚本只能解析文案 | `crates/fcmd-core/src/output.rs` |
| D2 | 信封字段 | 固定 `ok` / `tool` / `version` / `data`（成功）或 `error`（失败）；字段清单以 S0001 为准 | 消费方只依赖少量稳定字段；新增内容放进 `data` | 各工具自定义 JSON：N 套解析；顶层散字段：无法区分成功与错误 | `crates/fcmd-core/src/output.rs`、S0001 |
| D3 | `tool` 字段 | 子命令名，失败时也是失败的那个子命令（如 `tools`），不是固定 `fcmd` | 调用方按 `tool` 分流错误；固定 `fcmd` 会让所有错误看起来来自同一个命令 | 固定 `fcmd`：无法定位是哪个工具失败；省略 `tool`：调用方要按上下文猜 | `crates/fcmd-cli/src/lib.rs` |
| D4 | 退出码 | 0 成功 / 1 失败 / 2 用法 / 3 前置条件 / 4 数据 / 70 内部；语义固定 | 脚本与 CI 按退出码分支，比解析错误文案稳定 | 统一返回 1：无法区分「用错」与「数据错」；照搬 sysexits：粒度太细，调用方记不住 | `crates/fcmd-core/src/error.rs` |
| D5 | 错误路由 | 人读错误走 stderr；`--json` 的错误信封走 stdout | 管道消费 JSON 时，stderr 不会污染数据；人读时仍能看到错误 | 错误统一走 stderr：`--json` 管道拿不到结构化错误；错误也走 stdout：文本模式污染正常输出 | `crates/fcmd-cli/src/lib.rs`、S0001 |

## 不变量

- **I1 契约稳定**：信封字段与退出码是 ABI；改动必须先改 S0001、升 minor，并同轮改测试。→ H5 / H6
- **I2 `--json` 全覆盖**：`fcmd tools` 列出的每个工具都必须能用 `--json`；新增工具不得例外。
- **I3 `tool` 真实**：包括配置解析失败等前置错误，`tool` 也必须是实际子命令名（未知子命令可用 `fcmd`）。
- **I4 退出码集中映射**：`FcmdError -> ExitCode` 只在 `fcmd-core` 实现；`fcmd-cli` 不写第二套映射。

## 方案

```text
clap 解析 → 工具执行 → Printer
                         ├─ 文本：stdout / stderr
                         └─ --json：统一信封（stdout）
FcmdError → ExitCode（fcmd-core）→ fcmd_cli::run 返回 i32
```

- 信封的精确字段、示例与各工具 `data` 形状以 S0001 为准；本 ADR 不复制字段表，避免双源。
- 配置解析失败发生在拿到子命令之后、工具执行之前，打印错误时用 `cli.command.name()` 填 `tool`；
  不能用固定的 `"fcmd"`，否则 `fcmd tools --json` 会报 `tool:"fcmd"`。
- `--json` 与 `--quiet` 同时出现时，`--json` 优先；`doctor` 的 runtime 行是唯一允许随形态变化的内容。
- `--help` / `--version` 不是工具，不套 JSON 信封。

### 兼容与迁移

顶层字段只增不改；新增信息放 `data`。删除或重命名字段按 minor 版本处理，并同轮更新 S0001 与本文。

### 边界与例外

- 未知子命令没有对应的工具名，`tool` 用 `fcmd`，退出 2。
- 配置坏掉时 `doctor` / `config` 绕过配置加载（ADR 0004 D5），但 `--json` 仍遵守本契约。
- 文本模式的措辞不承诺稳定；需要稳定就加 `--json`。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| 单元 | 退出码表、`FcmdError` 分类、信封序列化 | `crates/fcmd-core/src/error.rs`、`output.rs` |
| E2E | 七个工具 `--json` 均为合法信封；未知子命令退出 2；缺文件退出 1；坏配置退出 3；非法 JSON 退出 4 | `crates/fcmd-cli/tests/cli_e2e/main.rs` |
| E2E | 坏配置下 `fcmd tools --json` 的 `tool` 为 `tools` | `crates/fcmd-cli/tests/cli_e2e/main.rs` |
| wheel | 同一命令在 wheel 与二进制下信封字段一致 | `scripts/ci/wheel-smoke.sh` 的 binary/wheel 对照 |

## 分期

| 期 | 内容 | 风险 |
| --- | --- | --- |
| **P0** | 信封、退出码、错误路由、E2E | 低：已随 0.1.0 落地 |
| **P1** | 修正坏配置时 `tool` 仍为 `fcmd` 的偏差，并补 E2E 断言 | 低：单点修正，不影响字段与退出码 |

## 后果

- **正向**：脚本与 agent 只依赖少量字段；新增工具自动继承同一套输出；错误可按 `tool` 分流。
- **负向**：信封字段一旦发布就很难删；`data` 的形状仍需逐工具约定。
- **风险与缓解**：字段漂移——用 S0001 + E2E 双重约束；`tool` 填错——用坏配置 E2E 断言。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P0 | 已落地 | `crates/fcmd-core/src/output.rs`、`crates/fcmd-core/src/error.rs`、`crates/fcmd-cli/src/lib.rs` | `crates/fcmd-cli/tests/cli_e2e/main.rs` | `36b6811` |
| P1 | 已落地 | `crates/fcmd-cli/src/lib.rs` | `crates/fcmd-cli/tests/cli_e2e/main.rs` | `2634374` |

补充（2026-12-14）：`tools` 的 `data.tools[]` 新增稳定字段 `category`（`builtin` / `dev` / `text` / `image`），
属于 I1 允许的兼容扩展；人读索引按分类着色，口径见 S0001「命令分类与颜色」。信封字段与退出码未变，
`--json` 的任何字节都不含 ANSI。

补充（2026-12-15）：`category` 的取值集合改由 [ADR 0017](0017-command-categories.md) 定义
（`repo` / `file` / `data` / `calc` / `text` / `image` / `builtin`，`other` 仅兜底），
字段名、位置与信封不变；`dev` 已退场。

补充（2026-12-15）：退出码新增 5 = 检查不通过（`error.kind="check_failed"`），只由 `adr check` 产生；
原 0 / 1 / 2 / 3 / 4 / 70 语义与信封不变，口径见 [ADR 0018](0018-check-failed-exit-code.md)。

## 交接（会话结束更新）

- 当前阶段：P0 / P1 已完成
- 已完成：信封、退出码、错误路由、E2E、坏配置时 `tool` 取子命令名
- 下一步：无；字段扩展按 I1 先改 S0001 与测试，再升 minor
- 已知坑：`--json` 错误信封走 stdout，不是 stderr；未知子命令的 `tool` 只能是 `fcmd`