---
name: release
description: 'Use to prepare an fcmd release, and to run it once the user authorizes in that turn: version bump, notes, artifact validation, tag, Release, PyPI publishing.'
---

# 发布（release）

## 写入范围

版本文件（`Cargo.toml`、`uv.lock`）、`docs/releases/`、`README.md`

## 步骤

1. **版本**：`fcmd release --apply` 会按顺序完成版本同步、说明草稿、门禁、提交、tag 与推送；
   只想改版本时用 `make bump V=X.Y.Z`，再用 `make version` 校验。
2. **发布说明**：写 `docs/releases/vX.Y.Z.md`，含「包含 / 更新 / 升级说明」三段；
   升级说明必须写清是否有 CLI 契约、退出码、配置字段的破坏性变更。
3. **门禁**：`make check` 全绿；`make wheel-smoke` 通过（这是发版的硬条件）；
   `make installer-smoke` 通过（Linux；改了安装器 / 签名 / 二进制归档时必跑）。
4. **核对清单**：按 `docs/releasing.md` §5 逐项确认。拿到用户当轮授权后再打 tag、推送、
   建 Release、发布 PyPI；没授权就只交清单。
5. **实发**（仅授权后）：`fcmd release --apply --publish` 一次完成提交、tag、推送，等 CNB 四条 tag
   流水线（含 `release-windows` 的交叉编译与 Wine 冒烟）把 15 个附件挂齐，再由本机取回校验并一次性
   发布 PyPI（不再在本机构建 Windows 产物）；已单独打过 tag 时用 `fcmd release --publish`。最后回填
   `docs/releases/`、ADR 落地状态与 S0002；迁移后的首个版本在真实 Windows 上复核一次
   `make wheel-smoke` / `installer-smoke`。

## 人工卡点

- **打 tag、建 Release、发布 PyPI 须用户当轮明确授权**；未授权一律不执行。
- 不改发行名 / console script / 签名流程。
- 版本号只通过 `make bump` 修改，不手改任一 crate 的 `Cargo.toml`。

## 停止条件

- 版本文件、发布说明、README 三者一致且 `make version` 通过；
- wheel 冒烟通过，产物路径与版本号已核对；
- 未授权：交付「发布准备清单」+ 需要执行的命令，停下等确认；
- 已授权：tag、Release、PyPI 三处都核对过，发版结果已回填文档。