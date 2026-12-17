# ADR 0038: release 支持安装包类产物的幂等补发与 wslman 画像

Status: Implemented
Date: 2026-12-17
Related: `crates/fcmd-cli/src/tools/repo/release/{mod,cnb,ci,publish,status,tests}.rs`、`crates/fcmd-cli/src/tools/repo_profile.rs`、`.cnb.yml`、[ADR 0011](0011-release-only-on-cnb.md)、[ADR 0016](0016-release-command.md)、[ADR 0021](0021-pypi-single-writer.md)、[ADR 0022](0022-windows-cross-compile.md)、[ADR 0037](0037-release-end-to-end-gates.md)、[docs/releasing.md](../releasing.md)、[S0001](../specs/0001-cli-contract.md)、[S0002](../specs/0002-distribution.md)、[S0005](../specs/0005-tool-contracts-governance.md)

## 背景

`fcmd release` 现在能端到端处理 fcmd 与 speeda，但既不能发布安装包类产物（NSIS `setup.exe`、便携 zip），也不能把本机已有产物重传到 CNB Release：

- **附件清单与上传通道写死在 fcmd 上**：15 个 Release 附件硬编码在 `release/publish.rs:142-160`；`--ci` 只有构建 / 校验 / 签名 / 取回 / 发布 PyPI，没有上传阶段（`release/ci.rs:5-181`）；上传由 CNB 流水线的 `cnbcool/attachments` 完成（`.cnb.yml:328,392,450,532`）。本机 `--publish` 只取回、校验、写 PyPI，明确不构建、不签名、不上传 Release 附件（ADR 0022 I4）。
- **同级仓库 wslman 的发版流程相反且全靠手工**：它只能在 Windows 本机用 `scripts/package.ps1` 跑 `tauri build` 产 `WSLMan_<ver>_<arch>-setup.exe` 与 `-portable.zip`、卡 H1 ≤ 10 MiB、写 `release/SHA256SUMS.txt`（`scripts/package.ps1:79-149`，支持 `-SkipBuild -KeepPortable` 只补 SETUP 并保留已发布便携包字节）；`scripts/verify-artifacts.ps1` 校验存在性 / H1 / zip 结构 / 清单哈希；CNB 的 tag 流水线只有只读 `release-check`（wslman `.cnb.yml:390-421`），不建 Release、不传产物，上传靠人工（wslman `docs/releasing.md:113-124`）。
- **画像识别先撞车**：`RepoProfile::detect` 目前把「有 `apps/desktop/src-tauri/tauri.conf.json` + `crates/core/Cargo.toml`」判成 speeda（`repo_profile.rs:33-37`），而 wslman 恰好同时具备这两条路径，今天会被误判成 speeda；`toolchain` 共用同一画像，不能只改 release。
- **重复发布没有安全口径**：CNB 同名附件会互相覆盖（`docs/releasing.md:165`），本机重传缺件没有工具可用；wslman 的 `-KeepPortable` 说明存在「只重打 SETUP、保留便携包字节」的补发场景，需要一个默认不自毁、重跑幂等的上传契约。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | 能力拆分 | 拆成三块：① 画像级「安装包 / 额外产物」模型；② 幂等 Release 附件发布阶段（`upload` / `verify-assets`）；③ `wslman` 画像 | 一套机制同时覆盖「setup 等安装包发布」与「重复 / 补发」；不给 fcmd 写专用分支 | 只做 wslman 专用命令：fcmd 自身缺件恢复仍无工具；做成通用插件体系：超出当前两个场景 | `release/{mod,publish,status,cnb}.rs`、`repo_profile.rs` |
| D2 | 产物模型 | 画像声明安装包产物：本地目录（wslman `release/`）、清单文件 `SHA256SUMS.txt`、按版本与架构生成的期望文件名（`WSLMan_<ver>_<arch>-setup.exe`、`-portable.zip`）、体积上限（10 MiB，wslman H1）、校验钩子；`expected_release_assets` 与 `--status` 行由画像生成，不再只认 fcmd 的 15 项 | wslman 的命名、清单、H1、zip 结构规则已有真源；清单哈希可直接作为幂等比对依据 | 把期望文件硬编码进 fcmd：每加一个产物改一次 release 源码；上传时只按文件名不校验哈希：坏字节会进 Release | `release/publish.rs:142`、`release/status.rs:97`、`repo_profile.rs` |
| D3 | 构建归属 | Tauri / NSIS 不搬进 CNB、不在 Rust 重写；wslman 仍以 `scripts/package.ps1` 与 `scripts/verify-artifacts.ps1` 为唯一构建 / 自检真源，wslman 画像通过画像声明的 PowerShell 钩子调用（仅该画像豁免 ADR 0016 I7「不调仓库脚本」，只调用、不解析） | 两份实现必然漂移；CNB 没有 Windows 节点，NSIS 与真实 `wsl.exe` 行为无法在 Linux 复现（ADR 0011 背景） | Rust 内重写打包 / zip / 清单逻辑（复制规则、引入 zip 依赖、仍要验证 Tauri 产物布局）；要求人工先手跑 `package.ps1` 再跑 release（打断 `--apply` 一次授权走完的语义） | `repo_profile.rs` 的 wslman 画像、`release/mod.rs` |
| D4 | 顺序与同源 | wslman `--apply`：`bump(4 处 + 两个 lock) → notes → gates → commit → package → artifacts → 推分支 → 等 push 门禁 → tag → 等 release-check → upload → verify-assets`；`package` 必须在已提交的干净树上执行，构建窗口内 HEAD 或已跟踪文件变化即拒绝打 tag | 直接对应 wslman alpha.2「tag 与产物隔 89 个文件」事故；commit 后构建才能断言产物输入树就是 tag 指向的树 | `package → commit → tag`（构建树可能不等于 HEAD）；边打包边改文件（无同源断言） | `release/mod.rs`、wslman `scripts/package.ps1` |
| D5 | 上传语义（冗余 / 补发） | 远端附件与本地 `SHA256SUMS.txt` 比对：缺失 → 上传；同名同哈希 → 跳过（重跑 no-op）；同名异哈希 → 默认 `release.asset-conflict` 退 5，只有显式 `--replace-assets` 才替换；`SHA256SUMS.txt` 最后上传；上传后重列附件并下载回算 SHA256 回查 | 只补缺失、保留已发布字节（对应 `-KeepPortable`）；不静默覆盖已发布字节（CNB 同名附件会互相覆盖） | 一律覆盖：同版本字节被悄悄换掉，已下载用户的校验值失效；只传不查：截断 / 漏传要到用户侧才暴露 | `release/cnb.rs` 新增上传与比对、`release/publish.rs` |
| D6 | 上传通道 | 本机走 CNB OpenAPI（`curl` + `CNB_TOKEN`，需 Release 写权限）：Release 不存在则创建，附件按「申请上传地址 → PUT 文件 → 确认 / 发布」上传；封装在 `release/cnb.rs` | 现有代码只有查询 / 下载（`release/cnb.rs:496,658,672`），`http_request_full` 可直接发 PUT；不复用 CNB 流水线插件 | 本机调 `cnbcool/attachments`：只是 CNB 流水线插件，本机不可用；把上传塞进 CNB 某条流水线：拿不到本机 `release/` 文件 | `release/cnb.rs` |
| D7 | wslman 画像 | 识别改用 wslman 独有特征（`crates/core/Cargo.toml` + `apps/desktop/src-tauri/tauri.conf.json` 且无 `crates/server`，或按 package name `wslman-*`）；版本落点：`Cargo.toml` workspace、`apps/desktop/package.json`、`apps/desktop/src-tauri/tauri.conf.json`、`apps/desktop/src-tauri/Cargo.toml`，以及根与 `apps/desktop/src-tauri` 两份 `Cargo.lock`；门禁：fmt / clippy / test（可加 `npm --prefix apps/desktop run check`）；CNB 门禁 context 名单按画像配置（push：governance / rust / ui / audit；tag：release-check）；跳过 PyPI，`--publish` 语义改为「等 tag 校验 → 从 `release/` 幂等补发 → 回查」 | 现画像检测把 wslman 误判成 speeda；fcmd 的 `PipelineKind` 固定四条流水线名，wslman 的 job 名带中文与 `·`，不能直接复用；wslman 无 PyPI 分发 | 复用 speeda 画像：门禁、tag 语义、产物全不对；只在 README 写手工步骤：等于没接入 | `repo_profile.rs`、`release/cnb.rs`、`release/mod.rs`、`release/version.rs` |
| D8 | fcmd 自身补发 | 默认链路不变（CNB 构建、上传，本机 `--publish` 仍不传 Release 附件，ADR 0022 I4 默认成立）；新增显式恢复开关 `--republish-assets` 与隐藏 `--ci upload-assets`，允许从已按 `SHA256SUMS*` 校验过的 `dist/` 补传缺失附件（走 D5 同一比对逻辑） | 半个 Release 时不必重跑整条 tag 流水线；显式开关保证默认发布源仍唯一 | 默认把本机纳入上传链路：多一条可能漂移的源，违背 ADR 0022 的收紧方向；不提供恢复手段：只能重跑流水线 | `release/{mod,ci,cnb}.rs` |
| D9 | 契约变化 | 新增步骤 id：`package` / `artifacts` / `upload` / `verify-assets`；`--status` 表增加安装包行（无 PyPI 的画像该列显示 `—`）；新增错误码 `release.artifact-missing`（退 3）、`release.artifact-mismatch` / `release.asset-conflict`（退 5）、`release.upload-failed`（退 1）；JSON 信封与既有退出码语义不变 | 复用现有 `step.status` 与错误分类，H5 / H6 不动；文件缺失是前置条件，校验冲突是检查不通过 | 新开子命令 / 新信封：破坏 `release` 现有契约；冲突也退 1：与前置条件失败无法区分 | `release/ci.rs`、`release/status.rs`、S0001 / S0005 |

## 不变量

- **I1 默认只读**：预演与 `--check` 不联网、不写文件；上传只发生在 `--apply` / `--publish` / 显式 `--republish-assets`。
- **I2 先校验后上传**：上传前任一不满足即不传：版本与 tag 一致、产物存在、`SHA256SUMS.txt` 哈希与本地字节一致、体积 / 结构校验通过；不得上传未经校验的本地文件。
- **I3 不静默覆盖**：远端同名同哈希跳过；缺失上传；同名异哈希必须报 `release.asset-conflict`，只有显式 `--replace-assets` 才替换；`SHA256SUMS.txt` 最后上传。
- **I4 同源**：wslman 的 tag 提交树必须等于构建输入树；构建窗口内 HEAD 变化或工作树不干净时不得打 tag。
- **I5 上传后回查**：上传完成必须以重列附件 + 下载回算 SHA256 全部一致为准，否则非零退出且不得清 marker。
- **I6 fcmd 默认发布源不变**：fcmd 画像默认仍由 CNB 流水线构建并上传，本机上传只走显式恢复开关；wslman 因 CNB 无 Windows 节点，本机是唯一构建与上传源。
- **I7 构建规则单一来源**：NSIS / 便携包 / H1 / 清单规则只在 wslman 脚本维护，fcmd 只调用钩子与解析通用清单，不复制打包规则。

## 方案

### 端到端顺序

wslman 画像（`fcmd release --root <wslman> --apply`，仅 Windows）：

```text
bump(4 处版本 + 2 份 lock) → notes → gates → commit
  → package  (调用 scripts/package.ps1：tauri build → NSIS + portable zip + SHA256SUMS，H1 ≤ 10 MiB)
  → artifacts (调用 scripts/verify-artifacts.ps1：存在性 / H1 / zip 结构 / 清单哈希)
  → push(branch) → push-ci（等 governance / rust / ui / audit）
  → tag → release-ci（等 release-check）
  → upload（缺失上传 / 同哈希跳过 / 异哈希冲突，SHA256SUMS 最后）
  → verify-assets（重列 + 下载回算 SHA256 → 清 marker）
```

fcmd 画像的 `--apply` 顺序不变（D8）；`--republish-assets` 是显式恢复分支：校验 `dist/` 清单 → 比对 Release → 缺则传 / 同则跳 / 异则拒。

### 产物模型与画像

- 画像新增「安装包产物」描述：本地目录、清单文件名、期望文件（版本 / 架构占位）、体积上限、校验钩子命令（package / artifacts）。fcmd 现有 15 项仍由同一期望集合表达，不再有硬编码分支。
- wslman 的产物期望为 `WSLMan_<ver>_<arch>-setup.exe`、`WSLMan_<ver>_<arch>-portable.zip`、`SHA256SUMS{arch_suffix}.txt`（x64 展开为 `SHA256SUMS.txt`，arm64 展开为 `SHA256SUMS-arm64.txt`）；`files` / `manifest` 模板支持 `{version}` / `{arch}` / `{arch_suffix}`（x64 后缀为空、其余架构为 `-<arch>`）；`--status` 对 wslman 只列本地 `release/` 与 Release 两列。
- 上传 / 补发摘要明确区分「补传 / 替换 / 同哈希跳过」并点名附件（如仅补 setup 时显示「替换 1 个（…setup.exe）；跳过 1 个同哈希（…portable.zip）」），全部一致时也点名跳过附件。
- 安装包清单可选 minisign 签名：画像 `[release.installer]` 写 `sign_manifest = true`（默认关闭）时，上传前生成 `<manifest>.minisig` 并在清单后上传 / 回查；清单字节未变且远端已有签名时沿用远端签名，避免 minisign 时间戳造成重跑冲突。
- `--publish` 对 wslman 复用 fcmd 的「tag 指向 HEAD、工作区干净、版本同步」前置检查，后半场为 `release-ci → upload → verify-assets`；无 PyPI 阶段。
- `package` 前记录当前 HEAD 与已跟踪文件快照（或 `git status --porcelain` 干净断言），`package` 后再断言一次；变化则以 `release.precondition-failed` 停在打 tag 前。

### 兼容与迁移

- 现有 fcmd / speeda 行为与参数默认值不变；新增开关与步骤 id 为向后兼容扩展。
- ADR 0022 I4 的「本机不上传附件」默认仍成立，仅由 `--republish-assets` / `--ci upload-assets` 显式绕过；在 ADR 0022 加修订注记指向本 ADR。
- wslman 侧改 `docs/releasing.md` §5 / §7 与 release skill：上传由 `fcmd release` 执行，人工仍保留打 tag / 建 Release 的授权卡点。

### 边界与例外

- CNB 上传 / 建 Release 的接口、权限与三阶段流程在 P0 先实测（仓库现有代码只有 GET / 下载）；实测不通过则不进入实现，不以未验证接口写码。
- 上传失败 / 超时按 D5 重跑幂等：已成功附件同哈希跳过，只补剩余；不得用「重试」触发覆盖。
- `--replace-assets` 仅用于明确的换包场景（如 wslman `-SkipBuild -KeepPortable` 后只换 SETUP）：要求目标版本未正式对外声明，或用户明确授权；替换后必须重传清单并回查成功。
- wslman 的 `-SkipBuild` 可能复用旧 target 产物：`package` 钩子默认禁止 `-SkipBuild`；显式传入时必须同时校验 HEAD 与上次构建记录一致，否则拒绝。
- 非 Windows 上对 wslman 画像执行 `--apply` 在预检退 3；wslman 的安装包未签名（只有 `SHA256SUMS.txt`），本 ADR 不引入 Authenticode，签名扩展留给后续 ADR。

## 测试清单

| 层 | 覆盖 | 位置 |
|---|---|---|
| 单元 | `SHA256SUMS.txt` 解析；期望安装包文件按版本 / 架构生成；上传判定表（缺失上传 / 同哈希跳过 / 异哈希冲突 / `--replace-assets` 替换）；wslman 画像识别不落入 speeda；版本落点与锁文件同步 | `crates/fcmd-cli/src/tools/repo/release/tests.rs` |
| 单元 | wslman `--apply` 步骤顺序含 `package → artifacts → push → tag → upload → verify-assets`；非 Windows 预检失败 | `crates/fcmd-cli/src/tools/repo/release/tests.rs` |
| CLI E2E（本地 fixture） | 伪 wslman 仓库（假 package 钩子产出小文件 + 清单）：`--apply` 全流程、`--publish` 重跑无操作、缺件补传、异哈希冲突退 5、同源断言拒绝脏工作树 | `crates/fcmd-cli/tests/cli_e2e/release.rs` |
| 手动验证 | 真 Windows 上跑 wslman `package` + `artifacts` + 真 CNB 测试 Release 上传 / 回查；`-SkipBuild -KeepPortable` 场景只换 SETUP 且 portable 哈希不变 | 发版前清单 |
| 门禁 | `make doc-lint`、`make constraint-check`、`make adr-check`、`make check` | 仓库门禁 |

## 分期

| 期 | 内容 | 风险 |
|---|---|---|
| **P0** | 修画像识别冲突；wslman 画像（版本落点 / 门禁 / 说明 / tag 流程 / 无 PyPI）；安装包产物模型与钩子；CNB 建 Release + 上传 + 回查封装；wslman `--apply` / `--publish` 端到端；`--status` 扩展；单测与 fixture E2E；文档同步（S0001 / S0002 / S0005 / releasing / release skill / wslman 指南） | 中：真实 CNB 上传接口与门禁 context 名称需实测确认 |
| **P1** | fcmd 显式 `--republish-assets` 与隐藏 `--ci upload-assets`；可选对安装包清单做 minisign 签名 | 中：触碰 ADR 0022 I4 的默认收紧边界，必须靠显式开关与测试锁住 |
| **P2** | wslman `_arm64` 独立命名与清单；按需仅补单件（如只补 setup）的友好输出 | 低 |

## 后果

- **正向**：wslman 的发版从「本机打包 + 人工上传」变成 `fcmd release` 可编排、可回查的一条链；fcmd 的 Release 缺件有幂等补发手段；安装包类产物成为画像数据而不是硬编码。
- **负向**：`release` 增加跨仓库钩子调用与 CNB 上传面，代码与测试面变大；wslman 发版强依赖 Windows 本机与 CNB 写权限令牌。
- **风险与缓解**：CNB 上传 API 或门禁 context 命名变化 → 接口集中在 `release/cnb.rs`，失败带 HTTP 与上下文信息并在 P0 实测；Tauri NSIS 构建非确定性导致同版本重打包哈希变化 → 默认拒绝同名异哈希，换包必须显式 `--replace-assets` 并重传清单。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P0 | 已落地 | `crates/fcmd-cli/src/tools/repo/release/`、`crates/fcmd-cli/src/tools/repo_profile.rs`、`crates/fcmd-cli/src/tools/repo/toolchain/` | `crates/fcmd-cli/src/tools/repo/release/tests.rs`、`crates/fcmd-cli/tests/cli_e2e/release.rs`、`crates/fcmd-cli/tests/cli_e2e/common/mod.rs` | `4900d56` |
| P1 | 已落地 | `crates/fcmd-cli/src/tools/repo/release/mod.rs`、`crates/fcmd-cli/src/tools/repo/release/ci.rs`、`crates/fcmd-cli/src/tools/repo/release/cnb.rs`、`crates/fcmd-cli/src/tools/repo/release/publish.rs`、`crates/fcmd-cli/src/tools/repo/release/installer.rs`、`crates/fcmd-cli/src/tools/repo/release/build.rs`、`crates/fcmd-cli/src/tools/repo_profile.rs` | `crates/fcmd-cli/src/tools/repo/release/tests.rs`、`crates/fcmd-cli/src/tools/repo_profile.rs`、`crates/fcmd-cli/tests/cli_e2e/release.rs` | 01fc0ee |
| P2 | 已落地 | `crates/fcmd-cli/src/tools/repo/release/installer.rs`、`crates/fcmd-cli/src/tools/repo/release/publish.rs`、`crates/fcmd-cli/src/tools/repo/release/mod.rs`、`crates/fcmd-cli/src/tools/repo/release/ci.rs`、`crates/fcmd-cli/src/tools/repo/profiles/wslman.toml` | `crates/fcmd-cli/src/tools/repo/release/tests.rs`、`crates/fcmd-cli/src/tools/repo_profile.rs` | caa30d1 |

## 交接（会话结束更新）

- 当前阶段：P0 / P1 / P2 均已落地（`Status: Implemented`）
- 已完成：P0 画像识别区分 wslman / speeda（`wslman-*` 包名与 `crates/server` 有无）；`toolchain` 新增 `wslman` 画像；`release` 新增 `WSLMAN` 画像（4 个版本落点 + 两份 lock、fmt / clippy / test 门禁、tag / push 门禁按画像配置、跳过 PyPI）；安装包产物模型 `installer.rs`（期望文件、清单与哈希 / 体积校验、幂等上传判定）；`cnb.rs` 新增 Release 查 / 建 / 三阶段上传 / 发布封装；`--apply` 在 `commit` 后执行 `package` / `artifacts` 并做同源断言，`--publish` 走 `release-ci → upload → verify-assets`；`--status` 对 wslman 列 `release/` 与 Release 两列（PyPI 显示 `—`）；`--replace-assets` 显式替换开关；单测 46 项与 E2E 19 项、治理 / 文档门禁；文档同步 S0001 / S0002 / S0005 / `docs/releasing.md` / release skill
- 已完成 P1：fcmd `--republish-assets` 显式恢复分支（仅 fcmd、校验 `dist/` 四份 `SHA256SUMS*`、缺失上传 / 同哈希跳过 / 异哈希冲突、上传后下载回查；本地附件优先 `dist/` 并兜底仓库根 / 发布说明）；隐藏 `--ci upload-assets` 复用同一逻辑（`CNB_BRANCH`）；`[release.installer] sign_manifest = true` 可选清单签名（minisign 生成 `<manifest>.minisig`、清单未变且远端有签名则沿用、预检 `sign` 项）；单测与 E2E 覆盖
- 已完成 P2：安装包模板新增 `{arch_suffix}`（x64 展开为空、其余架构为 `-<arch>`），`files` / `manifest` / 期望附件 / 校验 / 预检 / 上传与签名回查全部按展开后的清单名走；内置 wslman 清单改为 `SHA256SUMS{arch_suffix}.txt`（x64 仍为 `SHA256SUMS.txt`，arm64 为 `SHA256SUMS-arm64.txt`）；上传 / 补发摘要区分补传 / 替换 / 同哈希跳过并点名附件；单测与 E2E 覆盖模板展开、skipped 摘要与清单计算
- 下一步：真实 Windows 上对 wslman 跑一次 `fcmd release --root F:\Dev\wslman --check` 与（授权后）`--status`，实测 CNB 写接口与 `release-check · 只读` context；wslman 侧 `scripts/package.ps1` 在 arm64 上需产出 `release/SHA256SUMS-arm64.txt`（x64 保持 `SHA256SUMS.txt`）
- 已知坑：CNB 写接口（建 Release / 申请上传地址 / PUT / 确认 / PATCH）按已确认的三阶段文档实现，但离线测试未真正调用；wslman CNB push / tag 门禁 context 名称（含中文与 `·`）待真实流水线实测；非 Windows 上 wslman `--apply` 在预检退 3；`release/` 必须在仓库 `.gitignore` 里，否则同源断言会把产物当脏工作树拒绝打 tag
- 未决：wslman 仓库自身的 `docs/releasing.md` §5/§7、release skill 与 `scripts/package.ps1` 的 arm64 独立清单（`SHA256SUMS-arm64.txt`）未改，跨仓库同步留待 wslman 仓库单独提交