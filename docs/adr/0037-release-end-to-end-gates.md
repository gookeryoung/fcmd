# ADR 0037: `fcmd release --apply` 端到端发版：先过 push 门禁再打 tag，流水线全绿后才写 PyPI

Status: Implemented
Date: 2026-12-17
Related: `crates/fcmd-cli/src/tools/repo/release/{mod,cnb,git,publish,tests}.rs`、`crates/fcmd-cli/tests/cli_e2e/release.rs`、[ADR 0016](0016-release-command.md)、[ADR 0021](0021-pypi-single-writer.md)、[ADR 0022](0022-windows-cross-compile.md)、[docs/releasing.md](../releasing.md)、[S0001](../specs/0001-cli-contract.md)、[S0002](../specs/0002-distribution.md)、[S0005](../specs/0005-tool-contracts-governance.md)

> 2026-12-17 补丁：E2E 子进程清掉平台注入的 `CNB_*` / `PYPI_TOKEN`，避免 CI 与本地预检结果分叉；
> 本机 `cnb` 上下文改为以 git 远端为准（先校验远端是 cnb.cool 且与 `CNB_REPO_SLUG*` 一致，只有 git
> 不可用时才退回纯环境变量捷径）；fcmd 本地门禁加入 `fcmd check` 治理检查，减少推送后才暴露的云端重跑。
> 另：v0.5.13 由本机仍安装的 0.5.12 客户端打出，旧客户端没有 push 门禁等待逻辑；源码更新后必须重装本机 `fcmd`。

## 背景

`fcmd release --apply` 的旧语义是：本地完成后立即 `git push` 分支与 tag 并返回，PyPI 留给 `--publish` 另跑。实际发版暴露出四个缺口：

- **门禁没通过仍打 tag**：`--apply` 在推 tag 前只跑本地 fmt / clippy / test，不等待 CNB `main` push 的 `ci-governance` / `ci-static` / `ci-test` / `ci-python`。CNB 侧治理或测试失败时 tag 已经存在，四条 tag 流水线随之跑完或失败，留下缺附件的 Release。
- **发版结果「这里少一件」**：`--publish` 不确认 4 条 tag 流水线是否全绿，只盲等附件；任一构建失败要等到超时才暴露。`collect_remote_artifacts` 看到 `dist/` 已有同名 `SHA256SUMS*.txt` 就跳过下载，用了上一版本的清单去校验新产物。
- **PyPI 静默缺失**：本机没有 `PYPI_TOKEN` / `~/.pypirc` 时 `--publish` 把 `collect` / `pypi` / `verify` 三步标 `Skipped`，CNB Release 看起来齐全但 PyPI 没有该版本。
- **失败后无法安全续发**：`.git/fcmd-release` 在 `execute()` 返回后就清除，后续远端门禁或 PyPI 失败时重跑会按 patch+1 跳版本；预检也没有一次性列出缺令牌、缺凭据、缺工具等前置条件。

CNB 提供 `GET /{slug}/-/git/commit-statuses/{full_sha}`，返回该提交上的全部流水线状态：`context` 形如 `cnb/push/pipeline-1(ci-governance)` 或 `cnb/tag_push/pipeline-1(release-linux)`，`state` 为 `pending / success / failure / error / skipped`，并带 `target_url` 日志链接；必须用完整 40 位 SHA 查询。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | `--apply` 默认语义 | 默认端到端：版本同步 → 说明 → 本地门禁 → 提交 → 只推分支 → 等 CNB push 门禁全绿 → 打并推 tag → 等 4 条 tag 流水线全绿 → 等 Release 15 个附件齐并取回校验 → 一次性发 PyPI → 回查 | 一次授权对应一次完整发版；每个不可逆动作（tag、PyPI 写入）前都有可判定的远端门禁 | ①保留 `--apply` 推完即止、靠人记得补 `--publish`：就是「Release 齐了 PyPI 却没发」的来源；②让 `--apply` 只做本地、另设 `--full`：多一个与 `--apply` 语义重叠的执行开关 | `release/mod.rs` `execute()` / `run_release()` |
| D2 | push 门禁判定 | 推分支后用完整 HEAD SHA 轮询 commit-statuses，按 `cnb/push/` 前缀与括号内名字匹配 `ci-governance` / `ci-static` / `ci-test` / `ci-python`；`success` 与 `skipped` 算通过，`failure` / `error` / `canceled` 立即失败并带 context 与 `target_url`，缺失或 `pending` 继续等（10s 间隔，30 分钟超时） | tag 一旦推送就无法安全撤回；CNB 上下文带流水线序号，不能按固定 `pipeline-N` 匹配；`skipped` 是条件流水线的正常结果 | ①等全部提交状态任意状态通过：会把别的 tag 或无关 context 算进来；②按短 SHA 或 tag 名查询：CNB 返回空数组；③只在本地跑 `make check`：本地与 CNB 镜像/治理脚本不一致时挡不住 | `release/cnb.rs` `PipelineKind` / `gate_state()` / `wait_pipeline_gate()` |
| D3 | tag 流水线判定 | 打 tag 推送后先用同一接口等 `cnb/tag_push/` 的 `release-linux` / `release-aarch64` / `release-musllinux` / `release-windows` 全绿，再等 Release 附件 | 流水线失败时立即给出日志链接，不再对着缺附件的 Release 盲等 30 分钟；全绿后附件仍可能晚几秒到，所以 collect 仍有等待 | ①只等附件：失败时白等超时且没有失败原因；②不等待直接 collect：会把「还在构建」当「缺件」 | `release/publish.rs` `publish()`、`release/cnb.rs` `wait_release_assets()`（600s） |
| D4 | PyPI 凭据与前置条件 | 缺 `PYPI_TOKEN` 且无 `~/.pypirc` 直接报错，不再静默跳过；端到端发版预检在改文件前检查 `CNB_TOKEN`、`curl`、PyPI 凭据与 `uv`/`uvx`，缺任一项退出 3 并把项写入 `error.details[]` | 发版缺件必须尽早失败；让「缺凭据只核 Release」这种半成品状态不存在 | ①保留无凭据跳过：CNB 看似成功、PyPI 缺版本；②只在 `publish()` 报错：版本已改、分支已推、tag 已打，代价太大 | `release/mod.rs` 预检 `cnb` / `pypi`、`release/publish.rs` |
| D5 | 本地路径与续发 | 新增 `--no-publish`（与 `--publish` 互斥）：`--apply --no-publish` 只做本地 tag 与推送，跳过远端门禁和 PyPI，供本地 fixture / 离线预发；端到端 `--apply` 要求当前分支为 `main`；远端已有同名 tag 且指向 HEAD 视为续发，否则报错 | E2E 用本地裸远端，不能要求 CNB 令牌；非 main 分支推送不会触发同名门禁；tag 不可移动，能续发的只有同一提交 | ①让 E2E 打桩 CNB API：测试脆弱且不验证真实预检；②允许任意分支端到端发版：门禁未必覆盖；③远端有 tag 就一律拒绝：失败续发会被卡死 | `release/mod.rs` Args、`release/git.rs` `remote_snapshot()` / `git_push_branch()` / `git_push_tag()` |
| D6 | 版本 marker 生命周期 | `.git/fcmd-release` 只在 `--apply` / `--publish` 整次成功后清除；`--dry-run` 不执行、不 fetch、不清除 | 远端门禁失败后当前版本已等于目标版本，保留 marker 才能重跑沿用同一版本而不是跳 patch | ①`execute()` 结束即清除：远端阶段失败后重跑必跳版；②每次从版本号 +1 推断：同上 | `release/mod.rs` `run_release()` / `execute()` |
| D7 | 附件取回与校验和 | 校验和文件（`SHA256SUMS*`）每次都从当前 Release 重新取回，不因 `dist/` 已有同名文件跳过；产物文件仍按本地缺失才取 | 校验和没有版本前缀，`dist/` 里残留旧版本同名文件会把新产物判错 | ①全部文件强制重下：浪费流量与时间；②只信本地 `dist/`：跨版本残留会让校验失败或误过 | `release/cnb.rs` `assets_to_fetch()` |
| D8 | 测试策略 | 单元测试覆盖 `gate_state` 的通过、等待、失败、取消、tag 四流水线判定与 `assets_to_fetch` 刷新校验和；CLI E2E 覆盖 `--apply --no-publish`、`--apply --dry-run` 不写不打 tag、本地远端下默认 `--apply` 预检失败退 3 且不改文件 | 门禁判定是纯函数可在 CI 覆盖；端到端路径在本地 fixture 上验证「缺 CNB 时在改文件前失败」 | ①只测成功路径：失败不打 tag 的核心约束无回归保护；②依赖真实 CNB：测试不可离线复现 | `release/tests.rs`、`tests/cli_e2e/release.rs` |

## 不变量

- **I1 tag 前必有远端 push 门禁**：端到端 `--apply` 只有在 CNB 4 条 push 流水线全部 `success` 或 `skipped` 后才创建或推送 tag；任一失败/超时都不得出现新 tag。
- **I2 流水线全绿才写 PyPI**：任一条 tag 流水线未全绿，不取回校验、不执行 PyPI 上传；`collect` / `pypi` / `verify` 不得在缺附件时标 `done`。
- **I3 前置条件先失败**：端到端发版缺 `CNB_TOKEN`、`curl`、PyPI 凭据或上传工具时，在版本同步/提交/tag 之前以退出 3 失败；缺凭据不得静默跳过。
- **I4 校验和必须当前版本**：`SHA256SUMS*` 每次从当前 Release 取回，不得复用 `dist/` 同名旧文件。
- **I5 marker 成功才清**：`.git/fcmd-release` 在整次流程成功收尾后才删除；`--dry-run` 零副作用且不联网。
- **I6 重跑幂等**：失败续发沿用同一目标版本；已存在的 Release 附件可复用，校验和重取；PyPI 已上传文件用 `--check-url` / `--skip-existing` 跳过。

## 方案

### 端到端顺序

```text
bump → notes → gates(local) → commit
  → push(branch, remote)
  → push-ci: 等 cnb/push/* 4 条（ci-governance / ci-static / ci-test / ci-python）
  → tag: git tag -a + push tag
  → release-ci: 等 cnb/tag_push/* 4 条（release-linux / release-aarch64 / release-musllinux / release-windows）
  → collect: 等 15 个附件齐 → 取回 11 个文件（SHA256SUMS* 强制重取）→ 按四份清单校验
  → pypi: uv publish / twine upload 5 个文件（已存在跳过）
  → verify: 回查 PyPI 5 个文件
```

### `--apply --dry-run` 与 `--publish`

- `--apply --dry-run` 只打印上述完整计划：不 fetch、不改版本、不跑门禁、不打 tag，也不要求 CNB / PyPI 凭据。
- `--publish` 等价于后半场：要求 tag 指向 HEAD、工作区干净、版本同步，预检同样检查 CNB 与 PyPI 凭据，然后执行 `release-ci → collect → pypi → verify`。
- `--no-publish` 只改变 `--apply`：保留旧本地行为（tag 与分支一起推、不等远端、不发 PyPI），与 `--publish` 互斥。

### 兼容与迁移

- 新增 `--no-publish` 开关与 `push-ci` / `release-ci` 两个步骤 id，新增 `cnb` / `pypi` 两个预检 id 和错误码 `release.remote-gate-failed` / `release.remote-gate-timeout` / `release.pypi-credentials-missing`；JSON 信封与退出码不变。
- 旧脚本里 `--apply` 后跟 `--publish` 的用法仍可运行（`--apply` 已端到端，`--publish` 被 `apply` 分支覆盖），但文档统一为只跑 `--apply`；补发才用 `--publish`。
- 本地 fixture / 离线场景必须显式传 `--no-publish`，否则预检以缺 CNB 配置拒绝。

### 边界与例外

- CNB 查询必须用完整 40 位 SHA；短 SHA 或 tag 名返回空数组会被当作缺失而一直等待直到超时。
- `skipped` 门禁视为通过；未知状态按 `pending` 继续等；`canceled` / `cancelled` / `error` / `failure` 视为失败。
- push 门禁失败后修复代码并提交再重跑 `--apply`，marker 保留会沿用同一版本；tag 流水线失败后 tag 已存在，提示提高 patch 版本并显式 `--version X.Y.Z`。
- Release 附件最多等 10 分钟；push / tag 流水线最多等 30 分钟。

## 测试清单

| 层 | 覆盖 | 位置 |
|---|---|---|
| 单元 | `gate_state`：全绿/跳过通过、pending/缺失继续等、失败带 context 与日志链接、tag 四流水线失败识别；`assets_to_fetch` 强制重取校验和 | `crates/fcmd-cli/src/tools/repo/release/tests.rs` |
| 单元 | `publish_steps_planned` 顺序为 `release-ci → collect → pypi → verify` | `crates/fcmd-cli/src/tools/repo/release/tests.rs` |
| CLI E2E | `--apply --no-publish` 本地全流程；`--apply --dry-run` 计划完整且不写文件、不打 tag；本地裸远端下默认 `--apply` 预检失败退 3 且不改版本/不打 tag | `crates/fcmd-cli/tests/cli_e2e/release.rs` |
| 门禁 | `make check`（含 fmt / clippy / test）、`make doc-lint`、`make constraint-check`、`make adr-check`、`fcmd check` | 仓库门禁 |

## 分期

| 期 | 内容 | 风险 |
|---|---|---|
| **P0** | 端到端 `--apply`、push/tag 门禁等待、PyPI 前置检查、marker 延后清除、校验和重取、`--no-publish`、测试与文档 | 中：增加远端等待时间，但把不可逆动作前移了门禁 |

## 后果

- **正向**：一次 `fcmd release --apply` 能从版本准备走到 CNB Release 与 PyPI；push 门禁失败时不会再有 tag；缺凭据/缺工具在改文件前暴露；校验和不再被旧 `dist/` 污染。
- **负向**：`--apply` 默认耗时变长（要等 CNB push 与 tag 两段流水线）；本地测试与离线预发必须显式加 `--no-publish`。
- **风险与缓解**：CNB commit-statuses 接口或 context 命名变化会让等待超时 → 名称与前缀集中在 `PipelineKind::names()` / `prefix()`，单测覆盖；token 缺提交状态读取权限 → 预检提示检查权限，失败带 HTTP/上下文信息。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P0 | 已落地 | `crates/fcmd-cli/src/tools/repo/release/mod.rs` | `crates/fcmd-cli/tests/cli_e2e/release.rs` | `c89cf9f` |

## 交接（会话结束更新）

- 当前阶段：已落地（Implemented）；P0 全部完成
- 已完成：端到端 `--apply`、push/tag 门禁、PyPI 前置检查、marker 延后清除、校验和重取、`--no-publish`、单元 / E2E 测试、releasing 指南 / release skill / S0001 / S0002 / S0005 同步；`make check` 全绿（393 单测 + 171 CLI E2E + 治理 / 文档门禁）；补丁修复 E2E 子进程未清理平台 `CNB_*` / `PYPI_TOKEN` 导致的 CI 环境分叉，本机 `cnb` 上下文改为以 git 远端为准并校验 `CNB_REPO_SLUG*`，fcmd 本地门禁加入 `fcmd check`
- 下一步：v0.5.13 tag（`dcf574b`）已红（push `ci-test` 失败、4 条 tag 流水线失败），不要发布它；v0.5.15（`5d44fc4`）已用本机重装后的 `fcmd release --apply` 端到端发出：本地门禁 4 条 → push git 门禁 4 条 → tag → 4 条 tag 流水线 → 15 个附件 → PyPI 5 文件一次性上传并回查，`fcmd release --status` 退 0；后续版本沿用同一链路
- 已知坑：commit-statuses 必须用完整 40 位 SHA；本地 fixture 发版测试要带 `--no-publish`；端到端 `--apply` 预检要求远端是 cnb.cool 且配置了 CNB / PyPI 凭据；执行 `release --apply` 的 `fcmd` 必须是包含本流程的新版本（旧 0.5.12 仍会提前打 tag）