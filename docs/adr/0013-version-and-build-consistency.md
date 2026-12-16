# ADR 0013: 版本单源、同源与可复现构建

Status: Implemented
Date: 2026-12-14
Related: `Cargo.toml`、`pyproject.toml`、`crates/fcmd-py/src/lib.rs`、`scripts/ci/build-wheel.sh`、`scripts/ci/wheel-smoke.sh`、[S0002](../specs/0002-distribution.md)、[ADR 0001](0001-toolkit-architecture-and-distribution.md)、[ADR 0006](0006-distribution-artifacts-sdist-and-cross-wheels.md)、[ADR 0011](0011-release-only-on-cnb.md)

## 背景

同一个版本号下，用户装到的 wheel、`python -m fcmd`、独立二进制必须是同一套逻辑；
否则「本地绿、用户红」会在发版后才暴露。原 ADR 0001 的 D7 / I2 / I5 / I8 定了原则，
但分发产物扩展到 sdist（ADR 0006）与多平台 wheel（ADR 0011）、发版收敛到 CNB 后，
版本流与构建细节需要独立归属。本 ADR 由 ADR 0001 拆出，决策内容不变。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | 版本源 | `Cargo.toml` 的 `[workspace.package].version` 是唯一源；`pyproject.toml` 用 dynamic version，maturin 读 Cargo 版本 | 二进制与 wheel 不可能不同版本 | 两处版本 + 同步脚本：同步脚本本身就是漂移源 | `Cargo.toml`、`pyproject.toml` |
| D2 | 同源 | wheel 与二进制都走 `fcmd_cli::run`；`fcmd-py` 只设 runtime 并转调，不复制命令树 | 一份逻辑、一套退出码；`doctor` 能如实报告形态 | 复制命令树到 PyO3 壳：两套实现必然漂；Python 侧实现工具：启动路径分叉 | `crates/fcmd-py/src/lib.rs`、`crates/fcmd-cli/src/lib.rs` |
| D3 | Python 覆盖 | abi3-py310：一个 wheel 覆盖 3.10+ | 不为每个 Python 小版本各打一份；wheel 数量可控 | 每个版本一个 wheel：矩阵爆炸；只支持单一版本：用户装不上 | `pyproject.toml` |
| D4 | 构建解释器 | 由 uv 提供（`uv python find`），maturin 版本范围 `>=1.9,<2.0`；构建时设 `PYO3_PYTHON` | 本机与 CI 用同一解释器来源，避免「本机能打、CI 打不出」 | 依赖系统 Python：版本不可控；不锁 maturin：构建行为会漂 | `scripts/ci/build-wheel.sh` |
| D5 | 版本与同源校验 | `make version` 校验四处版本一致；`make wheel-smoke` 跑四路安装，并对 `tools` / `hash` / `wc` / `completions` 做 binary/wheel 输出对照 | 只跑 `--version` 证明不了同源；输出对照才能抓住契约漂移 | 只跑 `--version`：字段与退出码差异抓不到；只跑单测：不覆盖 wheel 形态 | `scripts/ci/wheel-smoke.sh`、`scripts/make.sh` |

## 不变量

- **I1 版本单源**：任何 crate / pyproject 出现手写版本号即失败。→ H10
- **I2 同源**：wheel 与二进制的同一命令 stdout（`doctor` 的 runtime 行与 Python 形态的解释器检查行除外）与退出码一致。→ H3
- **I3 可复现**：同一 tag 构建出的 wheel 文件名、版本与入口一致；解释器由 uv 提供，maturin 有范围约束。
- **I4 wheel 自包含**：`uvx --from <wheel> fcmd` 在无 Rust 工具链的机器上可用。→ H2
- **I5 sdist 同源**：sdist 由同一份 Cargo / Python 源码构建（见 ADR 0006）。

## 方案

### 版本流

```text
Cargo.toml [workspace.package].version
  → maturin 读取 → wheel metadata
  → fcmd --version（env!("CARGO_PKG_VERSION")）
  → make version 四项对齐（Cargo / wheel / 二进制 / pyproject）
```

- `pyproject.toml` 不写死版本；`dynamic = ["version"]`。
- tag 必须是 `v<version>`；发布前的 gate 校验 tag 与 Cargo 版本一致（ADR 0009 I1）。

### 同源

`crates/fcmd-py/src/lib.rs` 只做三件事：设置 runtime 为 `python`、设置 Python 版本、调用 `fcmd_cli::run`；
`python/fcmd/__init__.py` 与 `__main__.py` 只转调。任何参数解析、业务分支、输出格式都不得出现在这两层（H4）。

### 构建与校验

- `make wheel` → `scripts/ci/build-wheel.sh`；命令细节见 `docs/development.md`。
- `make sdist` → `scripts/ci/build-sdist.sh`（ADR 0006）。
- `make wheel-smoke` 覆盖四路安装，并构建独立二进制，对 `tools`、`hash`、`wc`、`completions` 的
  文本与 JSON 比较 stdout 与退出码；`doctor` 不在对照列表内。H3 由门禁而非人工比对保证。

### 兼容与迁移

版本号只增不减；wheel 文件名中的 `cp310-abi3` 与平台标签不改。切换构建方式（如 `bindings = "bin"`）
只影响 `fcmd-py` 与 `pyproject.toml`，不改变 CLI 契约。

### 边界与例外

- `doctor` 的 runtime 行允许 native / python 不同，并允许 Python 形态多一行解释器检查。
- Windows wheel 必须在 Windows 上构建（ADR 0011）；交叉 wheel 只在 CI 校验标签，不在 CI 执行（ADR 0011）。
- 启动预算 120 ms；超过时优先惰性加载，不牺牲 `--json` 契约（ADR 0004 D7）。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| 版本 | 四处版本一致 | `make version` |
| wheel | uvx / `python -m` / `import` 三条路径 | `scripts/ci/wheel-smoke.sh` |
| 同源 | 二进制与 wheel 的 stdout / 退出码对照 | `scripts/ci/wheel-smoke.sh` |
| 构建 | wheel 与 sdist 产物、标签 | `scripts/ci/build-wheel.sh`、`build-sdist.sh` |
| 隔离 | 测试不写真实用户目录 | e2e 的 `FCMD_HOME` 临时目录 |

## 分期

| 期 | 内容 | 风险 |
| --- | --- | --- |
| **P0** | 版本单源、PyO3 薄壳、abi3、wheel-smoke 四路 | 低：已随 0.1.0 落地 |
| **P1** | wheel-smoke 增加二进制 vs wheel 的输出对照（H3 门禁化） | 低：多构建一次二进制，CI 时间略增 |

## 后果

- **正向**：版本与逻辑各只有一个源；wheel / 二进制 / `python -m` 行为一致；构建解释器可控。
- **负向**：多一套 Python 构建工具链；wheel 比纯 Rust 大约 200 KB（ADR 0004 D7）。
- **风险与缓解**：maturin / Python 版本漂移——锁范围、用 uv 解释器；同源回归——P1 的输出对照。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P0 | 已落地 | `Cargo.toml`、`pyproject.toml`、`crates/fcmd-py/src/lib.rs`、`crates/fcmd-cli/src/tools/repo/release/mod.rs` | `scripts/ci/wheel-smoke.sh` | `36b6811` |
| P1 | 已落地 | `scripts/ci/wheel-smoke.sh` | `scripts/ci/wheel-smoke.sh` | `548694a` |

## 交接（会话结束更新）

- 当前阶段：P0 / P1 已完成
- 已完成：版本单源、PyO3 薄壳、abi3-py310、uv 解释器、wheel-smoke 四路 + binary/wheel 同源对照
- 下一步：无；新增工具时把对照命令补进 `wheel-smoke.sh` 的 `compare` 列表
- 已知坑：`PYO3_PYTHON` 必须指向 uv 管理的解释器；Windows wheel 只能在 Windows 构建；
  `doctor` 的 runtime 行与 Python 形态的解释器检查行是唯一允许不同的输出