# ADR 0010: Linux x86_64 的 glibc 基线定为 2.34

Status: Implemented
Date: 2026-12-14
Related: `.cnb.yml`、`.github/workflows/release-wheels.yml`、[S0002](../specs/0002-distribution.md)、[ADR 0003](0003-license-platform-and-pypi-timing.md)、[ADR 0006](0006-distribution-artifacts-sdist-and-cross-wheels.md)、[ADR 0009](0009-cnb-pypi-publishing.md)

## 背景

[ADR 0003](0003-license-platform-and-pypi-timing.md) D3 把平台边界写成「Linux x64（glibc 2.17+）」，
[ADR 0006](0006-distribution-artifacts-sdist-and-cross-wheels.md) 也按 `manylinux_2_17_x86_64` 规划 P0。

实际发 `v0.1.0` 时，CNB 在 `rust:1.100.0-bookworm` 上直接 `maturin build`，产出的标签是
`manylinux_2_34_x86_64`：bookworm 的 glibc 是 2.36，maturin 按构建机基线打标，不会自动降到 2.17。
要拿到 2.17 只有两条路：把构建塞进 maturin 的 manylinux 容器（需要 Docker，CNB 没有），
或者等 GitHub Actions 那份工作流接通（仓库还没接）。结果是**文档写 2.17、PyPI 上摆着 2.34**，
用户按 README 判断兼容性会踩坑。

2026-12-14 用户拍板：接受 2.34，不再为 2.17 单独维持一条产线。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | Linux x86_64 基线 | 唯一基线 `manylinux_2_34`（glibc 2.34+，约等于 Ubuntu 22.04 / Debian 12 及更新） | CNB 直连 bookworm 构建的天然产物；0.1.0 已按此发布 | 追 2.17：要么在 CNB 里跑 Docker（平台不提供），要么依赖尚未接通的 GitHub 产线，长期让文档与实物不一致 | `.cnb.yml`、`README.md`、[S0002](../specs/0002-distribution.md) |
| D2 | GitHub 的 x86_64 glibc 目标 | 删除 `x86_64-unknown-linux-gnu` / `manylinux: "2_17"` 这一项，不再产 2.17 wheel | 基线已定 2.34，2.17 产物没有对应的承诺，留着只会多一份没人验证的矩阵 | 保留 2.17 作为「加分项」：文件名不同虽可并存，但 CI 不装、文档不提，等于无人维护 | `.github/workflows/release-wheels.yml` |
| D3 | aarch64 / musllinux | 维持 `manylinux_2_17_aarch64` 与 `musllinux_1_2_x86_64`；它们是 maturin 容器的默认标签，尚未实机验证 | 改动面越小越好；P1 再统一抬基线 | 一次性全抬到 2.34：aarch64 没有对应 manylinux 容器标签，需要自建镜像 | `release-wheels.yml`、S0002 |
| D4 | 旧版本处理 | 不追溯：0.1.0 已有的 2.34 wheel 保留；从 0.1.1 起 README / S0002 / releasing 三处口径统一为 2.34 | 已发布文件不可改，重发只会制造混乱 | 撤回 0.1.0：PyPI 不支持删除后复用同名文件 | `docs/releases/v0.1.0.md`、`v0.1.1.md` |

## 不变量

- **I1 标签即承诺**：Linux x86_64 wheel 的标签必须是 `manylinux_2_34`（或更高兼容等级），
  不得出现「文档写 2.17、产物是 2.34」这类不一致；由 `scripts/ci/verify-release-assets.sh` 的标签检查兜底。
- **I2 三处一致**：`README.md`、`docs/specs/0002-distribution.md`、`docs/releasing.md` 对 Linux x86_64
  基线的表述必须相同，改一处必须同轮改另外两处。

## 方案

### 兼容与迁移

无破坏性变更：0.1.0 的用户本来就用 2.34 wheel，这次只是把文档改成事实。glibc 2.17–2.33 的机器
（Ubuntu 20.04、CentOS 7 等）装不上 wheel，需要 Rust 工具链从 sdist 构建——这一点在 README
与发版说明里写明。

### 边界与例外

- Windows 侧不受影响，仍是 `win_amd64`（Windows 10+）。
- aarch64 与 musllinux 的标签以 S0002 为准，未实机验证前不写进 README 的支持矩阵。

## 测试清单

- 手动：`make wheel` 后检查 `dist/*.whl` 文件名包含 `manylinux_2_34`；
- CI：`verify-release-assets.sh` 在 Release 附件回查时校验标签；
- 文档：`make doc-lint` + `make adr-check`。

## 分期

| 期 | 内容 | 风险 |
|---|---|---|
| **P0** | 文档与矩阵统一到 2.34；删除 GitHub 的 2.17 x86_64 目标；0.1.1 按此发布 | 低 |
| **P1** | aarch64 / musllinux 实机验证；需要时再讨论是否抬到 2.34 | 中 |

## 后果

- **正向**：文档与 PyPI 实物一致；少一条未接通的构建路径；发版时不用再解释「为什么是 2.34」。
- **负向**：Ubuntu 20.04 / CentOS 7 用户没有现成 wheel，只能从 sdist 构建（需要 Rust）。
- **风险与缓解**：老发行版用户反馈装不上时，再补一条 manylinux 2.17 产线（GitHub 或自建容器），
  届时应新建 ADR 而不是悄悄改口径。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P0 | 已落地 | `README.md`、`docs/specs/0002-distribution.md`、`.cnb.yml`（原 GitHub 工作流已按 ADR 0011 删除） | `scripts/ci/verify-release-assets.sh` | `d08d549` |

## 交接（会话结束更新）

- 当前阶段：P0 已落地，0.1.1 按 2.34 发布
- 已完成：口径统一与矩阵收窄
- 下一步：aarch64 / musllinux 实机验证；观察老发行版用户反馈
- 已知坑：CNB 没有 Docker，无法在流水线里跑 maturin 的 manylinux 容器；要 2.17 只能换产线