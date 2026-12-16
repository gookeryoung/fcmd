# ADR 0008: 项目与发行包更名为 fcmd

Status: Implemented
Date: 2026-12-14
Related: `pyproject.toml`、`Cargo.toml`、`crates/fcmd-*`、`python/fcmd/`、`scripts/`、[S0001](../specs/0001-cli-contract.md)、[S0002](../specs/0002-distribution.md)、[ADR 0001](0001-toolkit-architecture-and-distribution.md)、[ADR 0003](0003-license-platform-and-pypi-timing.md)

## 背景

项目最初定名 `crab`，发行名因此只能取 `crab-cli`：[ADR 0001](0001-toolkit-architecture-and-distribution.md) D3 与
[ADR 0003](0003-license-platform-and-pypi-timing.md) D5 记录了当时的判断——`crab` 在 PyPI 已被占用（2026-12-14 查询 HTTP 200），
于是让发行名与命令名不同，代价是每次调用都要 `--from crab-cli`。

这个代价在首发前被重新评估：`crab` 在 PyPI 上重名这一问题绕不过去，用户决定把项目改名为 `fcmd`，
并要求文件名 / 文件夹名与文档口径一起对齐。仓库目录（`F:\Dev\fcmd`）与 CNB 仓库（`gkzhou/fcmd`）已按新名定名。

改名时点很关键：尚未发布任何版本，没有外部用户，也没有需要迁移的配置文件。因此这是一次性对齐，
而不是「新名 + 兼容旧名」的长期过渡。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | 命名范围 | 发行名、命令名、导入名统一为 `fcmd` | 一个词可推出全部入口，`uvx fcmd` 直接可用，不必再解释 `--from` | 只换发行名、命令仍是 `crab`：两个词永久并存，文档与用户记忆各维护一份 | `pyproject.toml` |
| D2 | crate 与目录命名 | `fcmd-core` / `fcmd-cli` / `fcmd-py`，目录 `crates/fcmd-*`、`python/fcmd`，PyO3 模块 `fcmd._fcmd` | 目录名、crate 名、导入名同前缀，看路径就能定位实现 | 只改产品名、内部仍叫 crab：检索时两套名字混在一起，读代码要来回翻译 | `Cargo.toml`、`crates/`、`python/fcmd/` |
| D3 | 运行时符号 | `FcmdError`、`FCMD_HOME`、`FCMD_OUTPUT`、`FCMD_AUDIT_DB_URL`，数据目录 `~/.fcmd` | 类型名与环境变量跟随项目名，避免 `CRAB_*` 变成没有出处的历史名词 | 保留旧符号只改文档：代码与文档各说一套，读者无法判断哪个是真的 | `crates/fcmd-core/src/{context,error}.rs` |
| D4 | 是否保留兼容别名 | 不保留：不提供 `crab` 命令、不读 `CRAB_*`、不认 `~/.crab` | 从未发布，没有用户依赖；两套名字并存会让「哪个才是真的」永久模糊 | 双写双读 + 弃用提示：需要版本窗口与额外测试，而收益为零 | 全仓 |
| D5 | 文档处理方式 | 全仓文档就地改写为 `fcmd`，改名这件事与原因只在本 ADR 记录；ADR 0001 D1/D3、ADR 0003 D5 更新为现行口径 | 文档描述的是「现在叫什么」，历史原因集中在一处，读者不必在十几份文档里拼时间线 | 保留原文并加「已更名」批注：同一份文档里两种名字并存，检索噪声大 | `README.md`、`docs/` |

## 不变量

- **I1 单名一致**：发行名、命令名、导入名、crate 前缀都是 `fcmd`；除本 ADR 的历史说明外，仓库里不出现第二个产品名。
- **I2 无兼容层**：不保留 `crab` console script，不读 `CRAB_HOME` / `CRAB_OUTPUT`，不把 `~/.crab` 当作数据目录。→ H1
- **I3 名字可由产品名推出**：`crates/fcmd-*`、`python/fcmd`、`fcmd._fcmd` 的命名必须能由 `fcmd` 直接推出，再改名时一起改。
- **I4 契约不变**：改名不触碰 CLI 契约——子命令、退出码、`--json` 信封字段与 H5 / H6 完全不动。

## 方案

### 改名映射

| 旧 | 新 | 位置 |
| --- | --- | --- |
| `crab`（命令名 / 导入名） | `fcmd` | `[project.scripts]`、`python/fcmd/`、clap 的 `name` |
| `crab-cli`（PyPI 发行名） | `fcmd` | `pyproject.toml` 的 `[project] name` |
| `crab-core` / `crab-cli` / `crab-py` | `fcmd-core` / `fcmd-cli` / `fcmd-py` | `Cargo.toml`、`crates/` |
| `crab._crab` | `fcmd._fcmd` | `[tool.maturin] module-name`、`crates/fcmd-py/src/lib.rs` |
| `CrabError` | `FcmdError` | `crates/fcmd-core/src/error.rs` |
| `CRAB_HOME` / `CRAB_OUTPUT` / `CRAB_AUDIT_DB_URL` | `FCMD_HOME` / `FCMD_OUTPUT` / `FCMD_AUDIT_DB_URL` | `context.rs`、`scripts/`、`.github/` |
| `~/.crab` | `~/.fcmd` | `crates/fcmd-core/src/context.rs` |
| `crab_cli-<ver>-<plat>.whl`、`crab_cli-<ver>.tar.gz` | `fcmd-<ver>-<plat>.whl`、`fcmd-<ver>.tar.gz` | `dist/`、文档里的示例 |

命令树、退出码、信封字段一项未改，因此 S0001 只换名字，不升版本。

### 兼容与迁移

无已发布版本、无外部用户、无配置文件需要迁移，不写迁移脚本。
本地旧产物（`dist/crab_*`、`python/crab/_crab.pyd`）属于构建输出，`make clean` 或重新构建即可，不入库。

### 边界与例外

- 本 ADR 只解决「叫什么」，不改变分发形态：仍是一个发行包、一个 console script（H1）。
- 若 `fcmd` 在 PyPI 也已被占用，按 D1 的同一套判据重新取名，另写 ADR，不在本 ADR 上改写结论。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| CLI E2E | `--version` 输出 `fcmd <ver>`、二进制经 `CARGO_BIN_EXE_fcmd` 定位、补全脚本函数名为 `_fcmd` | `crates/fcmd-cli/tests/cli_e2e/main.rs` |
| 单元 | 环境变量常量、数据目录缺省值、错误类型名 | `crates/fcmd-core/src/{context,error}.rs` |
| 文档 | 链接 / 锚点 / `H#` / ADR / 规格引用 / 体积 | `make doc-lint` |
| 分发 | wheel 名为 `fcmd-<ver>-...`；`uvx --from <wheel> fcmd`、`python -m fcmd`、`import fcmd` | `scripts/ci/wheel-smoke.sh` |
| sdist | 必含 `python/fcmd/*`、`crates/fcmd-py/src/lib.rs` | `scripts/ci/build-sdist.sh` |

## 分期

| 期 | 内容 | 风险 |
|---|---|---|
| **P0** | 目录、crate、Python 包、命令名、环境变量、文档口径一次性对齐 | 低：无已发布版本、无外部用户 |

## 后果

- **正向**：一个词贯穿发行名 / 命令名 / 导入名，`uvx fcmd` 即可调用；文档不再需要为 `--from` 写一段解释。
- **负向**：旧笔记与本机旧构建产物里的 `crab` 命令失效（影响仅限开发机与 CI 缓存）。
- **风险与缓解**：`fcmd` 可能已被抢注——发版前先在 PyPI 占名；若已被占用，按 D1 的判据重新取名并另写 ADR。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P0 | 已落地 | `pyproject.toml`、`crates/fcmd-cli/src/lib.rs`、`python/fcmd/__main__.py` | `crates/fcmd-cli/tests/cli_e2e/main.rs`、`scripts/ci/wheel-smoke.sh` | `36b6811` |

## 交接（会话结束更新）

- 当前阶段：P0 已完成，改名落地，等待首次发布
- 已完成：仓库目录、三个 crate、Python 包、命令名、环境变量、数据目录、全仓文档口径
- 下一步：在 PyPI 占用 `fcmd` 名，再按 `docs/releasing.md` 首次发版
- 已知坑：发布前 `uvx fcmd` 不可用，本地验证要 `uvx --from ./dist/<wheel> fcmd`；`dist/` 里旧的 `crab_*` 产物不清理会混进校验