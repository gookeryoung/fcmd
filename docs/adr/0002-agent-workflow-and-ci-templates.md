# ADR 0002: 沿用 speeda 的 AI agent 开发流程与 CI 模板

Status: Implemented
Date: 2026-12-14
Related: `AGENTS.md`、`.agents/skills/`、`.cnb.yml`、`.github/workflows/`、`scripts/`、[ADR 0001](0001-toolkit-architecture-and-distribution.md)

## 背景

fcmd 从空目录起步，需要一套能约束人和 agent 的流程：怎么定级、谁写代码、谁审查、什么算完成。
`F:\Dev\speeda` 已经跑通过一套三层治理（AGENTS.md 定规则、ADR 记决策、specs 记现状）和五角色协作卡，
直接复用比重新设计更可靠。

但 speeda 的门禁脚本是 Node `.mjs`，fcmd 的运行时只需要 Rust + Python；为了跑治理再引入 Node
是一笔没有收益的依赖。另外 speeda 只有 L0–L2，fcmd 的分发面（PyO3 wheel + uvx）需要单独的门禁级别。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | 治理结构 | 沿用 AGENTS.md + `docs/adr/` + `docs/specs/` 三层，不另起一套 | speeda 已验证「规则 / 决策 / 现状」分开维护能防漂移 | 只写一份 README：规则、决策、现状混在一起，读者无法判断哪段可信 | `AGENTS.md`、`docs/adr/README.md` |
| D2 | 角色协作 | 规划 / 实现 / 审查 / 环境 / 发布五张操作卡，一个任务只有一个写入者 | 并行改同一文件是最高频的协作事故 | 不设角色：agent 既写又自证审查，问题不会被发现 | `.agents/skills/*/SKILL.md` |
| D3 | 门禁脚本语言 | 把 Node `.mjs` 改成 Python 标准库脚本 | CI 的 `python:3.13-slim` 直接能跑，不新增运行时；治理脚本无第三方包 | 保留 Node：多一个运行时、多一份依赖面；用 Rust 写治理脚本：每次门禁都要编译 | `scripts/check_constraints.py`、`scripts/check_docs.py`、`crates/fcmd-cli/src/tools/repo/adr/mod.rs` |
| D4 | 门禁分级 | 在 L0 文档 / L1 配置 / L2 代码之外增加 L3 分发 | wheel 打不出来、装不上，是 PyO3 项目最容易「本地绿、用户红」的环节 | 只保留 L0–L2：分发包坏了要到发版才发现 | `AGENTS.md` §3.2、`scripts/make.sh` |
| D5 | CI 分工 | CNB 跑门禁、Linux wheel、sdist 与 PyPI 的 Linux 组；GitHub 只负责 Windows / 交叉 wheel、PyPI 的其余三类与审计 | 两个平台都跑全门禁会重复且慢；各管一段，边界清楚 | 两边都跑全量：成本翻倍；只用一个平台：拿不到另一平台的产物 | `.cnb.yml`、`.github/workflows/` |
| D6 | 提交策略 | 门禁全绿后同一轮提交并推送；多步改动攒一次 push | 避免把五次微调推成五条 CI；提交是默认动作，不需要逐次请示 | 每改一个文件就推：CI 排队、历史噪音大 | `AGENTS.md` §6.2 |

> 修订（2026-12-14，[ADR 0015](0015-adr-command-and-check.md)）：ADR 落地校验改由 `fcmd adr check` 提供，
> 「三份 Python 治理脚本」缩为两份；D3 其余结论（不引入 Node、脚本用 stdlib）不变。

## 不变量

- **I1 单一事实源**：硬约束只在 `docs/CONSTRAINTS.md` 维护，别处只写摘要 + `H#`。
- **I2 门禁同源**：本地 `make <target>` 与 CI 调同一份 `scripts/ci/*.sh`，不允许 CI 里内联另一套命令。
- **I3 文档也过门禁**：只改 `*.md` 也要跑 `doc-lint` / `constraint-check` / `adr-check`。
- **I4 测试隔离**：测试只写 `FCMD_HOME` 指向的临时目录，不读真实 `~/.fcmd`、不联网。→ H7
- **I5 审查独立**：实现者不能自证「审查通过」；高风险改动另起只读审查。

## 方案

```text
AGENTS.md                 规则与定级
.agents/skills/           五个角色的操作卡
docs/adr/                 决策记录（本目录）
docs/specs/               当前契约快照
docs/CONSTRAINTS.md       H1–H12 台账
scripts/check_*.py        治理门禁（纯 stdlib）
scripts/ci/*.sh           CI 与本地共用步骤
scripts/hooks/            pre-commit
.cnb.yml                  CNB 流水线
.github/workflows/        GitHub 侧 wheel / 审计
```

`make check-fast` 是内环（秒级），`make check` 加测试，`make wheel-smoke` 是 L3。
pre-commit 只跑治理三件套与 `cargo fmt --check`，不跑全量测试，保证提交不被拖慢。

### 兼容与迁移

从 speeda 复制后做了三处适配：脚本语言、L3 门禁、CNB 的 stage 写法（一个 stage 只调一个脚本）。
没有历史仓库需要迁移。

### 边界与例外

- 发布动作（tag / Release / PyPI）不由 agent 执行，只准备。
- `docs/releases/**` 与 `docs/benchmarks/**` 不参与链接与引用校验，避免历史数据被新规则误伤。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| L0 | 台账 / 文档链接 / 表格 / ADR 落地表 | `scripts/check_*.py` |
| L1 | 配置与脚本改动 | `make check-fast` |
| L2 | Rust 单测与 CLI E2E | `cargo test` |
| L3 | wheel + uvx 四路冒烟 | `scripts/ci/wheel-smoke.sh` |
| CI | 同一入口在 CNB 重跑 | `scripts/ci/check.sh`、`scripts/ci/governance.sh` |

## 分期

| 期 | 内容 | 风险 |
|---|---|---|
| **P0** | 规则、五角色、治理脚本（ADR 校验后移入 `fcmd adr`）、L0–L3 分级、CNB/GitHub 骨架 | 低：已在 speeda 验证过结构 |
| **P1** | 按 fcmd 的实际分发面补 L3 与发布流水线 | 中：PyO3 构建比纯 Rust 多一套 Python 工具链 |

## 后果

- **正向**：新工具只改一个枚举 + 一个模块；文档漂移能被门禁抓住；本地与 CI 不会各跑一套。
- **负向**：治理脚本要自己维护；门禁分级需要判断，拿不准时按更高级别跑。
- **风险与缓解**：治理脚本本身写错会误伤——用「只报不改」与单元测试约束，禁止自动改写文档。

补充（2026-12-15）：D3 否决「用 Rust 写治理脚本」的前提已不成立——治理从「秒级脚本」变成
「CLI 的一个子命令」后，规则可跨仓库复用，CLI 也只剩一个入口。文档与台账门禁已下沉到
`fcmd check`，两份 Python 脚本删除，`make` 与 CI 改为转发；决策与代价见
[ADR 0020](0020-check-command.md)。D3 原文保留，作为当时的取舍记录。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P0 | 已落地 | `scripts/ci/governance.sh`、`crates/fcmd-cli/src/tools/repo/check/mod.rs`（文档 / 台账规则自 [ADR 0020](0020-check-command.md) 起下沉到 CLI，原两份 Python 脚本已删除；ADR 校验自 [ADR 0015](0015-adr-command-and-check.md) 起改为 `crates/fcmd-cli/src/tools/repo/adr/mod.rs`） | `scripts/ci/governance.sh`、`crates/fcmd-cli/tests/check_repo.rs` | `803b781` |

## 交接（会话结束更新）

- 当前阶段：P0 已完成，P1 按各专项 ADR 推进
- 已完成：规则、五角色、治理脚本（台账 / 文档）、ADR 命令（ADR 0015）、L0–L3、两套 CI 骨架
- 下一步：新增门禁规则时先改脚本与测试，再改文档口径
- 已知坑：Windows 上 `make` 必须命中 Git Bash；`python3` 可能是 Microsoft Store 假别名，脚本要实际执行一次才认