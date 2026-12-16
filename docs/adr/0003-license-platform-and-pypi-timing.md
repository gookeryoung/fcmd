# ADR 0003: MIT 许可、Windows/Linux 平台边界与 PyPI 延后发布

Status: Implemented
Date: 2026-12-14
Related: `LICENSE`、`Cargo.toml`、`pyproject.toml`、`.github/workflows/release-wheels.yml`、[ADR 0001](0001-toolkit-architecture-and-distribution.md)、[S0002](../specs/0002-distribution.md)

## 背景

P0 骨架完成后需要先把「怎么被使用、被谁使用、什么时候发布」定下来，否则后续每个工具都要重复讨论。
用户给出了三条明确决定：MIT 许可；等开发完成后再推 PyPI；只支持 Windows + Linux。

这三条会同时影响 Cargo 元数据、wheel 元数据、CI 矩阵、README 口径与发布流程，必须一次性写清楚，
避免出现「代码里 MIT、文档里 Apache」「CI 里还有 macOS」这种漂移。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | 许可证 | MIT，版权行 `Copyright (c) 2026 fcmd contributors` | 用户指定；MIT 短、兼容性好，适合工具集 | Apache-2.0：专利条款更完整，但通知与合规成本更高；GPL：与「随手 uvx 调用」的定位冲突 | `LICENSE`、`Cargo.toml`、`pyproject.toml` |
| D2 | 许可元数据写法 | Cargo 用 `license = "MIT"`；pyproject 用 PEP 639 的 `license = "MIT"` + `license-files = ["LICENSE"]` | 新版 maturin 接受，wheel 元数据是 `License-Expression: MIT`，LICENSE 进包 | 旧的 `License :: OSI Approved` classifier：PEP 639 下已冗余；只写文件不写元数据：PyPI 页面看不到 | `pyproject.toml` |
| D3 | 平台边界 | Windows 10+ x64 与 Linux x64（glibc 2.34+，基线见 [ADR 0010](0010-glibc-baseline-2-34.md)）；不产 macOS wheel | 用户指定；PyO3 产物平台原生，多一个平台就多一套 runner 与验证成本 | macOS universal2：需要额外 runner、公证与实机验证；Windows 7 / 32 位：用户量小、工具链不再支持；glibc 2.17：CNB 无 Docker 产不出 | `docs/specs/0002-distribution.md` |
| D4 | PyPI 发布时机 | 首次发布随首个 `v*` tag 启动：CNB 发 Linux x86_64 wheel 与 sdist，GitHub 发其余三类 wheel | 用户要求正式发版；发布与版本绑定，见 [ADR 0009](0009-cnb-pypi-publishing.md) | 保留仓库变量开关：多一层容易忘的配置；更早发布：版本不可覆盖，产物与元数据未自检 | `.cnb.yml`、`.github/workflows/release-wheels.yml` |
| D5 | 发行名 | `fcmd`，命令名同为 `fcmd` | 项目按 [ADR 0008](0008-rename-project-to-fcmd.md) 定名 `fcmd`，发行名与命令名统一；原名 `crab` 在 PyPI 已被占用 | 保留一个不同的发行名：`uvx` 每次都要 `--from`；发布到私有索引：用户拿不到 | `pyproject.toml`、`README.md` |

## 不变量

- **I1 许可一致**：`LICENSE`、Cargo `license`、pyproject `license` 三处必须同时是 MIT，任何一处缺失即失败。
- **I2 不发 macOS**：workflow 矩阵不得出现 `macos-*`，S0002 不得承诺 macOS 支持。
- **I3 发布只在 tag**：PR 与分支 push 的流水线不得出现发布步骤（ADR 0009 I4）。
- **I4 发行名固定**：`fcmd` 这个发行名只在本 ADR 与 S0002 出现，不在代码里散落第二份。

## 方案

- `LICENSE` 放 MIT 全文；Cargo workspace 的 `[workspace.package].license` 由三个 crate 继承。
- `pyproject.toml` 使用 `license = "MIT"` 与 `license-files = ["LICENSE"]`；maturin 打进 wheel。
- GitHub release workflow 只保留 `ubuntu-22.04` 与 `windows-latest`；publish job 在 tag 上发布本工作流产出的
  三类 wheel（`win_amd64` / `aarch64` / `musllinux`），Linux x86_64 wheel 与 sdist 由 CNB 发布（ADR 0009）。
- README 第一屏写明平台与安装方式，发布后用真实 `uvx fcmd` 校准，避免用户按文档踩空。

### 兼容与迁移

无历史包需要迁移。开 PyPI 的路径已定：在 CNB 密钥仓库放 `PYPI_TOKEN` 并由发版流水线 `imports`，
推 `v*` tag 即发布；不改代码与 wheel 名（ADR 0009）。

### 边界与例外

- 交叉构建的 aarch64 / musllinux wheel 属于后续扩展，见 [ADR 0006](0006-distribution-artifacts-sdist-and-cross-wheels.md)；本 ADR 只锁定「Windows + Linux」这条大边界。
- 独立二进制的签名与安装器不在本 ADR 范围。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| 元数据 | wheel 内 `License-Expression: MIT`、`License-File: LICENSE` | `make wheel-smoke` 后检查 `dist/*.whl` |
| 构建 | Windows / Linux 矩阵不出现 macOS | `.github/workflows/release-wheels.yml` |
| 行为 | `fcmd --version` 与 README 口径一致 | `crates/fcmd-cli/tests/cli_e2e/main.rs` |
| 发布 | tag 触发后 PyPI 出现对应文件，PR / push 无发布动作 | 流水线记录（人工核对） |

## 分期

| 期 | 内容 | 风险 |
|---|---|---|
| **P0** | MIT、平台收敛、发布链路、README / S0002 口径 | 低：只改元数据与 CI 条件 |
| **P1** | 首个 `v*` tag 发布 0.1.0、补交叉平台 wheel | 中：首次发布不可撤回，需先自检产物与元数据 |

## 后果

- **正向**：许可与平台只有一个口径；PyPI 不会在开发期被误发；用户第一屏就知道能不能装。
- **负向**：没有 macOS wheel，macOS 用户只能源码构建（不在支持范围）；首发后版本号不可回退，只能 yank + patch。
- **风险与缓解**：`fcmd` 可能被抢注——发版前先占名；PyPI 发布不可覆盖——先在本机与 TestPyPI 演练。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P0 | 已落地 | `LICENSE`、`pyproject.toml`、`docs/specs/0002-distribution.md`、`.cnb.yml`（原 GitHub 工作流已按 ADR 0011 删除） | `scripts/ci/wheel-smoke.sh` | `b85da91` |

## 交接（会话结束更新）

- 当前阶段：P0 已完成；v0.1.0 与 v0.1.1 已发布到 PyPI（各两个 wheel），sdist 被 PyPI 的文件名墓碑挡住，暂只随 CNB Release 提供
- 已完成：MIT 三处元数据、Win/Linux 矩阵、tag 触发的发布链路、文档口径
- 下一步：接 GitHub 仓库补 aarch64 / musllinux wheel；换一个没被占用的版本号再试 sdist
- 已知坑：发布前 `uvx fcmd` 找不到包，本地验证要用 `uvx --from ./dist/<wheel> fcmd`；PyPI 同版本不能覆盖，
  且**文件名一旦用过（即使文件被删除）也不能复用**