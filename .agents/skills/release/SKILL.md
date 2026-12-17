---
name: release
description: 'Use to prepare an fcmd release, and to run it once the user authorizes in that turn: version bump, notes, artifact validation, tag, Release, PyPI publishing.'
---

# 发布（release）

## 写入范围

版本文件（`Cargo.toml`、`uv.lock`）、`docs/releases/`、`README.md`

## 步骤

1. **版本**：`fcmd release --apply` 会按顺序完成版本同步、说明草稿、本地门禁、提交、先推分支并等待
   CNB push 门禁、通过后才打 tag 并推送、等 tag 流水线、取回校验并发布 PyPI；只想改版本时用
   `make bump V=X.Y.Z`，再用 `make version` 校验。本地 fixture 或离线预发才加 `--no-publish`。
2. **发布说明**：写 `docs/releases/vX.Y.Z.md`，含「包含 / 更新 / 升级说明」三段；
   升级说明必须写清是否有 CLI 契约、退出码、配置字段的破坏性变更。
3. **门禁**：`make check` 全绿；`make wheel-smoke` 通过（这是发版的硬条件）；
   `make installer-smoke` 通过（Linux；改了安装器 / 签名 / 二进制归档时必跑）。
4. **核对清单**：按 `docs/releasing.md` §5 逐项确认。拿到用户当轮授权后再打 tag、推送、
   建 Release、发布 PyPI；没授权就只交清单。
5. **实发**（仅授权后）：先在 main 上确认 `CNB_TOKEN`（Release 与提交状态读取权限）与 curl 可用、
   PyPI 凭据（`PYPI_TOKEN` 或 `~/.pypirc`）与 uv/uvx 就绪；然后跑 `fcmd release --apply`：它先推分支，
   等 CNB 4 条 push 门禁（ci-governance / ci-static / ci-test / ci-python）全绿后才打 tag；任一失败就停在
   未打 tag 状态，修复后沿用同一版本重跑。tag 推送后等 4 条 tag 流水线（含 `release-windows` 的交叉编译
   与 Wine 冒烟）全绿，再取回校验 15 个 Release 附件并一次性发布 PyPI。tag 已存在且只需补发后半场时用
   `fcmd release --publish`；缺任一前置条件会在预检直接报错（不再静默跳过）。Release 缺附件且本地 `dist/` 已按四份 `SHA256SUMS*` 校验过时，用显式恢复分支 `fcmd release --republish-assets`（缺失上传 / 同哈希跳过 / 异哈希冲突须 `--replace-assets`，上传后下载回查；仅 fcmd 画像，隐藏阶段 `--ci upload-assets` 复用同一逻辑）。最后回填
   `docs/releases/`、ADR 落地状态与 S0002；迁移后的首个版本在真实 Windows 上复核一次
   `make wheel-smoke` / `installer-smoke`。
6. **wslman 等安装包画像**（[ADR 0038](../../../docs/adr/0038-release-installer-assets-and-wslman.md)）：
   `fcmd release --root <wslman> --apply` 只在 Windows（需 `pwsh`）上执行：提交后在干净树上调用
   `scripts/package.ps1` / `scripts/verify-artifacts.ps1`，等 CNB push 门禁（governance / rust / ui / audit）
   全绿再打 tag，等 `release-check · 只读` 后把 `release/` 下的 setup、portable zip
   与展开后的清单（x64 `SHA256SUMS.txt`、arm64 `SHA256SUMS-arm64.txt`，模板 `SHA256SUMS{arch_suffix}.txt`）
   幂等上传到 CNB Release 并回查（跳过 PyPI）。缺失上传、同哈希跳过、同名异哈希默认退 5
   （`release.asset-conflict`）；只有用户明确同意换包时才加 `--replace-assets`，替换后必须重传清单并回查。
   上传 / 补发摘要区分补传 / 替换 / 同哈希跳过并点名附件（如只换 setup 时直接看到替换 setup、跳过 portable）。
   `[release.installer] sign_manifest = true` 时上传前用 minisign 给展开后的清单生成 `.minisig` 一并上传并回查（默认关闭，需 `minisign` 与私钥）。
   `--publish` 只等 tag 校验并补发，`--status` 对照本地 `release/` 与 Release。`CNB_TOKEN` 需要 Release 写权限。
7. **画像配置**（[ADR 0039](../../../docs/adr/0039-configurable-repo-profiles.md)）：画像的版本落点、门禁命令、
   CNB 门禁 context、安装包模板 / 体积上限 / 钩子、`toolchain` 检查项不再改 Rust，写到
   `~/.fcmd/profiles/<id>.toml` 即可（同名整份覆盖内置，不做字段合并；自定义 id 用 `--profile <id>` 选择）。
   自定义画像可写 `[detect]`（`all` / `any` / `none` / `package_prefix`）自动识别；也可在用户画像顶层写
   `schema_version = 2` + `repos = ["~/Dev/wslman"]` 按仓库路径映射（绝对路径或 `~/`，优先于 `[detect]`）。
   自动识别优先级：`--profile` > 用户 `repos` > 用户 `[detect]` > 内置布局；多个用户画像冲突（repos 或 detect）会报
   `profile.ambiguous`（退 3）；`schema_version` 缺省 1、当前最高 2，过高或旧 schema 用 `repos` 会报
   `profile.invalid` 并提示升级 / 加 `schema_version = 2`；用 `fcmd config profile list` / `show <id>` 查看，
   `fcmd config profile init <id>` 导出内置画像后再改（已存在需 `--force` 才覆盖；`fcmd doctor` 会报告 `profiles` 项）。
   改动后先跑 `fcmd release --root <repo> --check` / `fcmd toolchain --root <repo> --advisory` 复核；
   坏画像文件退 3（`profile.invalid`），未知 id 退 3（`profile.unknown`），缺对应段退 3（`profile.unsupported`）。
   完整字段见 `docs/releasing.md` §4.3；不要把个人画像提交进项目仓库。

## 人工卡点

- **打 tag、建 Release、发布 PyPI 须用户当轮明确授权**；未授权一律不执行。
- **`--replace-assets` 须用户当轮明确授权**（覆盖已发布同名附件的字节）；默认只做幂等补发。
- 不改发行名 / console script / 签名流程。
- 版本号只通过 `make bump` 修改，不手改任一 crate 的 `Cargo.toml`。

## 停止条件

- 版本文件、发布说明、README 三者一致且 `make version` 通过；
- wheel 冒烟通过，产物路径与版本号已核对；
- 预检的 cnb / pypi 项均 ok（缺凭据或上传工具不算准备好）；
- 未授权：交付「发布准备清单」+ 需要执行的命令，停下等确认；
- 已授权：push 门禁失败时没有 tag；tag、Release、PyPI 三处都核对过，发版结果已回填文档。