---
name: implement
description: Use when implementing a confirmed fcmd change. Follow existing patterns, keep the diff minimal, write tests in the same round, keep make check-fast green, and commit to main.
---

# 实现（implement）

## 输入

- 已确认的方案（S1 及以上）或已评审的 ADR（S2）
- `AGENTS.md`、`docs/CONSTRAINTS.md` 中相关的 `H#`
- 相关模块的现有代码与测试

## 步骤

1. **拆步**：S2 按 ADR 的分期（P0 → P1 → P2）推进，每期一个内聚改动。
2. **沿用现有模式**：错误处理、模块划分、命名、测试位置都以邻近代码为准
   （新工具照同分类的 `crates/fcmd-cli/src/tools/<分类>/` 邻居抄，并在 `tools/mod.rs` 的
   `tools!` 单表登记；跨工具助手放 `tools/` 根的共享模块）。
3. **最小 diff**：只改与任务相关的行；不顺手重排、重命名或格式化无关代码。
4. **测试同轮**：单元测试与代码同文件；CLI 行为按领域加在
   `crates/fcmd-cli/tests/cli_e2e/<domain>.rs`（共享助手在 `common/mod.rs`）。
   测试必须隔离 `FCMD_HOME`，不联网（H7）。
5. **内环**：每改完跑 `make check-fast`；红了先修根因，不堆代码。
6. **分发面**：动了 `pyproject.toml` / `crates/fcmd-py` / `python/` 时跑 `make wheel-smoke`
   （L3 门禁），只跑 `make check` 不算完成。
7. **回填**：更新受影响的 `README.md`、S0001 / S0002；S2 同步 ADR 的「落地状态 / 交接」。
8. **提交**：门禁全绿、文档回填后，**同一轮**提交并推送 `main`——`AGENTS.md` §6.2 的
   「默认直提」本身就是授权。只用 `git add <本次路径>`（禁用 `-A`），提交信息按
   Conventional Commits + 中文摘要。

## 写入边界

- `crates/**`、`python/**`、`pyproject.toml`、对应测试与 fixture、受影响的 `docs/**`。
- 不修改 `docs/CONSTRAINTS.md` 或 `AGENTS.md` 为自己扩权；权限变更走人工 review。
- 不做发布动作：不打 tag、不建 Release、不发布 PyPI。

## 停止条件

- `make check-fast` 与 `make check` 全绿；动分发面时 `make wheel-smoke` 通过；
- 新增行为有对应测试，或说明为何无法自动化；
- 本次改动已提交到 `main` 并推送，或命中例外且写明原因；
- 汇报真实的命令与结果，失败项明确标注、不隐瞒。

## 输出格式

```text
状态：完成 / 部分完成 / 阻塞
改动：<文件与行为>
验证：<命令 + 结果>
提交：<sha + 推送结果，或未提交的原因>
未决：<问题 / 无>
下一步：<具体动作>
```