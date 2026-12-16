# ADR 0020: 治理门禁下沉到 CLI：`fcmd check`（文档 + 台账）

Status: Implemented
Date: 2026-12-15
Related: `crates/fcmd-cli/src/tools/repo/check/mod.rs`、`crates/fcmd-cli/src/registry.rs`、`scripts/make.sh`、`scripts/ci/governance.sh`、`scripts/hooks/pre-commit`、`.cnb.yml`、[S0001](../specs/0001-cli-contract.md)、[S0005](../specs/0005-tool-contracts-governance.md)、[ADR 0002](0002-agent-workflow-and-ci-templates.md)、[ADR 0015](0015-adr-command-and-check.md)、[ADR 0018](0018-check-failed-exit-code.md)

## 背景

文档门禁与硬约束台账是仓库里最后两项「规则不在 CLI 里」的门禁：
`scripts/check_docs.py` 与 `scripts/check_constraints.py`，纯 stdlib，由 `make check-fast`、
pre-commit 与 CI 的治理阶段调用。ADR 0002 D3 当时明确否决了「用 Rust 写治理脚本」，
理由是「每次门禁都要编译」，而 `python:3.13-slim` 能直接跑。

这个选择在只有两条脚本时成立，代价现在开始显现：

- **规则不能复用**：别的仓库要启用同一套门禁，得把两份脚本、make 目标、CI 片段一起拷走；
  规则一改就是 N 份分叉——ADR 0015 在 ADR 校验上已经踩过一遍。
- **输出不可编程消费**：脚本只打印文本，agent 想知道「哪个文件、哪条规则、第几行」只能正则抓日志；
  与 CLI 的 `--json` 信封（S0001）是两套消费方式。
- **解释器解析是重复劳动**：`make.sh` 与 `governance.sh` 各写了一遍 `python3` / `python` / `uv` 的回退，
  Windows 上还要绕开 Microsoft Store 的假 `python3.exe`。
- **退出码不统一**：脚本用 1 表示「检查不通过」，与 CLI 的 4 / 5 语义对不上（ADR 0018）。

ADR 0015 已经把 ADR 规则搬进 `fcmd adr check`，ADR 0018 补了「检查不通过」的退出码 5；
文档与台账是同一类检查，自然也应该有同一个落点。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
| --- | --- | --- | --- | --- | --- |
| D1 | 规则载体 | 唯一实现放进 `fcmd check`（Rust），删除两份 Python 脚本 | 一套规则可跨仓库复用；`--json` 天然可用（H5）；不依赖解释器 | ①保留脚本 + 另做 CLI：两套规则必然漂移（ADR 0015 I1）；②CLI 只做壳、调用 Python：wheel 形态还要带脚本，等于没下沉 | `crates/fcmd-cli/src/tools/repo/check/mod.rs` |
| D2 | 命令面 | `fcmd check` 加可选位置参数 `docs` / `constraints`，缺省两项都跑；`--root` 指仓库根 | 一个动词覆盖同一类检查；选择项是位置参数，clap 直接给出用法错误（退出 2） | ①拆成 `check-docs` / `check-constraints` 两个命令：占两个名字，以后每加一项再占一个；②把 `adr check` 并进来：ADR 有视图 / 校验 / 起草三种语义，合并会让 `check` 变成大杂烩（P1 再评估） | `crates/fcmd-cli/src/lib.rs`、`crates/fcmd-cli/src/tools/repo/check/mod.rs` |
| D3 | 失败载荷 | 检查不通过退出 5、`error.kind="check_failed"`，明细进 `error.details[]`（`check` / `level` / `rule` / `file` / `line` / `message`）；成功时 `data.checks[]` + `problems: []` | 与 `adr check` 同形，agent 按 `rule` 判定；`ok` 仍是唯一成败判据（H5）；ADR 0018 I4 要求新检查工具在本 ADR 增补归属 | ①复用 4：与「输入不合法」混淆（ADR 0018 D1）；②把明细拼进 `message`：不可解析 | `crates/fcmd-core/src/error.rs`（复用）、S0001、S0005 |
| D4 | 仓库自举 | `make doc-lint` / `make constraint-check` / `make check-fast` 改调 `cargo run`；删除脚本；pre-commit 去掉治理；CI 的 `ci-docs` 改为 `ci-check`（rust 镜像 + target 缓存），`ci-static` / `ci-governance` 的治理阶段同步换镜像 | 规则只有一份，调用点只能转发（ADR 0015 D5 的先例）；钩子里编译会把提交拖到分钟级 | ①pre-commit 调 CLI：冷启动几十秒到几分钟，只会逼人 `--no-verify`；②CI 保留 Python 作对照真源：等于两套实现 | `scripts/make.sh`、`scripts/ci/governance.sh`、`scripts/hooks/pre-commit`、`.cnb.yml` |
| D5 | 规则口径 | 逐条照搬（link / anchor / table / ref / size / spec；台账列头 / 编号唯一 / 校验命令 / 来源 / 正文引用）；只明确两处语义：缺台账或 `scripts/make.sh` 退出 3，非 UTF-8 退出 4 | 门禁的判据不能借迁移之机放宽（H8）；旧脚本的 1 与 CLI 的码表对不上，按 H6 归位 | ①顺手加规则：迁移与收紧混在一起，无法判断红是哪个改动带来的；②保留脚本的 `--quiet`：全局 `-q` 已有同一语义 | `crates/fcmd-cli/src/tools/repo/check/mod.rs`、S0005 |
| D6 | 文档同步 | S0001 命令树加 `check` 行与退出码说明；S0005 新增 `check` 小节；README / development / 规格索引 / 台账头部同轮改；ADR 0002 只补一行指向本 ADR | H11 要求契约变更同轮更新规格书；ADR 记当时决策，回改会让「为什么这么定」失真（ADR 0017 D7 的先例） | ①只改代码：下一个人按 S0001 找不到 `check`；②重写 ADR 0002 的 D3：历史失真 | `docs/specs/0001-cli-contract.md`、`docs/specs/0005-tool-contracts-governance.md`、`README.md`、`docs/development.md`、`docs/CONSTRAINTS.md`、`docs/adr/0002-agent-workflow-and-ci-templates.md` |

## 不变量

- **I1 单一真源**：文档与台账规则的唯一实现是 `fcmd check`；仓库内不得再出现第二份脚本或第二套规则副本。
- **I2 只读**：`check` 不写任何文件，不提供 `--fix`；问题交给人与 agent 显式处理。
- **I3 判据不变**：除 D5 的两处退出码归位外，同一份坏文档在两个实现下应得到同一组问题（迁移时用坏样本对拍）。
- **I4 稳定标识**：`checks[].id`、`details[].check` 与 `details[].rule` 只增不改；文案可变。
- **I5 退出码**：检查跑完且不通过才是 5；缺台账 / 缺 `make.sh` / `--root` 不是目录是 3；非 UTF-8 是 4；I/O 失败是 1。

## 方案

### 命令面

```text
fcmd check [--root DIR] [CHECK]
CHECK: docs | constraints | adr（缺省：三项都跑）
```

- `--root` 默认 `.`，必须是目录，否则退出 3。
- `docs`：检查 `README.md`、`docs/**/*.md` 与 `AGENTS.md`（存在才查）；`docs/releases/**`、
  `docs/benchmarks/**`、`tests/fixtures/**` 只判 `table` / `size`。
- `constraints`：读 `docs/CONSTRAINTS.md` 与 `scripts/make.sh`；后者用于核对「校验」列
  引用的 make 目标真实存在。
- `adr`：调 `tools/repo/adr/mod.rs` 的同一份规则（P1），把 `Finding` 映射成统一明细；
  警告降级为 `level="warn"`，不阻断。ADR 目录固定 `<root>/docs/adr`，非默认布局用
  `fcmd adr check --dir`。
- 文本模式：通过时打 `✓ 文档门禁通过：…` / `✓ 台账门禁通过：…` / `✓ ADR 门禁通过：…`；
  警告以 `!` 开头单独一行；不通过时明细走 stderr、摘要走 stdout，`--quiet` 仍能看到明细。
- 分类：登记为 `Category::Repo`，与 `adr` / `bump` / `release` 同组。

### 输出契约

成功：

```json
{"ok":true,"tool":"check","version":"0.5.0","data":{"root":".","checks":[{"id":"docs","checked":43,"problems":0},{"id":"constraints","checked":12,"problems":0},{"id":"adr","checked":20,"problems":0}],"problems":[],"warnings":[]}}
```

不通过：

```json
{"ok":false,"tool":"check","version":"0.5.0","error":{"kind":"check_failed","message":"治理门禁未通过：共 1 处问题（文档门禁 1 处）；只报不改，请显式修改后重跑","details":[{"check":"docs","level":"error","rule":"link","file":"README.md","line":12,"message":"链接目标不存在：docs/missing.md"}]}}
```

`checked` 是该检查处理的对象数：`docs` 是文件数，`constraints` 是约束条目数，`adr` 是 ADR 份数。
失败时 `details` 先列问题、后列警告；ADR 明细另带 `phase`。

### 规则

| 检查 | rule | 判定 |
| --- | --- | --- |
| docs | `link` | 相对链接指向的文件必须存在 |
| docs | `anchor` | `file.md#小节` 的锚点必须在目标文件里存在 |
| docs | `table` | 表格每行列数必须与表头一致 |
| docs | `ref` | `H<n>` / `ADR NNNN` / `S0001` 必须能解析到台账 / 目录 |
| docs | `size` | 单文件上限：默认 32 KB，`AGENTS.md` 12 KB，`docs/CONSTRAINTS.md` 16 KB |
| docs | `spec` | 规格书的「规格编号」必须与文件名一致 |
| constraints | `header` | 分组表列头必须是「# / 约束 / 校验 / 来源」四列 |
| constraints | `rule` / `check` / `source` | 三列非空；`check` 为 `人工:…` 或至少一个真实存在的 make 目标 |
| constraints | `table` / `rows` | 至少一个分组表、至少一条约束 |
| constraints | `duplicate` | `H<n>` 全表唯一 |
| constraints | `ref` | 正文引用的 `H<n>` 必须已定义 |
| adr | 与 `fcmd adr check` 相同 | Status / 落地表 / 代码落点 / 提交号 / 交接，规则名单见 S0005；`warn` 不阻断 |

### 兼容与迁移

- 其他仓库：`uvx fcmd check --root .` 即可，不再拷脚本；规则随 fcmd 版本走，CI 应固定版本。
- 本仓库：脚本删除与 make / 钩子 / CI 切换在同一轮完成，中间不留「脚本 + CLI」并存的提交。
- 代价：docs-only 的 PR 从「纯 Python 秒级」变成一次 `cargo run`（target 卷增量，冷启动约 2–4 分钟）；
  pre-commit 只剩 fmt，文档错误由 `make check-fast` 与 CI 兜底。
- 回滚：恢复两份脚本并把 make / CI 指回去；`fcmd check` 可以保留，不影响其他工具。

### 边界与例外

- `docs/` 不存在：`docs` 检查通过（0 文件），与旧脚本一致；`constraints` 缺台账则退出 3。
- 代码块里的链接不豁免（与旧脚本一致）；示例链接不要写在围栏代码块以外的正文。
- 单元格内的转义管道不识别，按列切分；文档约定不写。
- 符号链接目录按目标递归，深度上限 16 防成环。
- 读文件失败按 H6 分类：I/O 失败 1、非 UTF-8 4。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| 单元 | 锚点 slugify、围栏代码块、表格列数、链接抽取、`H#` / `ADR` / `S` 引用边界、规格编号、台账列头 / 重复编号 / make 目标 / 来源路径；ADR 明细映射（`rule` / `phase` / `level`）、缺 ADR 目录的前置条件 | `crates/fcmd-cli/src/tools/repo/check/mod.rs` |
| CLI E2E | 通过 0 与 `checks[]`（三项）；坏链接 5 且 `details[].rule` 正确；缺台账 3；坏 make 目标 5；ADR 不合规 5 且 `details[].check="adr"`；缺 `docs/adr` 3；非法 scope 2 | `crates/fcmd-cli/tests/cli_e2e/main.rs` |
| 仓库自检 | 本仓库 `fcmd check` 必须通过 | `crates/fcmd-cli/tests/check_repo.rs` |
| 对拍 | 同一份坏样本（坏链接 / 锚点 / 表格 / 引用 / 体积 / 规格编号 + 台账四类问题）在旧脚本与新命令下问题集合一致 | 手动（迁移当轮） |

## 分期

| 期 | 内容 | 风险 |
| --- | --- | --- |
| **P0** | Rust 实现两项检查与全部规则；注册命令与 feature；单测 / E2E / 自检；删脚本；make / 钩子 / CI 同步；S0001 / S0005 / 指南同轮更新 | 中：docs-only 门禁变慢，CI 配置要一起改 |
| **P1** | 把 `adr check` 收进 `fcmd check`（`fcmd check adr`），规则仍是 `tools/repo/adr/mod.rs` 那一份，只做聚合；`fcmd adr check` 保留为单入口 | 低：只加一个 scope，不改现有命令 |

## 后果

- **正向**：一套规则跨仓库复用；agent 拿到可定位的结构化结论；Windows 不再依赖 Python；`make` 与 CI 只剩一个入口。
- **负向**：治理门禁开始依赖 Rust 构建；docs-only 流水线变重；pre-commit 不再拦文档错误。
- **风险与缓解**：CI 冷启动慢 → target 卷 + 2 核，`ci-static` 已先编译；规则随版本漂 → CI 固定 fcmd 版本；缺台账误判 → 明确 3 与提示文案。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
| --- | --- | --- | --- | --- |
| P0 | 已落地 | `crates/fcmd-cli/src/tools/repo/check/mod.rs`、`scripts/make.sh`、`scripts/ci/governance.sh`、`.cnb.yml` | `crates/fcmd-cli/tests/cli_e2e/main.rs`、`crates/fcmd-cli/tests/check_repo.rs` | `d86e870` |
| P1 | 已落地 | `crates/fcmd-cli/src/tools/repo/check/mod.rs`、`crates/fcmd-cli/src/tools/repo/adr/mod.rs`、`scripts/make.sh`、`scripts/ci/governance.sh` | `crates/fcmd-cli/src/tools/repo/check/mod.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs` | `2b9b9f0` |

## 交接（会话结束更新）

- 当前阶段：P0、P1 均已落地：`fcmd check` 默认跑文档 / 台账 / ADR 三项
- 已完成：两项检查的规则移植、命令注册、单测 / E2E / 仓库自检、删除两份脚本、make / pre-commit / CI 切换、S0001 / S0005 / README / development / CONSTRAINTS 同轮更新；P1 把 ADR 校验聚合进 `check adr`，规则仍只有 `tools/repo/adr/mod.rs` 一份
- 下一步：跟随一个版本观察 CI 耗时与误报；若治理再长出新项（如安装器清单），按 I1 继续挂到 `fcmd check`
- 已知坑：pre-commit 只剩 fmt（H8 口径不变）；`fcmd check` 默认三项都跑，缺台账或 `docs/adr` 会先退出 3、看不到其他项的问题，单查用 `fcmd check docs`；代码块里的链接也会被检查；`rule` 是稳定 id，改判据时先改 S0005 与测试；ADR 的 `--dir` 不随 `check` 传递，非默认布局仍用 `fcmd adr check --dir`