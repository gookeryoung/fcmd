# AI 开发入口（fcmd）

> 唯一执行契约：只写「做什么 / 何时停 / 去哪里看」，不写历史与实现细节。
> 阶段细则 → [AI_DRIVEN_DEV_FLOW](docs/AI_DRIVEN_DEV_FLOW.md)；硬约束 H1..H16 → [CONSTRAINTS](docs/CONSTRAINTS.md)。
> 同一规则只在一个文件维护，其它位置只写摘要 + 链接 / H#。
> 不新增 IDE / 工具专用规则副本（`.trae/`、`.cursorrules`、`copilot-instructions` 等）：它们会与 AGENTS / CONSTRAINTS 漂移。

## 1. 唯一来源

| 内容 | 唯一来源 |
|---|---|
| 执行契约（开工、定级、实施、收工） | `AGENTS.md` |
| 阶段流水线 A–F | `docs/AI_DRIVEN_DEV_FLOW.md` |
| 硬约束 H1..H16（`make constraint-check` 校验） | `docs/CONSTRAINTS.md` |
| 决策 / 不变量 / 落地状态 / 交接 | `docs/adr/NNNN-*.md`；速查 `docs/adr/README.md` |
| 需求原文与 C1..Cn | `docs/requirements/NNNN-*.md` |
| 命令与耗时预算 | 本文件 §3.3 |

## 2. 开工顺序（换会话 / 换 agent 必做）

1. 读本文件，给出 S 级 + L 级（§3），再决定是否写卡片 / ADR。
2. **按需读取，不整读大文件**：ADR 用 `make adr-find Q=<关键词>`，命中后只读「落地状态 / 交接」两节；H 按编号检索 `rg -n "H13" docs/CONSTRAINTS.md`；术语 / 命令看 `README.md` 对应小节。
3. 跑 `make preflight`（≤5s：环境 + 脏工作区 + 上一轮失败 + F0）。`PREFLIGHT FAIL` 先修基线，不把红带进新改动。
4. 设计触碰任一 H# 时先核对口径；S1 / S2 先出卡片 / ADR，等人工确认再写码（H5）。

## 3. 分级：先定性，再选流程

### 3.1 需求级（S）

| 级别 | 判定 | 产物 | 人工卡点 |
|---|---|---|---|
| **S0 小改** | bug 修复、文案 / 样式微调、单点改动，无接口 / 行为口径变化 | 无卡片、无 ADR | 意图确认 |
| **S1 常规功能** | 跨 2+ 模块，多约束但无架构分叉 | 需求卡片（方案并入） | 需求确认 |
| **S2 重大项** | 对外契约 / CLI 行为兼容性、工具族重组、性能基线口径、数据 / 配置迁移，或方案有实质分叉 | 需求卡片 + ADR | 需求确认 + ADR 评审 |

拿不准升一级；实现中发现设计分叉，S1 升 S2 补 ADR。

### 3.2 门禁级（L，按改动路径判定）

| 级别 | 判定范围（只看文件路径） | 必跑 | 跳过 |
|---|---|---|---|
| **L0 文档** | 仅 `*.md`（`docs/`、`AGENTS.md`、`README.md` 等） | `make check-docs`（gitkeep + adr + 约束台账） | 所有测试门禁 |
| **L1 配置** | 仅 `Makefile`、`pyproject.toml`、`ruff.toml`、`pyrefly.toml`、`pytest.ini`、`.coveragerc`、`uv.lock`、`scripts/`、`.github/`、`.bumpversion.toml` | `make check-fast`；**触及测试发现 / 依赖 / 打包 / CI 行为**（`pyproject.toml`、`pytest.ini`、`scripts/`、lock 文件、workflow）时改跑 `make flow`（这类改动无法定向收窄）或推分支让 CI 跑 | `cov`（除非本次显式改覆盖率口径） |
| **L2 代码** | 命中 `src/`、`tests/` 等 | `make go`（`check-fast` → 定向测试）；阶段收尾 / 发版 / 改覆盖率口径时 `make check` | — |

- 混合改动按最高级执行；拿不准按 L2（fail-safe，H3）。
- **本地只做快反馈，CI 是唯一全量裁判**：全量 `make flow` / `make cov` 只在收尾、发版、CI 不可用时跑（H4）。
- 只改文档或项目配置时不跑 `make flow`：`test` / `cov` 对 Markdown 与 Makefile 目标增删没有判别力。
- 禁止 `--no-verify`、禁止跳过 pre-commit（prek）；prek 对 L0 / L1 同样会触发，属预期（H1）。
- commit message 用 conventional commits：L0 用 `docs:`，L1 用 `chore:` / `ci:` / `build:`，L2 按改动性质（`feat:` / `fix:` / `refactor:` / `test:`）（H2）。

### 3.3 反馈速度与耗时预算（F）

F 级只决定「多快拿到反馈」，**不减免 3.2 的验证集**：

| 级 | 命令 | 用途 | 预算 |
|---|---|---|---|
| **F0 静态** | `make preflight` / `make check-fast` | 开工体检 / 每轮改完立刻跑 | ≤5s |
| **F1 定向** | `make go`（F0 + 本次改动相关测试）；`make retest`（只重跑失败）；`make verify-changed BASE=origin/main` | 日常内环 | ≤60s |
| **F2 全量** | `make flow`（F0 + 全量测试）；`make check`（F0 + linux 类型 + 覆盖率）；`make test-all` | 阶段收尾 / 发版 / CI 不可用 | 按需 |

- 开工先 `make preflight`；F0 单进程一次跑完，成功不刷屏。
- `make go` 用 `--strict-targeted`：改动无法收窄（测试基建 / 依赖 / 顶格模块）时 exit 3 并指到 `make flow`，不把快检悄悄变成全量。
- `make verify-changed` 命中共享设施、筛面 >60% 或零命中时回退全量（宁慢不漏）；纯文档改动直说「无需跑测试」。
- 不要手写 `-k` 自查；不跳过用例、不注释断言、不放宽覆盖率、不用 `--no-verify`（H1、H10、H15）。
- 需要全量结论时早推功能分支让 CI 跑；CI 的 `changes` job 按域分流，无关 job 不陪跑。

## 4. 实施循环

1. **方案**：S1 落卡片；S2 写 ADR 并人工评审为 Accepted（H5、H7）。
2. **小步**：S2 按 P0 → P1 → P2，每期一个内聚改动。
3. **内环**：每改完 `make go`；红了先修，不堆代码。
4. **测试同轮**：单测 / CLI 集成按 H9 与 H11 补齐（慢用例标 `slow`），不留「以后再补」。
5. **回填**：每期更新 ADR「落地状态 / 交接」；需求变更先改卡片 / ADR 再改代码（H16）。
6. **移除（作废即删）**：ADR 被替代或需求作废时**删除 ADR 文件 + `docs/adr/README.md` 索引行 + 全仓引用**，不保留 `Superseded` / `Deprecated`；已落地且无 ADR / 代码 / 其它卡片引用的 S0/S1 需求卡一并删除（追溯走 `git log`，H8、H16）。

## 5. 收工与提交

1. 按 §3.2 跑到对应级别全绿；必要时推分支让 CI 跑全量。
2. 更新 README / `docs/*` 中受本次改动影响的说明；改工具源码 / 别名 / 描述后按 H13 重新生成清单，不手改生成物；有 ADR 时回填「落地状态」与「交接」。
3. 用户说「提交」时只提交本轮改动相关文件，工作区里其它并行 / 未完成的改动不主动纳入；只有明确要求时才执行 `make push`。

## 6. 红线

红线口径以 `docs/CONSTRAINTS.md` 为准（H 条目增改删须人工确认）：规则冲突时从严，与 ADR 冲突时先改 ADR 与台账再写码（H5、H8、H15）。

## 7. 仓库定位

- 唯一主开发位置：Windows 下的 `F:\Dev\fcmd`。仓库不维护 WSL / Linux 本地副本，也不需要让多个工作区保持同一提交。
- Linux 兼容性与跨平台打包只在 CI 中验证；本地门禁（`make preflight` / `make go` / `make flow`）在 Windows 主副本上跑。
