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
| D3 | 平台边界 | Windows 10+ x64 与 Linux x64（glibc 2.17+）；不产 macOS wheel | 用户指定；PyO3 产物平台原生，多一个平台就多一套 runner 与验证成本 | macOS universal2：需要额外 runner、公证与实机验证；Windows 7 / 32 位：用户量小、工具链不再支持 | `docs/specs/0002-distribution.md` |
| D4 | PyPI 发布时机 | 开发期默认关闭；仓库变量 `PUBLISH_PYPI=true` 才发布 | 用户要求「开发后再推」；早期 API 与发行名还可能调整 | 立即发布：版本一旦上传不可覆盖，早期改名会污染索引；永不发布：`uvx` 路径无法验证 | `.github/workflows/release-wheels.yml` |
| D5 | 发行名 | `fcmd`，命令名同为 `fcmd` | 项目按 [ADR 0008](0008-rename-project-to-fcmd.md) 定名 `fcmd`，发行名与命令名统一；原名 `crab` 在 PyPI 已被占用 | 保留一个不同的发行名：`uvx` 每次都要 `--from`；发布到私有索引：用户拿不到 | `pyproject.toml`、`README.md` |

## 不变量

- **I1 许可一致**：`LICENSE`、Cargo `license`、pyproject `license` 三处必须同时是 MIT，任何一处缺失即失败。
- **I2 不发 macOS**：workflow 矩阵不得出现 `macos-*`，S0002 不得承诺 macOS 支持。
- **I3 发布需显式开关**：仓库变量不是 `PUBLISH_PYPI=true` 时，publish job 必须跳过，不能靠「忘了关」。
- **I4 发行名固定**：`fcmd` 这个发行名只在本 ADR 与 S0002 出现，不在代码里散落第二份。

## 方案

- `LICENSE` 放 MIT 全文；Cargo workspace 的 `[workspace.package].license` 由三个 crate 继承。
- `pyproject.toml` 使用 `license = "MIT"` 与 `license-files = ["LICENSE"]`；maturin 打进 wheel。
- GitHub release workflow 只保留 `ubuntu-22.04` 与 `windows-latest`；publish job 条件为
  `startsWith(github.ref, 'refs/tags/') && vars.PUBLISH_PYPI == 'true'`。
- README 第一屏写明平台与「P0 尚未发布 PyPI」，避免用户按 `uvx fcmd` 直接踩空。

### 兼容与迁移

无历史包需要迁移。将来若要开 PyPI：在 PyPI 配置 Trusted Publishing、把仓库变量设为 `PUBLISH_PYPI=true`、推 `v*` tag；
不改代码与 wheel 名。

### 边界与例外

- 交叉构建的 aarch64 / musllinux wheel 属于后续扩展，见 [ADR 0006](0006-distribution-artifacts-sdist-and-cross-wheels.md)；本 ADR 只锁定「Windows + Linux」这条大边界。
- 独立二进制的签名与安装器不在本 ADR 范围。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| 元数据 | wheel 内 `License-Expression: MIT`、`License-File: LICENSE` | `make wheel-smoke` 后检查 `dist/*.whl` |
| 构建 | Windows / Linux 矩阵不出现 macOS | `.github/workflows/release-wheels.yml` |
| 行为 | `fcmd --version` 与 README 口径一致 | `crates/fcmd-cli/tests/cli_e2e.rs` |
| 发布 | 未设 `PUBLISH_PYPI` 时 publish 跳过 | GitHub Actions 运行记录（人工核对） |

## 分期

| 期 | 内容 | 风险 |
|---|---|---|
| **P0** | MIT、平台收敛、PyPI 开关、README / S0002 口径 | 低：只改元数据与 CI 条件 |
| **P1** | 开发完成后打开 PyPI、补交叉平台 wheel | 中：首次发布不可撤回，需先占名与演练 |

## 后果

- **正向**：许可与平台只有一个口径；PyPI 不会在开发期被误发；用户第一屏就知道能不能装。
- **负向**：没有 macOS wheel，macOS 用户只能源码构建（不在支持范围）；发布前多一步人工开关。
- **风险与缓解**：`fcmd` 可能被抢注——发版前先占名；PyPI 发布不可覆盖——先在本机与 TestPyPI 演练。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P0 | 已落地 | `LICENSE`、`pyproject.toml`、`.github/workflows/release-wheels.yml`、`docs/specs/0002-distribution.md` | `scripts/ci/wheel-smoke.sh` | `b85da91` |

## 交接（会话结束更新）

- 当前阶段：P0 已完成，PyPI 发布保持关闭
- 已完成：MIT 三处元数据、Win/Linux 矩阵、`PUBLISH_PYPI` 开关、文档口径
- 下一步：开发完成后配置 Trusted Publishing 并打开开关；不改发行名
- 已知坑：P0 尚未发布 PyPI，`uvx fcmd` 现在会找不到包，本地验证要用 `uvx --from ./dist/<wheel> fcmd`；PyPI 同版本不能覆盖