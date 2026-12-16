# ADR 0015: ADR 机制下沉到 CLI：`fcmd adr` 与 `fcmd adr check`

Status: Implemented
Date: 2026-12-14
Related: `crates/fcmd-cli/src/tools/repo/adr/mod.rs`、`crates/fcmd-cli/src/registry.rs`、`crates/fcmd-core/src/output.rs`、`scripts/make.sh`、`scripts/ci/governance.sh`、`.cnb.yml`、[S0001](../specs/0001-cli-contract.md)、[ADR 0012](0012-cli-output-contract.md)、[docs/adr/README.md](README.md)

## 背景

ADR 机制目前在每个仓库里各有一份实现：speeda 是 `scripts/adr-status.mjs` + `scripts/check-adr.mjs`（Node），fcmd 搬成了 `scripts/adr_status.py` + `scripts/check_adr.py`（Python，由 `scripts/make.sh:236`、`scripts/ci/governance.sh:25` 调用）。这带来三个问题：

- **复用要先拷脚本**：任何新仓库想启用 ADR 校验，得把两个脚本、make 目标、CI 片段一起复制；规则一改就是 N 份分叉。
- **口径已经漂了一次**：speeda 的 `check-adr.mjs` 校验文件名编号、编号唯一、标题编号一致，fcmd 的 `check_adr.py` 没有这三条。
- **agent 拿不到结构化结论**：脚本只输出文本，agent 想知道「哪份 ADR、哪一期、哪条规则」只能正则抓日志；Windows 上还要经过 Git Bash。

fcmd 已经是「一个入口、一套退出码、每个工具都有 `--json`」的工具集（H5 / H6），并且刚建立命令分类（`Category::Dev`）。把 ADR 规则放进 CLI，是把一次性脚本变成可复用工具的自然位置。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
| --- | --- | --- | --- | --- | --- |
| D1 | 规则载体 | 唯一实现放进 `fcmd adr`（Rust），仓库内不再保留 ADR 脚本 | 一套实现可跨项目复用；不依赖解释器；`--json` 天然可用（H5） | 保留 Python 脚本 + 另做 CLI：两套规则必然漂移；只做视图不做校验：其他项目仍要拷脚本 | `crates/fcmd-cli/src/tools/repo/adr/mod.rs` |
| D2 | 命令面 | `fcmd adr` 是视图，`fcmd adr check` 是门禁，二者共用 `--root` / `--dir` | 视图永远成功、校验可失败，两种退出语义分开；子命令比开关好读 | 单命令加 `--check`：一个命令两种成败口径；`adr status` 子命令：默认动作多一层没收益 | `crates/fcmd-cli/src/lib.rs`、`crates/fcmd-cli/src/tools/repo/adr/mod.rs` |
| D3 | 失败载荷 | 校验不通过返回 `ok:false`、`kind:"data"`（退出 4），`error` 增可选 `details[]`（`level` / `rule` / `file` / `phase` / `message`） | `ok` 仍是唯一成败判据；明细可被 agent 直接消费；顶层信封字段不变（H5） | 明细拼进 `message`：不可解析；`problems` 放 `data` 但退出 4：`ok` 与退出码互相矛盾；新增退出码 5：改 ABI 收益为零（H6） | `crates/fcmd-core/src/output.rs`、S0001 |
| D4 | 规则口径 | 合并 speeda 九项与 fcmd 八项，补文件名 / 编号 / 标题一致性；「已落地」要求落点存在且提交非空；不调 git | 两版取并集才叫同一套规则；不依赖 git 才能在任意快照与浅克隆里跑 | `git cat-file` 校验 sha：引入外部进程、浅克隆下会误判 | `crates/fcmd-cli/src/tools/repo/adr/mod.rs` |
| D5 | 仓库自举 | `make adr` / `make adr-check` 改调 `cargo run`，删除两个脚本，ADR 移出 pre-commit，CI 新增独立 `ci-adr` 流水线 | docs-only 提交必须保持秒级；钩子必须在几秒内；ADR 校验需要 Rust 工具链 | 治理阶段换 rust 镜像：docs-only 从秒级变分钟级；保留 Python 作对照真源：等于两套实现 | `scripts/make.sh`、`scripts/ci/governance.sh`、`.cnb.yml` |
| D6 | 兼容 | `error.details` 按兼容扩展处理，随下次发版升 minor；顶层字段与 `kind` 语义不变 | 老消费方忽略未知字段即可；不构成破坏性变更 | 升 major：没有破坏面，纯噪音 | S0001 |

## 不变量

- **I1 单一真源**：ADR 规则的唯一实现是 `fcmd adr check`；仓库内不得再出现第二份 ADR 校验脚本或第二套规则副本。
- **I2 判据不变**：`ok` 仍是唯一成败判据；失败必须是 `ok:false` 且 `error.kind` 与退出码一一对应（H5 / H6）。
- **I3 视图只读**：不带子命令的 `fcmd adr` 不写任何文件，不因格式问题失败（目录不存在退 3）；格式判定只属于 `adr check`；写入只发生在 `adr init` / `adr new`。
- **I4 无外部依赖**：命令只读目标仓库的 `docs/adr/*.md` 与文件系统，不调 git、不联网、不跑构建脚本。
- **I5 稳定标识**：`--json` 的 `rule` 与 `state` 是稳定 id（`landed` / `dropped` / `in_progress` / `not_started`），中文只出现在文本输出。

## 方案

### 命令面

```text
fcmd adr        [--root DIR] [--dir DIR] [--all]
fcmd adr check  [--root DIR] [--dir DIR]
```

- `--root` 默认 `.`，`--dir` 默认 `<root>/docs/adr`；代码落点相对 `--root` 解析，`\` 归一成 `/`。
- 视图：默认只列未落地的期（进行中排在未开始前，落点截断 72 字符）；`--all` 追加已收口的 ADR；目录不存在退 3；单份格式坏只跳过并提示跑 `check`。
- 校验：有问题退 4（`kind:"data"`），只有警告退 0；文本模式明细走 stderr、摘要走 stdout，`--quiet` 下明细仍然可见。
- 分类：登记为 `Category::Dev`，`fcmd tools` 按名称排序后 `adr` 排在「开发」组首位。

### 校验规则

| rule | 判定 | 级别 |
| --- | --- | --- |
| `file-name` | 文件名不是 `NNNN-<topic>.md` | error |
| `number-duplicate` | 两份 ADR 用了同一编号 | error |
| `title-number-mismatch` | 标题 `# ADR NNNN:` 与文件名编号不一致 | error |
| `status-missing` / `status-invalid` / `status-retired` | 缺 `Status:` / 值不在三值内 / 用了 `Superseded`、`Deprecated` | error |
| `landing-missing` / `landing-header` / `landing-empty` | 缺「## 落地状态」/ 表头不是五列 / 表里没有期 | error |
| `state-invalid` | 期状态不在 未开始 / 进行中 / 已落地 / 未采用 | error |
| `code-path-absent` / `code-path-missing` | 已落地但落点里没有可校验路径 / 路径不存在 | error |
| `commit-empty` | 已落地但提交列是空、`-` 或 `—` | error |
| `implemented-in-progress` | `Status=Implemented` 但仍有「进行中」 | error |
| `handover-missing` / `handover-field` | 缺「## 交接」/ 缺「当前阶段」或「下一步」 | error |
| `accepted-all-landed` | 全部期已收口但 Status 仍是 `Accepted` | warn |
| `proposed-has-landed` | `Status=Proposed` 但已有「已落地」 | warn |

### 输出契约

视图（`--json`，始终全量，`--all` 只影响文本）：

```json
{"ok":true,"tool":"adr","version":"0.5.0","data":{"adr_dir":"docs/adr","summary":{"adrs":13,"phases":31,"landed":24,"dropped":2,"in_progress":1,"not_started":4},"adrs":[{"file":"0011-release-only-on-cnb.md","number":"0011","title":"发版只走 CNB…","status":"Accepted","counts":{"landed":3,"dropped":0,"in_progress":1,"not_started":0},"phases":[{"id":"P1","state":"in_progress","code":"crates/fcmd-py、scripts/ci/*","test":"—","commit":"—"}]}],"skipped":[]}}
```

校验通过：

```json
{"ok":true,"tool":"adr","version":"0.5.0","data":{"checked":{"adrs":13,"phases":31},"problems":[],"warnings":[{"level":"warn","rule":"accepted-all-landed","file":"docs/adr/0011-release-only-on-cnb.md","message":"全部期已收口，Status 仍是 Accepted"}]}}
```

校验失败：

```json
{"ok":false,"tool":"adr","version":"0.5.0","error":{"kind":"data","message":"ADR 校验未通过：2 份 / 3 处","details":[{"level":"error","rule":"code-path-missing","file":"docs/adr/0011-release-only-on-cnb.md","phase":"P1","message":"代码落点不存在 crates/x.rs"}]}}
```

`details` 是 `error` 的可选扩展字段：顶层信封仍是 `ok` / `tool` / `version` / `error`（H5），`kind` 与退出码不变（H6）；S0001 同轮补字段表并升 minor。

### 起草：`adr init` 与 `adr new`

```text
fcmd adr init [--root DIR] [--dir DIR] [--force]
fcmd adr new <slug> [--root DIR] [--dir DIR] [--title TEXT] [--date YYYY-MM-DD]
```

- `init`：建目录，写入 `TEMPLATE.md`（模板）与 `README.md`（口径）；已存在则保留，`--force` 才覆盖，重复跑幂等；`data` 为 `{"adr_dir":…,"created":[…],"kept":[…]}`。
- `new`：取现有最大编号 +1（从 `0001` 起，跳过 `README.md` / `TEMPLATE.md` 与不合规文件名），按模板落 `NNNN-<slug>.md`；标题缺省把 slug 的短横线换成空格；`Date` 只在给了合法 `--date` 时写，不给就不写这一行（标准库拿不到本地时区，不猜）。
- 模板优先取 `<dir>/TEMPLATE.md`（为空则回退内置模板），其他仓库可以只改模板不改规则。
- `slug` 只允许小写字母、数字与单个短横线且不超过 60 字符，非法退 4；目录不存在、目标文件已存在退 3。`data` 为 `{"adr_dir":…,"file":…,"number":…,"title":…,"date":…}`，无 `date` 时省略。
- 生成的草稿要能直接过 `adr check`：模板的落地表用 `| P0 | 未开始 | … |` 这类合法状态行，避免「新建即报错」。

### 仓库自举

| 位置 | 改法 |
| --- | --- |
| `scripts/make.sh` | `cmd_adr` / `cmd_adr_check` 改为 `cargo run --quiet -p fcmd-cli -- adr` 与 `-- adr check`；help 注明首次会编译 |
| `scripts/adr_status.py`、`scripts/check_adr.py` | 删除；前者唯一调用点是 `cmd_adr`，后者唯一调用点是 `scripts/ci/governance.sh` |
| `scripts/ci/governance.sh` | 去掉 ADR 一行，只保留台账 + 文档（纯 Python，秒级不变） |
| `scripts/hooks/pre-commit` | 行为不变（仍走 governance），注释删掉 ADR 字样，并写明「ADR 校验由 `make check-fast` 与 CI 负责」 |
| `.cnb.yml` | 新增 `ci-adr` 流水线：rust 镜像 + `target` 缓存 + 2 核，`ifModify` 覆盖 `docs/adr/**` 与 `crates/**`，单 stage 跑 `cargo run --quiet -p fcmd-cli -- adr check` |
| `crates/fcmd-cli/tests/adr_repo.rs` | 新增：对本仓库 `docs/adr` 跑一遍校验，表一坏单测就红 |
| `docs/specs/0001-cli-contract.md` | 命令树加 `adr` 行、补 `### adr` 的 `data` 与 `error.details`、更新核对日期 |
| `README.md`、`docs/development.md`、`docs/adr/README.md` | 工具表、命令说明、视图与校验分工 |

### 兼容与迁移

- 其他仓库：装 `fcmd` ≥ 0.5.0 后直接 `uvx fcmd adr check`，不需要脚本；ADR 文档口径（`## 落地状态` 五列 + `## 交接`）不变。
- 规则随 fcmd 版本走：CI 里应固定 fcmd 版本，避免同一提交在不同机器上得到不同结论。
- 本仓库：脚本删除与 make 切换在同一轮完成，中间不留「脚本 + CLI」并存的提交。
- Windows：不依赖 Git Bash 与 `make`，`fcmd adr` 在 PowerShell 直接可用。

### 边界与例外

- `--dir` 不存在：视图与校验都退 3，不静默当成「没有 ADR」。
- 单元格内不支持转义管道 `\|`：按列切分，文档约定不写。
- 落点含多个路径时全部校验；一个都解析不出判 `code-path-absent`。
- 容忍 UTF-8 BOM 与 CRLF；文件按 UTF-8 读取，坏编码判 `data` 错误。

## 测试清单

- 单元（`crates/fcmd-cli/src/tools/repo/adr/mod.rs`）：章节切分、表格解析、编号 / 标题一致性、状态机、路径提取与归一、BOM / CRLF、空表、缺表头；起草侧的 slug / 日期形状、编号分配、模板渲染（含无 `Date` 行）、模板与 `docs/adr/TEMPLATE.md` 逐字对齐。
- CLI E2E（`crates/fcmd-cli/tests/cli_e2e/main.rs`）：`fcmd adr --json` 的 `summary` 与稳定 id；`adr check` 通过 0 / 失败 4 且 `details[].rule` 正确；`--dir` 不存在退 3；`--json` 输出不含 ANSI；`adr init` 幂等、`adr new` 编号递增、新草稿能过 `check`、非法 slug 退 4。
- 仓库自检（`crates/fcmd-cli/tests/adr_repo.rs`）：本仓库 `docs/adr` 校验通过。
- L3（发版前手动）：`make wheel-smoke` 后 `uvx fcmd adr check`。
- 手动：Windows PowerShell（无 bash）跑通视图、校验与起草。

## 分期

| 期 | 内容 | 风险 |
| --- | --- | --- |
| **P0** | Rust 实现视图 + 校验 + 全部规则；单测 / E2E / 自检；删除脚本；make 与文档规格同轮更新 | 低 |
| **P1** | CI：新增 `ci-adr` 流水线（流水线改动须单独确认） | 中 |
| **P2** | `fcmd adr init`（生成 TEMPLATE 与口径）、`fcmd adr new <slug>`（落下一号） | 低 |

## 后果

- **正向**：一套规则跨仓库复用；agent 拿到可定位的结构化结论；Windows 不再依赖 Git Bash；脚本分叉到此为止。
- **负向**：ADR 校验开始依赖 Rust 构建，冷启动多一次 debug 编译；CI 多一条流水线；CLI 承担了一点仓库治理语义。
- **风险与缓解**：`make adr` 冷启动慢 → help 与 README 注明，日常直接 `fcmd adr`；规则收紧影响其他仓库 → `rule` 稳定 id + 发版说明列出新增规则；`error.details` 扩展 → 明确标为可选并同轮更新 S0001。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
| --- | --- | --- | --- | --- |
| P0 | 已落地 | `crates/fcmd-cli/src/tools/repo/adr/mod.rs` | `crates/fcmd-cli/tests/cli_e2e/main.rs`、`crates/fcmd-cli/tests/adr_repo.rs` | `b69eed5` |
| P1 | 已落地 | `.cnb.yml` | `ci-adr 首跑全绿（cnb-d0u-1k9qiuohp）` | `a008d71` |
| P2 | 已落地 | `crates/fcmd-cli/src/tools/repo/adr/mod.rs`、`docs/adr/TEMPLATE.md` | `crates/fcmd-cli/tests/cli_e2e/main.rs` | `8d50f3d` |

## 交接（会话结束更新）

- 当前阶段：P0、P1、P2 全部落地，本 ADR 收口。
- 已完成：Rust 视图 + 校验（12 条规则）、单测 / CLI E2E / 仓库自检、删除两份 Python 脚本、make 与 S0001 / README / development / adr README 同轮更新；P1 新增 `ci-adr` 流水线（rust 镜像 + target 缓存 + 2 核，PR / push 均跑），随文档提交实跑通过；另修正 `code_paths` 把根目录落点（`.cnb.yml`）误判为「无可校验路径」的问题（`542ce53`）；P2 补 `init` / `new`、slug / 日期校验、模板渲染与幂等写入，S0005 / S0001 / README / adr README / TEMPLATE 同轮更新（`8d50f3d`）。
- 下一步：无待办；后续按需扩展（例如 `adr new --status`），不阻塞本 ADR。
- 已知坑：pre-commit 不能在钩子里调 CLI（会触发编译，逼人 `--no-verify`）；`ci-docs` 必须保持纯 Python 秒级，ADR 改由代码流水线的自检测试兜底；`ci-adr` 的 `ifModify` 只覆盖 `docs/adr/**` 与 `crates/**`，只改 `scripts/**` 不会触发 ADR 校验；删除脚本前先确认无其他引用（`make.sh` 的 `check-fast` 也调它）；模板有两份（`TEMPLATE_BODY` 常量与 `docs/adr/TEMPLATE.md`），改动要同步，单测 `embedded_template_matches_repo_doc` 会拦住漂移；`adr new` 不猜本地时区，没给 `--date` 就不写 `Date` 行。