---
name: release
description: 'Use to prepare an fcmd release: version bump, release notes, artifact validation. Prepares only; never tags, pushes or publishes (those are human gates).'
---

# 发布（release）

## 写入范围

版本文件（`Cargo.toml`、`uv.lock`）、`docs/releases/`、`README.md`

## 步骤

1. **版本**：`make bump V=X.Y.Z`（不带 V 默认升 patch）；`make version` 校验所有 crate 都继承
   workspace 版本、pyproject 没有静态版本。
2. **发布说明**：写 `docs/releases/vX.Y.Z.md`，含「包含 / 更新 / 升级说明」三段；
   升级说明必须写清是否有 CLI 契约、退出码、配置字段的破坏性变更。
3. **门禁**：`make check` 全绿；`make wheel-smoke` 通过（这是发版的硬条件）。
4. **核对清单**：按 `docs/releasing.md` §5 逐项确认，交给人执行打 tag 与发布。

## 人工卡点

- **不执行**打 tag、推送 tag、创建 Release、发布 PyPI。
- 不改发行名 / console script / 签名流程。
- 版本号只通过 `make bump` 修改，不手改任一 crate 的 `Cargo.toml`。

## 停止条件

- 版本文件、发布说明、README 三者一致且 `make version` 通过；
- wheel 冒烟通过，产物路径与版本号已核对；
- 交付「发布准备清单」+ 需要人工执行的命令，等待确认后由人执行。