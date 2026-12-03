# 硬约束台账（CONSTRAINTS）

> 全仓硬约束的**唯一编号源**：[AGENTS.md](../AGENTS.md)、[AI_DRIVEN_DEV_FLOW.md](AI_DRIVEN_DEV_FLOW.md)、ADR、
> 代码注释引用约束一律写 H#；这里之外只允许「一句话摘要 + H#」，不复制完整口径。
> 变更规则：H 条目新增 / 修改 / 删除属口径变更，**须人工确认**，AI 不得自行放宽；编号不复用，
> 删除后在文末「已删除」记一行。
> `make constraint-check` 校验本台账：四列列头、编号唯一、来源 ADR 存在（防孤儿）、`make` 目标存在（防失效门禁）、
> 文档引用的 H# 已登记（防悬空）。

## 使用方式（AI 必读）

- **开工前对表**：设计触碰任一 H# 时先核对口径；涉及 H5 先走 S 级分级（S0 / S1 / S2）。
- **提交前自查**：改动涉及「机器」校验的 H 条目，跑对应命令至绿；「人工」卡点在收工清单标注并等确认。
- **冲突处理**：两条约束冲突从严执行；硬约束与 ADR 口径冲突时，先改 ADR 与本台账再写码。

## 流程与门禁

| # | 约束 | 校验 | 来源 |
|---|---|---|---|
| H1 | 禁止 `--no-verify`、禁止跳过 pre-commit（prek）钩子 | 人工:提交钩子 | 全局 |
| H2 | commit message 用 conventional commits（L0 `docs:`；L1 `chore:`/`ci:`/`build:`；L2 `feat:`/`fix:`/`refactor:`/`test:`） | 人工:提交信息 | 全局 |
| H3 | 门禁分级 fail-safe：混合改动按最高级执行；拿不准按 L2 | 人工:提交前自查 | 全局 |
| H4 | L2 内环链 `make check-fast` → `make go`（定向测试）→ 更新文档 → `make push`；全量 `make flow` / `make cov` 由 CI 或阶段收尾裁定，任一步失败修完重跑 | `make check-fast` | 全局 |
| H5 | 先方案后代码：S1 需求确认、S2 需求 + ADR 评审须人工拍板；AI 不得自行进入实现 | 人工:需求确认 / 方案评审 | 全局 |
| H6 | 不擅自修改 git config；未获明确授权不 force push、不直推 main/master、不打 tag（tag 属上线卡点） | 人工:上线 tag | 全局 |
| H7 | ADR 文件名 `NNNN-<topic>.md`、编号唯一、登记进 `docs/adr/README.md` 索引；`Proposed → Accepted` 前决策表无「待定」 | `make adr-check` | 全局 |
| H8 | ADR 被替代 / 需求作废即**直接删除**文件、索引行与全仓引用，不留 Superseded / Deprecated；编号不复用；删除前先迁移仍生效的 H 条目 | `make adr-check` | 全局 |

## 测试与质量

| # | 约束 | 校验 | 来源 |
|---|---|---|---|
| H9 | 测试与实现**同轮**编写，不留「以后再补」 | 人工:评审 | 全局 |
| H10 | 覆盖率 ≥95%（`.coveragerc` `fail_under` + omit 白名单固定）；不得注水（不写无断言用例、不放宽白名单） | `make cov` | 全局 |
| H11 | 慢测试（子进程 / 真实 IO / 超时等待，单用例常驻 > 0.5s）标 `@pytest.mark.slow`；`make test` 跳过、CI 3.14 与 `make cov` 全跑 | `make test` | 全局 |
| H12 | Qt 用例收尾必须**销毁**顶层窗口（`tests/helpers.py` 的 `destroy_qt_top_levels()`），不得只 `close()`：残留顶层控件会让下次 `apply_theme` 重排整棵树 | `make test` | 全局 |
| H13 | 生成物与源码同步：新增 / 删除工具或改别名 / 描述后必须 `uv run python -m fcmd.cli._manifest_data` 重新生成清单与列表快照；`_manifest_data.py` / `_manifest_help.py` / `_manifest_list.txt` 不得手改 | `make test` | ADR 0060 |
| H14 | 性能基准不得回归：`bench-startup` / `bench-filescan` 与基线比对非零退出时必须定位修复，不放宽基线阈值 | `make bench-startup` | ADR 0060 |
| H15 | 门禁失败只修根因：不跳过 / 删除用例、不注释断言、不放宽覆盖率、不用 pytest 参数绕过（偶发失败先登记再定位） | 人工:评审 | 全局 |
| H16 | 需求原文与约束编号 C1..Cn 的唯一副本在需求卡片 `docs/requirements/NNNN-*.md`，ADR 只引用不复制；已落地且无 ADR / 代码 / 其它卡片引用的 S0/S1 卡片收尾后删除（追溯走 git log） | 人工:需求确认 | 全局 |

## 已删除

| # | 原因 | 日期 |
|---|---|---|

> 删除条目时在此记一行（编号 / 原因 / 日期），编号不复用；当前无缺口。
