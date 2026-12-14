# ADR 0016: 发版下沉到 CLI：`fcmd dev release`

Status: Implemented
Date: 2026-12-15
Related: `crates/fcmd-cli/src/tools/dev/release.rs`、`crates/fcmd-cli/src/tools/dev.rs`、`crates/fcmd-core/src/error.rs`、`crates/fcmd-cli/src/registry.rs`、[S0001](../specs/0001-cli-contract.md)、[ADR 0015](0015-adr-command-and-check.md)、[docs/releasing.md](../releasing.md)

## 背景

fcmd 与 speeda 的发版都是一串手工步骤，两套流程各写各的：

- fcmd：`scripts/bump_version.py` 只改 `Cargo.toml` 的 `[workspace.package].version`，不更新 `Cargo.lock`；说明文档手写；随后按 `docs/releasing.md` 跑 `make check` / `wheel-smoke` / `installer-smoke`、手工 commit、`git tag`、`git push origin main --tags`。
- speeda：`scripts/bump-version.mjs` 改 7 处（两个 `Cargo.toml`、两个 `Cargo.lock`、`package.json`、`tauri.conf.json`、`App.svelte` 的 `v0.1.x` 文案），再 `make push`，最后 `make release`（`scripts/release.ps1`：预检 → 构建 NSIS / 便携包 → 推 OCI → oras 校验 → tag → push）。

问题不在「脚本写不出来」，而在三处漂移与两处不可预演：

- **版本落点靠人记**：fcmd 的 bump 脚本与 speeda 的 7 处清单是两份知识；fcmd 的 lock 不在脚本里，漏更就靠 `cargo` 下次自行改写。
- **顺序靠人记**：speeda 必须先有 OCI 制品再打 tag（tag 触发流水线去取制品），fcmd 反过来是 tag 触发 CI 构建；两条流程的「先做什么」完全相反，写错就是一次空跑或一次坏发布。
- **agent 无法结构化问「现在能不能发」**：只能读 `docs/releasing.md` 再逐条猜，且 `make` 在 Windows 上没有 Git Bash 就跑不起来。
- **不可逆动作混在同一条命令里**：`git push --tags` 与「改版本号」之间没有台阶，想先看看会改什么只能靠人肉 diff。

`fcmd` 已经是「一个入口、一套退出码、每个工具都有 `--json`」的工具集（H5 / H6），`dev` 命名空间也已经承载 `dev adr`。把发版流程放进 CLI，是把它从「两个仓库各自的脚本」变成「一个可预演、可分级执行、可被 agent 消费的工具」的自然位置。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
| --- | --- | --- | --- | --- | --- |
| D1 | 命令形态 | `fcmd dev release` **子命令** | 用户明确要求子命令而非开关；子命令在 `fcmd dev --help` 里可发现、可单独 `--help`、不与全局 `--release` 语义混淆 | `fcmd dev --release` 开关：与 `dev` 的子命令结构并列后语义含糊，且帮助里看不出它还有 6 个参数（用户已否决）；顶层 `fcmd release`：发版只对「仓库」有意义，放顶层会让 `tools` 索引多一个非通用工具 | `crates/fcmd-cli/src/tools/dev.rs` |
| D2 | 执行台阶 | 默认只读预演；`--apply` → `--commit` → `--tag` → `--push` 逐级显式，后一级隐含前一级 | 改版本、提交、打 tag、推送的不可逆性依次上升；默认零副作用才能让 agent 先报告再执行 | 一个 `--yes` 跑完全程：把「看一眼」与「推上去」压成同一次确认，违背 §6.1「发布动作要当轮授权」 | `crates/fcmd-cli/src/tools/dev/release.rs` |
| D3 | 项目识别 | 按布局特征文件识别：speeda 看 `apps/desktop/src-tauri/tauri.conf.json` + `crates/core/Cargo.toml`；fcmd 看 `crates/fcmd-core/Cargo.toml` + `pyproject.toml`；都不匹配退出 3 | 两个仓库的目录布局本身就是最稳的特征；不引入配置文件 | 加 `--project` 参数显式指定项目：多一个必填项、多一种传错的可能；读 `Cargo.toml` 的 package name：fork 改名后失效 | `release.rs` 的 `detect_profile` |
| D4 | 版本落点 | 一次调用把所有落点写成同一版本，写完复核；fcmd = workspace 版本 + 3 个 lock 包；speeda = 7 处 | 「单一版本源」（H10）要求所有声明位一致；复核把「手写改写漏一处」变成可断言的失败 | 调用仓库原有 bump 脚本：跨仓库依赖 node / make，且脚本本身不更新 fcmd 的 lock、不能预演 | `release.rs` 的 `sync_target` / `check_versions` |
| D5 | 说明骨架 | `--apply` 创建 `docs/releases/vX.Y.Z.md` 三段骨架并留 `<!-- fcmd:release-skeleton` 标记；`--tag` 时标记还在即阻断（`--force` 可越过） | 把「说明还没写」从人的记忆变成机器可判定的前置条件 | 只检查文件存在：空文件照样能过；不生成骨架：每个仓库的段落标题继续各自漂移 | `release.rs` 的 `skeleton` / `notes_state` |
| D6 | 门禁载体 | 直接起 `cargo fmt --check` / `clippy -D warnings` / `test`，不调 `make` 与 bash | Windows 没有 Git Bash 时 `make` 不可用；CI 仍跑全量 `make check` + `wheel-smoke`，本地这层只挡住最常犯的编译与格式错误 | 复制 `make check` 的完整目标链：把 Python 治理脚本也塞进 Rust 进程，收益低、跨平台成本高 | `release.rs` 的 `run_gates` |
| D7 | speeda 的 tag / push | 一律前置条件失败（退出 3），提示先 `make push` 再 `make release` | speeda 的 tag 前置依赖 Windows OCI 制品（NSIS / 便携包），CLI 无法代劳构建与校验；顺序反了会发出一个取不到制品的 release | 让 CLI 也打 tag：跳过制品校验，等于把「发得出去」降级成「tag 打上了」 | `release.rs` 的 `tag_flow` 检查 |
| D8 | 预检失败载荷 | 新增 `FcmdError::PreconditionDetailed`：退出 3、`kind:"precondition"`，`error.details[]` 每项 `{id,level,message}` | 预检可能有 8 条，全拼进 `message` 后 agent 只能正则；复用 ADR 0015 D3 的 `details` 兼容扩展，信封顶层不变（H5 / H6） | 新增 `error.checks` 字段：多一个顶层字段就多一份兼容负担；把预检结果放 `data` 但 `ok:false`：`ok` 与退出码互相矛盾 | `crates/fcmd-core/src/error.rs` |
| D9 | 版本记忆 | 版本准备状态写入 `.git/fcmd-release`（不提交）；`--apply` 之后的 `--commit` / `--tag` 沿用同一目标版本，push 成功或显式换版本时覆盖 | `--apply` 之后仓库里的「当前版本」已经是目标版本，再按 patch+1 推断会跳版 | 每次从 `Cargo.toml` 推断：多步执行必然跳版；写进 `Cargo.toml` 注释：污染版本文件 | `release.rs` 的 `read_marker` / `write_marker` |

## 不变量

- **I1 默认只读**：不带 `--apply` / `--commit` / `--tag` / `--push` 时，命令不写任何文件、不跑门禁、不改 git 状态；违反即 bug。
- **I2 不可逆动作分离**：打 tag、推送只能由 `--tag` / `--push` 触发；`speeda` 的这两个开关永远退出 3。
- **I3 单一版本**：一次执行内所有版本落点写成同一个 `X.Y.Z`，同步后复核全部落点，任一不一致即失败。
- **I4 稳定标识**：`--json` 的 `check.id` / `step.id` / `level` / `status` 是稳定 id（`project` / `branch` / … / `planned` / `done`），中文只出现在 `message` / `detail`。
- **I5 最小暂存**：`--commit` 只 `git add --` 版本落点、发布说明与 README，禁用 `git add -A`（工作区可能还有别人的改动）。
- **I6 不联网**：除 `git fetch` / `git push`（仅 `--push`）外不触网；预演不访问远端。
- **I7 不解析 shell**：不调用 `make` / `bash` / 仓库脚本，全部用 `cargo` 与 `git` 子进程。

## 方案

### 命令面

```text
fcmd dev release [--root DIR] [--version X.Y.Z]
                 [--apply] [--commit] [--tag] [--push]
                 [--remote NAME] [--no-gates] [--force]
```

- `--root` 默认 `.`；`--version` 默认当前版本 patch+1；`--remote` 默认优先 `cnb`，其次 `origin`，再次唯一远端。
- `--commit` 隐含 `--apply`，`--tag` 隐含 `--commit`，`--push` 隐含 `--tag`。
- `--no-gates` 跳过 fmt / clippy / test（CI 仍跑全量）；`--force` 允许同版本 / 降级、非 `main` 分支、未填写的骨架。
- 子命令关闭 clap 自动 `--version`（`disable_version_flag`），把该名字让给目标版本参数。

### 项目识别与版本落点

| 项目 | 识别特征 | 版本落点 |
| --- | --- | --- |
| fcmd | `crates/fcmd-core/Cargo.toml` + `pyproject.toml` | `Cargo.toml` 的 `[workspace.package].version`；`Cargo.lock` 的 `fcmd-core` / `fcmd-cli` / `fcmd-py` |
| speeda | `apps/desktop/src-tauri/tauri.conf.json` + `crates/core/Cargo.toml` | 根 `Cargo.toml`、`apps/desktop/src-tauri/Cargo.toml`、`apps/desktop/package.json`、`apps/desktop/src-tauri/tauri.conf.json`、`Cargo.lock`（`speeda-core` / `speeda-server` / `speeda-cli`）、`apps/desktop/src-tauri/Cargo.lock`（再加 `speeda-desktop`，文件缺失可跳过）、`apps/desktop/src/App.svelte`（`v旧` → `v新`） |

`pyproject.toml` 是 `dynamic = ["version"]`，不写；`version.workspace = true` 的成员 crate 不写。改写按行进行，保留原文件的 CRLF 与排版；JSON 改写后重新 parse 校验 `version` 字段；锁文件只动清单内的 `[[package]]`。

### 阶段与步骤

`stage` 取 `plan` / `apply` / `commit` / `tag` / `push`，`step.status` 取 `planned` / `done` / `skipped` / `failed`。

| step | 何时执行 | 内容 |
| --- | --- | --- |
| `bump` | `--apply` | 同步全部版本落点并复核 |
| `notes` | `--apply` | 缺失时创建 `docs/releases/vX.Y.Z.md` 骨架 |
| `gates` | `--commit` | `cargo fmt --all -- --check`、`clippy -p … -D warnings`、`cargo test -p …`（speeda 为 `--workspace`） |
| `commit` | `--commit` | `git add --` 落点 + 说明 + README → `chore(release): vX.Y.Z` |
| `tag` | `--tag` | `git tag -a vX -m "release vX"`（仅 fcmd） |
| `push` | `--push` | 先 `git fetch` 判 behind / ahead 与远端同名 tag，再推分支与 tag（仅 fcmd） |

### 预检项

| check | 级别 | 判定 |
| --- | --- | --- |
| `project` | ok / error | 识别出的项目与布局 |
| `branch` | ok / warn / error | `main` 为 ok，其他分支 warn，`--tag` 起要求 `main`（`--force` 可越过） |
| `worktree` | ok / warn | 有未提交改动只 warn，提示只暂存发版路径 |
| `version` | ok / error | 全部落点互相一致；目标版本高于当前（同版本 / 降级需 `--force`） |
| `tag` | ok / error | 本地是否已有同名 tag |
| `notes` | ok / warn / error | 已填写 / 骨架 / 缺失；`--tag` 起缺文件或仍是骨架即 error |
| `readme` | ok / warn / error | speeda 的下载链接是否已指向新 tag；`--commit` 起为 error |
| `tag-flow` | ok / error | fcmd：tag 触发 CI；speeda：tag 只能由 `make release` 打 |
| `remote` | ok / warn / error | 仅 `--push`：分支落后 / 领先、远端是否已有同名 tag |
| `gates` | ok / warn | 门禁条数；`--no-gates` 时 warn |

### 输出契约

```json
{"ok":true,"tool":"release","version":"0.4.2","data":{"project":"fcmd","root":".","stage":"plan","version":{"from":"0.4.2","to":"0.4.3","tag":"v0.4.3"},"checks":[{"id":"project","level":"ok","message":"fcmd：Cargo workspace + maturin wheel"}],"steps":[{"id":"bump","status":"planned","detail":"Cargo.toml、Cargo.lock"}],"files":[],"next":["fcmd dev release --apply"]}}
```

预检失败：`ok:false`、`error.kind="precondition"`（退出 3）、`error.details[]` 每项 `{"id":"version","level":"error","message":"…"}`，`id` 稳定、`message` 可变。

### 兼容与迁移

- 只新增命令，不改任何现有命令的行为与退出码；`dev` 分类由「内置」改为「开发」，`fcmd tools` 里 `dev` 的 `category` 随之变成 `dev`。
- `scripts/bump_version.py` 与 speeda 的 `scripts/bump-version.mjs` 本轮保留：前者不更新 lock，后者跨仓库且有 node 依赖；切换（让脚本转调 `fcmd dev release --apply`）留到 P1，避免同轮改两个仓库。
- 老仓库没有 `docs/releases/` 时由 `--apply` 创建目录；说明正文仍需人写。

### 边界与例外

- `--root` 不是 git 仓库：`branch` / `worktree` 只 warn，`--commit` 起失败。
- `--version` 与当前版本相同或更低：需 `--force`，否则退出 4（数据错误）。
- `--push` 前分支落后远端：退出 3，提示先拉取；远端已有同名 tag：退出 3，不覆盖。
- 门禁失败：退出 1，`steps[].status` 标 `failed`，已同步的版本保留（`--apply` 的副作用不回滚，重跑幂等）。

## 测试清单

- 单元（`crates/fcmd-cli/src/tools/dev/release.rs`）：版本解析与比较、CRLF 改写、`version.workspace = true` 不被误改、JSON 改写后 parse、锁文件只改指定 crate、骨架标记判定、fcmd / speeda 识别、同步后一致性复核。
- 单元（`crates/fcmd-core/src/error.rs`）：`PreconditionDetailed` 的 `kind` 与 `details` 映射。
- CLI E2E（`crates/fcmd-cli/tests/cli_e2e.rs`）：预演 `stage=plan` 且 `tag` 检查 ok；`--apply` 后版本与骨架落盘；再次 `--apply` 沿用标记里的版本；未知项目退 3；speeda 布局 7 处同步且 README 不被改写；speeda `--tag` 退 3 并报 `tag-flow`。
- 手动：`cargo run --quiet -p fcmd-cli -- dev release` 在 fcmd 与 `--root F:\Dev\speeda` 上各跑一遍（文本 + `--json`），均为退出 0 的只读预演。
- L3：`make wheel-smoke` 后以 `uvx fcmd dev release` 复跑预演。

## 分期

| 期 | 内容 | 风险 |
| --- | --- | --- |
| **P0** | 子命令 + 两级预检 + 4 级台阶 + fcmd / speeda 落点 + 门禁 + E2E | 低 |
| **P1** | 两个仓库的 bump 脚本改为转调 `fcmd dev release --apply`，删除重复的落点清单 | 中 |
| **P2** | `fcmd dev release --check` 只跑预检（供 CI 定时检查「是否可以发版」），本轮不做 | 低 |

## 后果

- **正向**：发版步骤从两份仓库脚本变成一条可预演命令；版本落点与执行顺序只有一份实现；agent 能拿到 `checks[]` / `steps[]` 直接汇报「现在能不能发、下一步做什么」；Windows 无 bash 也能用。
- **负向**：CLI 多承担一份「仓库布局知识」（fcmd / speeda 的落点清单会随仓库演进而过期）；预检的 `main` / `README` 约束偏严，需要 `--force` 的场景要靠文档说明。
- **风险与缓解**：落点清单过期 → E2E 用 fixture 断言 7 处，仓库布局一变测试就红；误触不可逆动作 → 默认预演 + 四级显式开关 + speeda 直接拒绝 tag；`.git/fcmd-release` 残留 → push 成功即删，`--force` 或换版本时覆盖。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
| --- | --- | --- | --- | --- |
| P0 | 已落地 | `crates/fcmd-cli/src/tools/dev/release.rs` | `crates/fcmd-cli/tests/cli_e2e.rs` | `229cc06` |
| P1 | 未开始 | `scripts/bump_version.py`、`F:\Dev\speeda` 的 `scripts/bump-version.mjs` | — | — |
| P2 | 未开始 | `crates/fcmd-cli/src/tools/dev/release.rs` | `crates/fcmd-cli/tests/cli_e2e.rs` | — |

## 交接（会话结束更新）

- 当前阶段：P0 已落地（`229cc06`）；P1（两个仓库的 bump 脚本转调本命令）与 P2（`--check`）未开始。
- 已完成：`dev release` 子命令、预检 9 项、4 级执行台阶、fcmd / speeda 版本落点同步、说明骨架与标记、cargo 门禁、最小暂存提交、fcmd tag / push 与 speeda 拒绝口径、`.git/fcmd-release` 版本记忆、默认远端推断（`cnb` > `origin` > 唯一远端）、`FcmdError::PreconditionDetailed`、7 个 CLI E2E 用例。
- 下一步：P1 把两个仓库的 bump 脚本改为转调本命令；P2 的 `--check` 视 CI 需求再排。
- 已知坑：`dev release` 必须 `disable_version_flag`，否则 clap 自动 `--version` 与目标版本参数撞名（`command_tree_is_valid` 会 panic）；`--apply` 后当前版本已等于目标版本，重跑必须靠 `.git/fcmd-release` 才能不跳版；speeda 的 `apps/desktop/src-tauri/Cargo.lock` 可能不存在，缺失要跳过而不是报错。