---
name: review
description: Use to review an fcmd diff for defects, edge cases and regressions. Reports findings by severity with evidence; never writes code.
---

# 审查（review）

## 输入

- 待审 diff（`git diff` / `git show`）与相关源码
- `docs/CONSTRAINTS.md` 中与改动相关的 `H#`
- 涉及契约时读 `docs/specs/0001-cli-contract.md`

## 步骤

1. **先读全貌**：`git diff --stat` 看影响面，再逐文件精读。
2. **按严重级别排序**，每条给证据：`文件:行号` + 复现命令或推理链。
   - **阻断**：违反硬约束（`H#`）、退出码 / 信封被改、wheel 打不出来、测试被弱化。
   - **重要**：边界条件缺失、错误分类不当、跨平台差异、Python 层混入业务逻辑（H4）。
   - **建议**：命名、注释、可读性。
3. **核对口径**：CLI 契约 / 分发方式变更是否同轮更新了测试、S0001 / S0002 与 ADR 落地状态。
4. **核对测试**：新增行为是否有对应测试；是否掩盖了失败（H8）。

## 边界

- 只读：`read` / `grep` / `find` / `ls` + `git diff`。**不直接改代码。**
- 实现者不能自证审查通过：高风险改动应由独立的只读审查完成。

## 停止条件

- 按严重级别排序的 findings 已给出，每条带证据；
- 没有发现时明说「未发现问题」并列出已核对的范围，不含糊带过。