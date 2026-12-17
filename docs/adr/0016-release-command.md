# ADR 0016: 发版下沉到 CLI：`fcmd release`

Status: Implemented
Date: 2026-12-15
Related: `crates/fcmd-cli/src/tools/repo/release/mod.rs`、`crates/fcmd-core/src/error.rs`、`crates/fcmd-cli/src/registry.rs`、[S0001](../specs/0001-cli-contract.md)、[ADR 0015](0015-adr-command-and-check.md)、[docs/releasing.md](../releasing.md)、[ADR 0022](0022-windows-cross-compile.md)

> 2026-12-16 修订：`--publish` 不再构建 Windows 产物或上传 Release 附件，只等 Release 15 个附件齐后
> 取回校验并一次性写 PyPI（[ADR 0022](0022-windows-cross-compile.md)）。
>
> 2026-12-17 修订：`--apply` 默认端到端（先推分支并等 CNB push 门禁全绿才打 tag，再等 4 条 tag 流水线
> 全绿、取回校验附件并一次性发 PyPI），新增 `--no-publish` 本地路径；`--publish` 保留为只补后半场。
> 见 [ADR 0037](0037-release-end-to-end-gates.md)。

## 背景

fcmd 与 speeda 的发版都是一串手工步骤，两套流程各写各的：

- fcmd：`scripts/bump_version.py` 只改 `Cargo.toml` 的 `[workspace.package].version`，不更新 `Cargo.lock`；说明文档手写；随后按 `docs/releasing.md` 跑 `make check` / `wheel-smoke` / `installer-smoke`、手工 commit、`git tag`、`git push origin main --tags`。
- speeda：`scripts/bump-version.mjs` 改 7 处（两个 `Cargo.toml`、两个 `Cargo.lock`、`package.json`、`tauri.conf.json`、`App.svelte` 的 `v0.1.x` 文案），再 `make push`，最后 `make release`（`scripts/release.ps1`：预检 → 构建 NSIS / 便携包 → 推 OCI → oras 校验 → tag → push）。

问题不在「脚本写不出来」，而在三处漂移与两处不可预演：

- **版本落点靠人记**：fcmd 的 bump 脚本与 speeda 的 7 处清单是两份知识；fcmd 的 lock 不在脚本里，漏更就靠 `cargo` 下次自行改写。
- **顺序靠人记**：speeda 必须先有 OCI 制品再打 tag（tag 触发流水线去取制品），fcmd 反过来是 tag 触发 CI 构建；两条流程的「先做什么」完全相反，写错就是一次空跑或一次坏发布。
- **agent 无法结构化问「现在能不能发」**：只能读 `docs/releasing.md` 再逐条猜，且 `make` 在 Windows 上没有 Git Bash 就跑不起来。
- **不可逆动作混在同一条命令里**：`git push --tags` 与「改版本号」之间没有台阶，想先看看会改什么只能靠人肉 diff。

`fcmd` 已经是「一个入口、一套退出码、每个工具都有 `--json`」的工具集（H5 / H6），`adr` 也证明了仓库治理类命令可以放进 CLI。把发版流程放进 CLI，是把它从「两个仓库各自的脚本」变成「一个可预演、可执行、可被 agent 消费的工具」的自然位置。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
| --- | --- | --- | --- | --- | --- |
| D1 | 命令形态 | 顶层 `fcmd release` 子命令 | 用户要求取消 `dev` 命令组并把 release 铺平；发版是独立工具，与 `adr` 平级，`fcmd --help` 里直接可见 | `fcmd dev release` 命名空间：多一层容器、无实际复用，用户明确取消；`fcmd dev --release` 开关：帮助里看不出它还有多个参数，用户已否决 | `crates/fcmd-cli/src/tools/repo/release/mod.rs` |
| D2 | 执行方式 | 两个入口：默认只读预演，`--apply` 一次顺序跑完版本同步 → 说明 → 门禁 → 提交 → tag → 推送 | 用户要求「不要细分」；一次授权对应一次完整发版，减少漏步骤；默认预演仍保留「先看一眼」 | 四级台阶（`--apply` / `--commit` / `--tag` / `--push`）：用户明确否决，命令面太碎、agent 要记顺序；一个 `--yes` 无预演：看不到会改什么 | `crates/fcmd-cli/src/tools/repo/release/mod.rs` |
| D3 | 项目识别 | 按布局特征文件识别：speeda 看 `apps/desktop/src-tauri/tauri.conf.json` + `crates/core/Cargo.toml`；fcmd 看 `crates/fcmd-core/Cargo.toml` + `pyproject.toml`；都不匹配退出 3 | 两个仓库的目录布局本身就是最稳的特征；不引入配置文件 | 加 `--project` 参数显式指定项目：多一个必填项、多一种传错的可能；读 `Cargo.toml` 的 package name：fork 改名后失效 | `release.rs` 的 `detect_profile` |
| D4 | 版本落点 | 一次调用把所有落点写成同一版本，写完复核；fcmd = workspace 版本 + 3 个 lock 包；speeda = 7 处 | 「单一版本源」（H10）要求所有声明位一致；复核把「手写改写漏一处」变成可断言的失败 | 调用仓库原有 bump 脚本：跨仓库依赖 node / make，且脚本本身不更新 fcmd 的 lock、不能预演 | `release.rs` 的 `sync_target` / `check_versions` |
| D5 | 说明草稿 | `--apply` 缺失时按 `git log <上一个 tag>..HEAD` 生成 `docs/releases/vX.Y.Z.md`：`feat` → 包含，`fix` / `perf` / `refactor` / `revert` → 这一版改了什么，`docs` / `test` / `style` / `ci` → 维护，`!` 或 `BREAKING CHANGE` → 升级说明；没有可汇总的提交时退回三段骨架。草稿带 `<!-- fcmd:release-draft` 标记，预检只提示不阻断；`--notes-refresh` 才重生成，已填写的内容不覆盖 | 一次执行不能被「说明还没写」卡住；v0.4.3 的空骨架被原样发成 Release 描述，说明需要数据源；提交信息已按 Conventional Commits 维护，git 是唯一不用二次维护的变更源 | 变更片段（每条提交多写一个文件，agent 易漏，且本仓库没有 PR 号）；让 `--apply` 停在说明处等人补写：破坏「一次授权跑完」 | `release.rs` 的 `collect_draft` / `draft_notes` / `notes_state` |
| D6 | 门禁载体 | 直接起 `cargo fmt --check` / `clippy -D warnings` / `test`，不调 `make` 与 bash | Windows 没有 Git Bash 时 `make` 不可用；CI 仍跑全量 `make check` + `wheel-smoke`，本地这层只挡住最常犯的编译与格式错误 | 复制 `make check` 的完整目标链：把 Python 治理脚本也塞进 Rust 进程，收益低、跨平台成本高 | `release.rs` 的 `run_gates` |
| D7 | speeda 的 tag / push | 一律前置条件失败（退出 3），提示先 `make push` 再 `make release` | speeda 的 tag 前置依赖 Windows OCI 制品（NSIS / 便携包），CLI 无法代劳构建与校验；顺序反了会发出一个取不到制品的 release | 让 CLI 也打 tag：跳过制品校验，等于把「发得出去」降级成「tag 打上了」 | `release.rs` 的 `tag_flow` 检查 |
| D8 | 预检失败载荷 | 新增 `FcmdError::PreconditionDetailed`：退出 3、`kind:"precondition"`，`error.details[]` 每项 `{id,level,message}` | 预检可能有 8 条，全拼进 `message` 后 agent 只能正则；复用 ADR 0015 D3 的 `details` 兼容扩展，信封顶层不变（H5 / H6） | 新增 `error.checks` 字段：多一个顶层字段就多一份兼容负担；把预检结果放 `data` 但 `ok:false`：`ok` 与退出码互相矛盾 | `crates/fcmd-core/src/error.rs` |
| D9 | 版本记忆 | 版本准备状态写入 `.git/fcmd-release`（不提交）；`--apply` 中途失败后重跑沿用同一目标版本，跑完即清除 | `--apply` 之后仓库里的「当前版本」已经是目标版本，再按 patch+1 推断会跳版 | 每次从 `Cargo.toml` 推断：中断重跑必然跳版；写进 `Cargo.toml` 注释：污染版本文件 | `release.rs` 的 `read_marker` / `write_marker` |

## 不变量

- **I1 默认只读**：不带 `--apply` 时，命令不写任何文件、不跑门禁、不改 git 状态、不联网；违反即 bug。
- **I2 一次授权**：打 tag、推送只由 `--apply` 触发；没有第二组台阶开关；`speeda` 永远不 tag / push。
- **I3 单一版本**：一次执行内所有版本落点写成同一个 `X.Y.Z`，同步后复核全部落点，任一不一致即失败。
- **I4 稳定标识**：`--json` 的 `check.id` / `step.id` / `level` / `status` 是稳定 id（`project` / `branch` / … / `planned` / `done`），中文只出现在 `message` / `detail`。
- **I5 最小暂存**：提交只 `git add --` 版本落点、发布说明与 README，禁用 `git add -A`（工作区可能还有别人的改动）。
- **I6 联网面最小**：只有 `--apply` 且项目支持 tag 时才 `git fetch` / `git push`；预演不访问远端。
- **I7 不解析 shell**：不调用 `make` / `bash` / 仓库脚本，全部用 `cargo` 与 `git` 子进程。

## 方案

### 命令面

```text
fcmd release [--root DIR] [--version X.Y.Z]
                 [--apply] [--check] [--remote NAME] [--no-gates]
```

- `--root` 默认 `.`；`--version` 默认当前版本 patch+1；`--remote` 默认优先 `cnb`，其次 `origin`，再次唯一远端。
- 入口：默认预演（只读）、`--check`（只跑预检）、`--apply`（一次顺序执行全部步骤）、`--publish`（等 Release 附件齐后发布 PyPI）。
  `--check` 不列步骤、不写文件、不联网，`stage="check"`，供 CI 定时判断「现在能不能发版」；
  与 `--apply` / `--publish` / `--dry-run` / `--ci` 互斥（用法错误退出 2）。
- `--no-gates` 跳过 fmt / clippy / test（CI 仍跑全量）；没有 `--force`：降级直接拒绝，同版本视为「接着上次跑」。
- 子命令关闭 clap 自动 `--version`（`disable_version_flag`），把该名字让给目标版本参数。

### 项目识别与版本落点

| 项目 | 识别特征 | 版本落点 |
| --- | --- | --- |
| fcmd | `crates/fcmd-core/Cargo.toml` + `pyproject.toml` | `Cargo.toml` 的 `[workspace.package].version`；`Cargo.lock` 的 `fcmd-core` / `fcmd-cli` / `fcmd-py` |
| speeda | `apps/desktop/src-tauri/tauri.conf.json` + `crates/core/Cargo.toml` | 根 `Cargo.toml`、`apps/desktop/src-tauri/Cargo.toml`、`apps/desktop/package.json`、`apps/desktop/src-tauri/tauri.conf.json`、`Cargo.lock`（`speeda-core` / `speeda-server` / `speeda-cli`）、`apps/desktop/src-tauri/Cargo.lock`（再加 `speeda-desktop`，文件缺失可跳过）、`apps/desktop/src/App.svelte`（`v旧` → `v新`） |

`pyproject.toml` 是 `dynamic = ["version"]`，不写；`version.workspace = true` 的成员 crate 不写。改写按行进行，保留原文件的 CRLF 与排版；JSON 改写后重新 parse 校验 `version` 字段；锁文件只动清单内的 `[[package]]`。

### 阶段与步骤

`stage` 取 `plan` / `check` / `publish` / `apply`，`step.status` 取 `planned` / `done` / `skipped` / `failed`。

| step | 何时执行 | 内容 |
| --- | --- | --- |
| `bump` | `--apply` | 同步全部版本落点并复核 |
| `notes` | `--apply` | 缺失时创建 `docs/releases/vX.Y.Z.md` 骨架 |
| `gates` | `--apply` | `cargo fmt --all -- --check`、`clippy -p … -D warnings`、`cargo test -p …`（speeda 为 `--workspace`） |
| `commit` | `--apply` | `git add --` 落点 + 说明 + README → `chore(release): vX.Y.Z` |
| `tag` | `--apply` | `git tag -a vX -m "release vX"`（仅 fcmd；已指向当前提交则复用） |
| `push` | `--apply` | 先 `git fetch` 判 behind / ahead 与远端同名 tag，再推分支与 tag（仅 fcmd；speeda 固定 `skipped`） |

### 预检项

| check | 级别 | 判定 |
| --- | --- | --- |
| `project` | ok / error | 识别出的项目与布局 |
| `branch` | ok / warn | `main` 为 ok，其他分支 warn |
| `worktree` | ok / warn | 有未提交改动只 warn，提示只暂存发版路径 |
| `version` | ok / error | 全部落点互相一致；目标版本不低于当前 |
| `tag` | ok / warn / error | 未占用 / 已指向当前提交（复用）/ 指向别的提交（error） |
| `notes` | ok / warn | 已填写 / 骨架或缺失（warn，`--apply` 时创建） |
| `readme` | ok / warn / error | speeda 的下载链接是否已指向新 tag；未指向只 warn；读不了 error |
| `tag-flow` | ok | fcmd：tag 触发 CI；speeda：tag 只能由 `make release` 打 |
| `remote` | ok / error | 仅 `--apply` 且支持 tag：分支落后 / 领先、远端是否已有同名 tag |
| `gates` | ok / warn | 门禁条数；`--no-gates` 时 warn |

### 输出契约

```json
{"ok":true,"tool":"release","version":"0.4.2","data":{"project":"fcmd","root":".","stage":"plan","version":{"from":"0.4.2","to":"0.4.3","tag":"v0.4.3"},"checks":[{"id":"project","level":"ok","message":"fcmd：Cargo workspace + maturin wheel"}],"steps":[{"id":"bump","status":"planned","detail":"Cargo.toml、Cargo.lock"}],"files":[],"next":["fcmd release --apply"]}}
```

预检失败：`ok:false`、`error.kind="precondition"`（退出 3）、`error.details[]` 每项 `{"id":"version","level":"error","message":"…"}`，`id` 稳定、`message` 可变。`--check` 只把 `stage` 换成 `check`，`steps` / `next` 为空数组，`checks[]` 与预演同源。

### 兼容与迁移

- 只新增一个顶层命令，不改任何现有命令的行为与退出码；`release` 登记为开发分类（`category:"dev"`）。未发布的 `fcmd dev` 命令组（含 `dev adr` 转发）随本轮一并删除，不留兼容别名。
- `scripts/bump_version.py` 已由独立的 `fcmd bump` 取代：`bump` 复用本命令的仓库画像与版本落点，但不跑门禁、不提交、不打 tag。
- 老仓库没有 `docs/releases/` 时由 `--apply` 创建目录；说明正文仍需人写。

### 边界与例外

- `--root` 不是 git 仓库：预检直接退出 3（发版要提交、打 tag）。
- `--version` 低于当前版本：退出 4；相同版本视为「接着上次跑」，允许继续。
- `--apply` 前分支落后远端：退出 3，提示先拉取；远端已有同名 tag：退出 3，不覆盖。
- 门禁失败：退出 1，`steps[].status` 标 `failed`，已同步的版本保留（`--apply` 的副作用不回滚，重跑幂等）。

## 测试清单

- 单元（`crates/fcmd-cli/src/tools/repo/release/mod.rs`）：版本解析与比较、CRLF 改写、`version.workspace = true` 不被误改、JSON 改写后 parse、锁文件只改指定 crate、骨架标记判定、fcmd / speeda 识别、同步后一致性复核。
- 单元（`crates/fcmd-core/src/error.rs`）：`PreconditionDetailed` 的 `kind` 与 `details` 映射。
- CLI E2E（`crates/fcmd-cli/tests/cli_e2e/main.rs`）：预演 `stage=plan` 且 `tag` 检查 ok；`--apply` 一次跑完 bump / notes / commit / tag / push 并把 tag 推到本地裸远端；`--check` 的 `stage=check` / 空 `steps` / 空 `next`、与 `--apply` 互斥退 2、预检失败退 3 并把 `version` 放进 `error.details`；未知项目退 3；speeda 布局 7 处同步、只提交不打 tag、README 不被改写；默认远端优先 `cnb`。
- 手动：`cargo run --quiet -p fcmd-cli -- release` 在 fcmd 与 `--root F:\Dev\speeda` 上各跑一遍（文本 + `--json`），均为退出 0 的只读预演。
- L3：`make wheel-smoke` 后以 `uvx fcmd release` 复跑预演。

## 分期

| 期 | 内容 | 风险 |
| --- | --- | --- |
| **P0** | 子命令 + 预检 + 两态执行（预演 / `--apply` 一次跑完）+ fcmd / speeda 落点 + 门禁 + E2E | 低 |
| **P1** | 版本落点抽成独立 `fcmd bump`；fcmd 删除 `scripts/bump_version.py` | 中 |
| **P2** | `fcmd release --check` 只跑预检（供 CI 定时检查「是否可以发版」） | 低 |

## 后果

- **正向**：发版步骤从两份仓库脚本变成一条可预演命令；版本落点与执行顺序只有一份实现；agent 能拿到 `checks[]` / `steps[]` 直接汇报「现在能不能发、下一步做什么」；Windows 无 bash 也能用。
- **负向**：CLI 多承担一份「仓库布局知识」（fcmd / speeda 的落点清单会随仓库演进而过期）；`--apply` 把提交、tag、推送压在同一个开关上，误用代价高。
- **风险与缓解**：落点清单过期 → E2E 用 fixture 断言 7 处，仓库布局一变测试就红；误触不可逆动作 → 默认预演不写不推，`--apply` 是唯一执行入口且生成的是普通可撤销提交（推送前可见）；`.git/fcmd-release` 残留 → 执行完即删，中断时供重跑续版。

补充（2026-12-15）：`--publish` 的目标版本改成「版本文件里的当前版本」，不再按下一个 patch 推算。
原来 `--apply` 成功会删掉 `.git/fcmd-release`，随后单独跑 `release --publish` 就去找 `v<current+1>`——
一个还不存在的 tag，只能靠手写 `--version` 绕过（0.5.3 就这么卡住过一次）。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
| --- | --- | --- | --- | --- |
| P0 | 已落地 | `crates/fcmd-cli/src/tools/repo/release/mod.rs` | `crates/fcmd-cli/tests/cli_e2e/main.rs` | `98cf737` |
| P1 | 已落地 | `crates/fcmd-cli/src/tools/repo/bump.rs`、`crates/fcmd-cli/src/tools/repo/release/mod.rs` | `crates/fcmd-cli/tests/cli_e2e/main.rs` | `7081df9` |
| P2 | 已落地 | `crates/fcmd-cli/src/tools/repo/release/mod.rs` | `crates/fcmd-cli/tests/cli_e2e/main.rs` | `9092b55` |

## 交接（会话结束更新）

- 当前阶段：P0 已落地（`98cf737`，顶层 `fcmd release` 两态版本）；P1 已落地（`7081df9`，`fcmd bump`，删除 `scripts/bump_version.py`）；P2 已落地（`9092b55`，`fcmd release --check`）。三期已全部收口。
- 已完成：`release` 子命令、预检 9 项、默认预演 + `--apply` 一次跑完、fcmd / speeda 版本落点同步、说明草稿（按 Conventional Commits 汇总，草稿标记 + `--notes-refresh`）、cargo 门禁、最小暂存提交、fcmd tag / push 与 speeda 只到提交、`.git/fcmd-release` 版本记忆、默认远端推断（`cnb` > `origin` > 唯一远端）、`FcmdError::PreconditionDetailed`、`--check` 只读预检（`stage="check"`、无步骤、无下一步、与执行类开关互斥）、CLI E2E 覆盖完整执行链。
- 下一步：无：三期已全部落地，后续变更另立 ADR。
- 已知坑：`release` 必须 `disable_version_flag`，否则 clap 自动 `--version` 与目标版本参数撞名（`command_tree_is_valid` 会 panic）；`--apply` 中断后当前版本已等于目标版本，重跑要靠 `.git/fcmd-release` 才不跳版（成功结束会删掉它）；speeda 的 `apps/desktop/src-tauri/Cargo.lock` 可能不存在，缺失要跳过而不是报错；草稿把提交信息当数据源，非约定式提交会原样落到「其他改动」，浅克隆会在文首标注历史可能不全。