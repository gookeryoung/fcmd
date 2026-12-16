# ADR 0019: 预览与执行开关统一（--dry-run / --apply）

Status: Implemented
Date: 2026-12-15
Related: `crates/fcmd-cli/src/tools/file/rename/mod.rs`、`crates/fcmd-cli/src/tools/repo/bump.rs`、`crates/fcmd-cli/src/tools/repo/release/mod.rs`、`crates/fcmd-cli/src/tools/repo/git.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs`、[S0001](../specs/0001-cli-contract.md)、[S0004](../specs/0004-tool-contracts-dev-files.md)、[S0005](../specs/0005-tool-contracts-governance.md)

## 背景

会改文件 / 仓库状态的工具现在有三种「先看后做」的写法（`git clean` 连预览都没有）：

| 工具 | 预览写法 | 默认行为 | 证据 |
| --- | --- | --- | --- |
| `rename` | `--preview`（三个子命令各一个） | 执行 | `crates/fcmd-cli/src/tools/file/rename/mod.rs:38`、`:52`、`:63` |
| `bump` | `--dry-run` | 执行 | `crates/fcmd-cli/src/tools/repo/bump.rs:28` |
| `release` | 默认预演；`--apply` 执行；`--publish --dry-run` 预览发布步骤 | 预演 | `crates/fcmd-cli/src/tools/repo/release/mod.rs:49`、`:65`、`:69` |
| `git clean` | **没有** | 直接 `git clean -xfd` | `crates/fcmd-cli/src/tools/repo/git.rs:228`、`:233` |

两个问题：

1. **同一个意图三种名字**。脚本与 agent 必须逐工具记；S0001 只定义了全局开关
   （`--json` / `--quiet` / `--verbose` / `--color`），没有「变更类工具」的统一口径。
2. **最危险的操作反而没有预览**。`git clean` 直接删未跟踪文件（`-x` 连 ignored 一起），
   `--all` 还会连 `.venv` / `node_modules` 一起删；而 `release` 这种多步流程反而是默认预演。

ncmd 在框架层给所有工具统一 `--dry-run`，并把确认标志从 `--confirm` 收缩为只给真正
destructive 的操作（ncmd 的 0039 号决策记录），这是「开关词汇统一」的现成参照；但 fcmd 的默认值策略
（`release` 默认预演）更适合不可逆流程，不需要照搬它的默认执行模型。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
| --- | --- | --- | --- | --- | --- |
| D1 | 统一词汇 | `--dry-run` = 只打印计划，不写盘、不联网；`--apply` = 从预演转入执行；`--preview` 作为 `--dry-run` 的兼容别名保留 | 一个名字只表达一件事；`--dry-run` 与 `--apply` 是相反方向，不混用 | ①全部改成 `--preview`：`bump` / `release` 已有 `--dry-run`，改动面更大；②删掉 `--preview` 只留 `--dry-run`：破坏脚本与 agent 卡片；③用 `--force` 兼作确认：与 `bump --force` 的「允许同版本 / 降级」冲突 | `rename.rs`、`bump.rs`、`release.rs`、`git.rs` |
| D2 | 默认值 | 本次只统一词汇与补预览，**不改任何默认值**：`rename` / `bump` / `git clean` 仍默认执行，`release` 仍默认预演 | 默认值是用户可见行为，改动要单独按 §7 征求同意；先补「能预览」，风险立刻下降且不破坏现有脚本 | ①`git clean` 默认改预演：现有脚本会静默不删，行为反转；②所有工具默认预演：多一步 `--apply`，日常调用变啰嗦 | `git.rs`、S0004 |
| D3 | 确认标志 | 本次不引入全局 `--yes` / `--confirm`；若将来引入，`--yes` 只表示「确认执行」，不得复用工具级 `--force` | ncmd 的 `--confirm` 一度覆盖 16 个工具，后来收缩到 7 个真正 destructive 的；对程序化调用方，多一个 flag 就是多一轮失败往返 | ①现在给 `git clean` 加 `--yes`：现有脚本与 agent 卡片会失败，且 fcmd 没有确认框架；②用 `--force` 兼作确认：语义冲突，无法区分「确认执行」与「kill -9」 | 无 |
| D4 | 覆盖范围 | 所有会改文件 / 仓库状态的工具，必须在 `--help` 里出现 `--dry-run`，或明确「默认预演 + `--apply`」；新增工具在 S0004 / S0005 契约里写清属于哪一类 | 把「有没有预览」变成契约检查项，而不是靠作者自觉 | 只改 `rename` / `git clean` 两个工具、不写通用口径：下一个工具又会自创名字 | S0001、S0004、S0005 |
| D5 | `git clean` 实现 | 新增 `--dry-run`：用 `git clean -ndx` 加与执行路径相同的 `-e` 排除列表；`--all` 时不加排除；不执行删除 | `git clean -n` 是 git 自带的安全预览，不需要自己模拟 .gitignore；排除列表必须与执行路径同源，否则预览与执行不一致 | ①自己 walk 目录判断未跟踪文件：重新实现 .gitignore 语义，必错；②预览只输出数量不输出路径：用户无法判断要不要删 | `git.rs` |
| D6 | `rename` 实现 | 三个子命令的 `--preview` 保留；CLI 长名切到 `--dry-run` 并加 `visible_alias = "preview"`；`data.preview` 字段不改名、不新增 `data.dry_run` | `data.preview` 是 S0004 已发布字段，不能删；只改入参是纯增量 | ①把 `data.preview` 改名为 `data.dry_run`：破坏 `--json` 消费方；②三个子命令各写一遍：重复且易漏，建议抽公共参数结构 | `rename.rs`、S0004 |
| D7 | 文档同步 | S0001 增加「变更类工具开关」小节（`--dry-run` / `--apply` / `--preview` 别名 / 不用 `--force` 作确认）；S0004 的 `rename` 与 `git` 小节补 `--dry-run`；S0005 的 `release` 小节注明与本节一致 | S0001 是全局开关的唯一来源，S0004 / S0005 只写工具差异 | 把开关表复制到每个工具小节：双源必漂移 | `docs/specs/0001-cli-contract.md`、`docs/specs/0004-tool-contracts-dev-files.md`、`docs/specs/0005-tool-contracts-governance.md` |

## 不变量

- **I1 一义一名**：`--dry-run` 不得表示执行；`--apply` 只表示从预演转入执行；
  `--preview` 只能是 `--dry-run` 的别名。
- **I2 预览零副作用**：`--dry-run` 下不写盘、不联网、不改仓库状态；`data` 必须给出
  将改动的路径 / 步骤（`files` / `paths` / `steps` / `changes` 至少一项，或明确「无改动」）。
- **I3 默认不变**：本次不改变 `rename` / `bump` / `git clean` 的默认行为；改默认需另立
  ADR 并按 §7 征求同意。
- **I4 `--force` 不承担确认语义**：`bump --force` 仍是「允许同版本 / 降级」。
- **I5 覆盖可审**：新增写盘工具若既无 `--dry-run` 也无「默认预演 + `--apply`」，
  S0004 / S0005 契约评审不通过（H11 人工项）。

## 方案

### 开关矩阵

| 工具 | 默认 | 预览 | 执行 | 本次动作 |
| --- | --- | --- | --- | --- |
| `rename` | 执行 | `--dry-run`（别名 `--preview`） | 默认 | 加 `--dry-run` 别名 |
| `bump` | 执行 | `--dry-run` | 默认 | 不改 |
| `release` | 预演 | 默认即预演；`--publish --dry-run` 预览发布步骤 | `--apply` | 不改 |
| `git clean` | 执行 | `--dry-run` | 默认 | 补 `--dry-run` |
| `git init` / `commit` / `subrepos` | 执行 | 无 | 默认 | 不改（可重试，暂不加） |

### CLI 形态

```text
fcmd rename replace PATTERN REPLACEMENT FILE... [--dry-run|--preview]
fcmd git clean [--all] [--dry-run]
```

### `git clean --dry-run` 的 `--json`

- `data.action = "clean"`；
- `data.dry_run = true` 只在 `--dry-run` 时出现（非 dry-run 的字节与现在一致）；
- `data.removed` 在 dry-run 下表示「将删除的路径数」，`data.steps[0].detail` 用
  「将删除 N 个未跟踪路径」；
- `data.changes` 仍是当前 `git status --porcelain` 的结果（不预演删除后的状态）。

### 兼容与迁移

- `rename --preview` 保留，脚本不改；新增 `--dry-run` 后两者等价。
- `git clean` 只增开关，默认仍删除；想先看用 `--dry-run`。
- `--json` 字段只增不改：`rename` 的 `preview`、`git` 的 `action` / `removed` / `changes`
  保持；`git clean` 新增的 `dry_run` 只在 dry-run 出现。
- 回滚：删掉 `git clean` 的 `--dry-run` 与 `rename` 的别名即可，默认行为未变。

### 边界与例外

- `git clean --dry-run --all`：预览包含被排除目录的删除，但仍不删。
- `git clean` 在非仓库目录仍退出 3；`--dry-run` 不改变前置检查顺序。
- `rename --dry-run` 与 `--preview` 同时给不报错，等价于开。
- `--json` 与 `--dry-run` 同时给：只出一个成功信封，`data` 里体现计划。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| 单元 | `rename` 三个子命令的 `--dry-run` 与 `--preview` 产生同一计划、零文件变更 | `crates/fcmd-cli/src/tools/file/rename/mod.rs` |
| 单元 | `git clean --dry-run` 构造 `-ndx` 参数、不调用删除；`--all` 时无 `-e` | `crates/fcmd-cli/src/tools/repo/git.rs` |
| E2E | 临时仓库：`git clean --dry-run` 列出未跟踪文件且文件仍在；不带 `--dry-run` 仍删除 | `crates/fcmd-cli/tests/cli_e2e/main.rs` |
| E2E | `rename replace ... --dry-run --json` 的 `data.preview=true`、`status="preview"`、文件未改名 | `crates/fcmd-cli/tests/cli_e2e/main.rs` |
| 文档 | S0001 开关小节、S0004 两个小节更新 | `make doc-lint` / 人工 |

## 分期

| 期 | 内容 | 风险 |
| --- | --- | --- |
| **P0** | `git clean --dry-run` + S0004 + E2E | 低：纯增量开关，默认不变 |
| **P1** | `rename --dry-run` 别名 + 公共参数结构 + S0001 开关小节 | 低：别名兼容，不改 `data` 字段 |

## 后果

- **正向**：同一意图一个名字；最危险的 `git clean` 有了预览；脚本与 agent 不需要逐工具记开关。
- **负向**：`--preview` 与 `--dry-run` 会长期并存（别名），文档要说明；`git clean` 的默认仍是删除，
  本次只是「可预览」而非「默认安全」。
- **风险与缓解**：用户误以为 `--dry-run` 是默认——`--help` 与 S0004 写明「默认执行」；
  别名被滥用——只保留 `rename` 一个别名，新工具不再新增别名。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
| --- | --- | --- | --- | --- |
| P0 | 已落地 | `crates/fcmd-cli/src/tools/repo/git.rs` | `crates/fcmd-cli/src/tools/repo/git.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs` | `f2fa0a6` |
| P1 | 已落地 | `crates/fcmd-cli/src/tools/file/rename/mod.rs`、`docs/specs/0001-cli-contract.md` | `crates/fcmd-cli/src/tools/file/rename/mod.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs` | `f2fa0a6` |

## 交接（会话结束更新）

- 当前阶段：Implemented，P0 / P1 均已落地并提交
- 已完成：`git clean --dry-run`（`-ndx` + 同源 `-e` 排除，`data` 增 `dry_run` / `removed`）、`rename` 三个子命令的 `--dry-run`（别名 `--preview`）与公共 `PreviewArgs`、S0001「变更类工具开关」、S0004 / S0005 / README 同步、单元与 E2E 测试
- 下一步：无；后续新增写盘工具按 S0001 的口径选「`--dry-run`」或「默认预演 + `--apply`」
- 已知坑：`git clean` 默认仍是删除，不要顺手改成预演（I3）；`rename` 的 `data.preview` 是已发布字段，不能改名；`--preview` 只是 `rename` 的别名，新工具不要再加