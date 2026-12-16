# ADR 0018: 检查类退出码新增 5（CHECK_FAILED）

Status: Implemented
Date: 2026-12-15
Related: `crates/fcmd-core/src/error.rs`、`crates/fcmd-cli/src/tools/repo/adr/mod.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs`、[S0001](../specs/0001-cli-contract.md)、[S0005](../specs/0005-tool-contracts-governance.md)、[ADR 0012](0012-cli-output-contract.md)

## 背景

退出码表现在是 0 / 1 / 2 / 3 / 4 / 70（`crates/fcmd-core/src/error.rs:10`），S0001 第 94 行写着
「这张表是 ABI。新增码必须写新 ADR 并升 minor」。问题不在旧码本身，而在
**「检查已执行、结论不通过」没有独立语义**：三个检查类工具各用各的码。

| 工具 | 结论不通过时 | 证据 |
| --- | --- | --- |
| `adr check` | 4（输入数据不合法） | `crates/fcmd-cli/src/tools/repo/adr/mod.rs:815`、S0005 第 33 行 |
| `toolchain` | 3（前置条件不满足） | `crates/fcmd-cli/src/tools/repo/toolchain/mod.rs:805`、S0005 第 114 行 |
| `doctor` | 3（前置条件不满足） | `crates/fcmd-cli/src/tools/builtin/doctor.rs:141` |

对人来说这三件事的差别是真实的：`adr check` 说「仓库内容不合规」，`toolchain` 说「这台机器缺工具」，
`doctor` 说「环境没准备好」。但对脚本，4 同时表示「你传了坏 JSON」，3 同时表示「目录不可写」，
CI 无法只凭退出码判断「检查跑了且没通过」，只能去解析 `--json` 的 `details` 或文案。

同契约谱系的 ncmd（fcmd 的 Nim 重写）在 `src/ncmd/core/exitcodes.nim` 用 `5 = CHECK_FAILED` 表达同一语义，并把它与 3（InvalidInput）、
4（NotFound）分开；这是两份实现里唯一还没对齐的退出码语义。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
| --- | --- | --- | --- | --- | --- |
| D1 | 新增码 | 新增 `5 = CheckFailed`：检查已执行、结论不通过，**不是**运行错误 | 给 CI / agent 一个稳定分支；与旧码语义不重叠 | ①继续复用 4：与「坏输入」混淆；②复用 3：与「缺依赖」混淆；③用 1：与 I/O 失败混淆；④新增 6/7 继续细分：没有第二个独立语义，码越多越记不住 | `crates/fcmd-core/src/error.rs` |
| D2 | 迁移范围 | 本次只迁 `adr check`；`toolchain` / `doctor` / `release` 预检保持 3 | 后三者回答的是「能不能开工」的前置条件，不是「检查结论」；`adr check` 是唯一的合规检查 | ①一次全迁：`toolchain`/`doctor` 的 3 已被 CI 脚本依赖，且语义确实不同；②只改文档不改码：CI 仍无法区分 | `crates/fcmd-cli/src/tools/repo/adr/mod.rs`、S0005 |
| D3 | 错误模型 | 新增 `FcmdError::CheckFailed(String)` 与 `CheckFailedDetailed { message, details }`；`kind()` 为 `check_failed`，`exit_code()` 为 5 | 沿用现有 `Failure` / `FailureDetailed` 的成对模式，最小 diff；`--json` 消费方只多一个 kind 值 | ①给 `FcmdError` 加通用 kind 字段：改动所有构造点；②只加 `ExitCode` 不加错误变体：工具无法返回它 | `crates/fcmd-core/src/error.rs` |
| D4 | 兼容与版本 | 按 S0001 升 minor（0.5.0）；release notes 标注 4→5；脚本改读 `ok` / `error.kind` | S0001 明文要求「新增码写 ADR + 升 minor」；0.x 阶段允许 minor 内调整 | ①patch 静默改：同一版本两种码，脚本无法判断；②永久双码（`--legacy-exit-code`）：增加永久分支 | `docs/releases/`、S0001 |
| D5 | `--advisory` | `adr check` 不新增 `--advisory`；`toolchain` / `doctor` 现有 `--advisory` 保持「只报告、退出 0」 | 「不阻塞」与「检查不通过」是两个维度；已有工具保持现状 | 把 `--advisory` 推广到所有检查工具：当前只有两个工具需要，YAGNI | 无 |
| D6 | 文档同步 | S0001 退出码表加一行并改第 96 行说明；S0005 `adr` 小节 4→5；H6 加 5；ADR 0012「补充」加一行指向本 ADR | H11 要求契约变更同轮更新规格书与 ADR 落地状态；0012 是退出码的原始决策，补一行保持追溯 | ①只改 S0001：S0005 会与代码冲突；②改历史 ADR 正文：会让「当时为什么这么定」失真（0017 D7 有先例） | `docs/specs/0001-cli-contract.md`、`docs/specs/0005-tool-contracts-governance.md`、`docs/CONSTRAINTS.md`、`docs/adr/0012-cli-output-contract.md` |

## 不变量

- **I1 5 只表示检查不通过**：不得用于 I/O 失败、用法错误、参数不合法、内部缺陷；只有
  `FcmdError::CheckFailed*` 产生 5。
- **I2 kind 与码一一对应**：`check_failed` ↔ 5；`exit_codes_are_stable` 测试必须断言。
- **I3 旧码语义不变**：0 / 1 / 2 / 3 / 4 / 70 的含义与现有测试不动。
- **I4 检查工具不混用**：`adr check` 用 5；`toolchain` / `doctor` / `release` 的失败保持 3。
  新增检查类工具先在本 ADR 增补归属，或另立 ADR。
- **I5 `--advisory` 优先**：带 `--advisory` 的检查工具不通过时仍退出 0。

## 方案

### 码表

```rust
pub enum ExitCode {
    Ok = 0,
    Failure = 1,
    Usage = 2,
    Precondition = 3,
    Data = 4,
    CheckFailed = 5,
    Internal = 70,
}
```

### 错误模型

`FcmdError` 新增两个变体，与现有成对模式一致：

```rust
CheckFailed(String),
CheckFailedDetailed { message: String, details: serde_json::Value },
```

`kind()` 返回 `"check_failed"`，`exit_code()` 返回 `ExitCode::CheckFailed`；
`details()` 与 `check_failed_with_details()` 构造器同步支持。

### 调用点

`crates/fcmd-cli/src/tools/repo/adr/mod.rs` 的 `run_check` 把 `FcmdError::data_with_details(...)`
换成 `FcmdError::check_failed_with_details(...)`；problems / warnings 的汇总逻辑与
「文本明细走 stderr、摘要走 stdout」不变。

### 兼容与迁移

- `make check-fast` 的 `adr` 步骤只看非零，不受影响；`crates/fcmd-cli/tests/adr_repo.rs`
  只看成功，不受影响。
- 外部脚本若写 `if [ $? -eq 4 ]`，需改成 `-eq 5`，或改读 `--json` 的 `ok` / `error.kind`；
  release notes 与 S0001 写明这一点。
- 回滚：把 `adr check` 的错误构造换回 `data_with_details` 即可；5 本身可以保留（新增码不破坏旧码）。

### 边界与例外

- `adr check` 的「目录不存在」仍是 3，「ADR 文件读取失败」仍是 1；只有「检查完成且有 problems」是 5。
- 只有 warnings 仍退出 0。
- `--json` 失败时只出一个错误信封，不先打 `data`。
- `fcmd adr` 的只读视图不参与退出码变化，保持 0。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| 单元 | `ExitCode::CheckFailed == 5`；`check_failed` 的 kind / exit code；detailed 变体保留 details | `crates/fcmd-core/src/error.rs` |
| 单元 | `run_check` 对 problems 返回 `CheckFailed`，对 warnings 返回 Ok | `crates/fcmd-cli/src/tools/repo/adr/mod.rs` |
| E2E | 坏 ADR 目录 `fcmd adr check --json` 退出 5、`error.kind="check_failed"`、`error.details[]` 有 rule | `crates/fcmd-cli/tests/cli_e2e/main.rs` |
| E2E | 回归：坏 JSON 仍 4、`doctor` 失败仍 3、未知子命令仍 2 | `crates/fcmd-cli/tests/cli_e2e/main.rs` |
| 手动 | `make check-fast` 在坏 ADR 上仍红；release notes 写明 4→5 | — |

## 分期

| 期 | 内容 | 风险 |
| --- | --- | --- |
| **P0** | 码表 + 错误变体 + `adr check` 迁移 + 测试 + S0001 / S0005 / H6 / ADR 0012 同步 | 低：只改一个调用点，其他工具不动 |
| **P1** | 观察一个 minor 后评估 `toolchain` / `doctor` 是否也归 5 | 低：不在本次范围，届时按 I4 增补或另立 ADR |

## 后果

- **正向**：CI / agent 能区分「检查不通过」与「输入错误 / 环境缺失」；检查类工具的语义有统一落点。
- **负向**：多一个码要记；`adr check` 的失败码变化是一次小型破坏性变更。
- **风险与缓解**：按 4 分支的脚本会静默失效——release notes + S0001 显式标注；建议消费方改读 `--json` 的 `ok` / `kind`。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
| --- | --- | --- | --- | --- |
| P0 | 已落地 | `crates/fcmd-core/src/error.rs`、`crates/fcmd-cli/src/tools/repo/adr/mod.rs` | `crates/fcmd-core/src/error.rs`、`crates/fcmd-cli/src/tools/repo/adr/mod.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs` | `d48a0bc` |
| P1 | 未采用 | — | — | — |

补充（2026-12-15）：P1 评估完成，结论是 `toolchain` / `doctor` **不迁** 5，保持 3。

- **两根轴不该合并**：5 说的是「检查对象不合规」，3 说的是「环境不具备、结论无法评估」。
  `toolchain` / `doctor` 检查的是这台机器（缺 `cargo`、目录不可写），不是仓库内容；迁过去会把
  「机器没装好」和「仓库不合规」压回同一个码，正好抵消本 ADR 要分出的区别（S0001 码表里 3 的
  典型场景至今仍是「`doctor` 发现目录不可写」）。
- **没有消费方按 3 分支**：`scripts/make.sh:326` 只判非零（`cmd_doctor || failed=1`），
  `.cnb.yml:217` 的 adr 步骤同样只看非零。迁与不迁都不改现有门禁行为，说明迁移没有收益。
- **需要「检查跑了但没通过」这一支的是合规检查**（`adr check`、`check`），它们已经在 5 上。
- **手动复核**：拿一份 ADR 把「提交」列改成 `—` 放进临时根跑 `fcmd adr check`，退出 5；
  `make check-fast` 的 adr 步骤只看非零，仍然红。

## 交接（会话结束更新）

- 当前阶段：P0 已落地，P1 评估为未采用；本 ADR 收口（Implemented）
- 已完成：码表加 5、`CheckFailed` / `CheckFailedDetailed`、`adr check` 与 `check` 的失败出口、
  单元与 E2E 测试、S0001 / S0005 / H6 / AGENTS.md 摘要 / ADR 0012 补充行同步；
  0.5.0 升版与发版说明（`b01154b`）；P1 的评估结论与证据
- 下一步：等 v0.5.0 发布（tag / Release / PyPI 需当轮授权）；新增检查类工具按 I4 先在本 ADR 增补归属
- 已知坑：`adr check` 的失败码是外部脚本可见的；3 的典型场景仍是 `doctor`，别为了「统一」把环境问题
  也挪到 5；`--json` 的 `error.kind` 由 `data` 变 `check_failed`，按 kind 分支的消费方也要跟着改