# ADR 0006: 分发产物扩展为 sdist + 四类 wheel

Status: Accepted
Date: 2026-12-14
Related: `scripts/ci/build-sdist.sh`、`.github/workflows/release-wheels.yml`、[S0002](../specs/0002-distribution.md)、[ADR 0003](0003-license-platform-and-pypi-timing.md)

## 背景

P0 只产两个 wheel：`win_amd64` 与 `manylinux_2_34_x86_64`（最初按 2_17 规划，因 CNB 无 Docker
改为接受 2.34，见 [ADR 0010](0010-glibc-baseline-2-34.md)）。这覆盖了大多数 Win + Linux 用户，
但还有两类人装不上：arm64 Linux（云厂商 ARM 实例、树莓派 64 位）与 Alpine（musl）。
PyPI 上如果没有对应 wheel，他们只能从源码构建，而源码构建需要 Rust 工具链。

同时，PyPI 的源码包（sdist）是审阅与合规的入口：只有 wheel 时，用户无法确认包里到底有什么。
sdist 也能验证「Python shim + PyO3 壳 + Cargo 源」在同一条构建链上是否自洽。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | 是否产 sdist | 产，用 `maturin sdist`，作为源码审阅与完整性入口 | PyPI 最佳实践；可验证 `uvx --from *.tar.gz` 路径 | 只发 wheel：源码不可审阅；手写 tarball：容易漏文件 | `scripts/ci/build-sdist.sh` |
| D2 | sdist 内容校验 | 构建后必须存在 `LICENSE`、`README.md`、`pyproject.toml`、`Cargo.toml`、`Cargo.lock`、Python shim、`crates/fcmd-py/src/lib.rs` | 少任何一个，用户拿到都不可构建或不可合规 | 只信 maturin：默认包含集随版本变化，必须显式断言 | 同上 |
| D3 | wheel 矩阵 | 四类：Windows x64、Linux glibc x86_64、Linux glibc aarch64、Linux musl x86_64 | 覆盖 Win + Linux 的主流 CPU 与 libc；不引入 macOS | 只保留两类：arm/Alpine 用户装不上；加 macOS：用户明确不要 | `.github/workflows/release-wheels.yml` |
| D4 | 交叉构建方式 | 在 x86_64 runner 上交叉编译 aarch64 与 musl，不新增原生 runner | GitHub 的 arm64 runner 可用性与成本不适合当前阶段；交叉工具链已可用 | 自建 arm runner：维护成本高；只在本地构建：不可复现 | 同上 |
| D5 | 交叉 wheel 验证 | 只校验 wheel 标签，不在 CI 安装执行；首次发版人工在 arm64 / Alpine 实机验证 | CI 的 x86_64 环境无法执行 arm wheel；musl wheel 在 glibc 环境装上也证明不了可用 | 声称「CI 已通过 = 已支持」：不真实；直接跳过校验：标签错了也不知道 | 同上 |
| D6 | 构建环境 | musllinux 必须走 maturin 官方 manylinux/musllinux 容器，不用本机 `musl-gcc` | 本机链接容易把 glibc 的 `libgcc_s` 带进去 | 本机 `musl-gcc`：已实测污染，见下 | `docs/releasing.md` |

## 不变量

- **I1 sdist 自包含**：解包后只靠包内文件就能构建，不引用仓库外路径。
- **I2 标签匹配**：aarch64 wheel 必须是 `manylinux_2_17_aarch64`，musl wheel 必须是 `musllinux_1_2_x86_64`；
  CI 的 `Check wheel tag` 不匹配即失败。
- **I3 未验证不宣称**：没有实机验证的产物只能写「CI 已构建」，不能写「已支持」。
- **I4 发布仍只在 tag**：扩展产物不改变发布触发面（ADR 0009 I4）；sdist 随 CNB 的 Linux 组一起发布。

## 方案

```text
make sdist
  → scripts/ci/build-sdist.sh
  → maturin sdist
  → 校验必需文件
  → dist/fcmd-0.1.0.tar.gz

GitHub release-wheels.yml
  ├─ windows-latest        x86_64-pc-windows-msvc      smoke=true
  ├─ ubuntu-22.04          x86_64-unknown-linux-gnu    smoke=true
  ├─ ubuntu-22.04          aarch64-unknown-linux-gnu   smoke=false，校验 manylinux_2_17_aarch64
  └─ ubuntu-22.04          x86_64-unknown-linux-musl   smoke=false，校验 musllinux_1_2_x86_64
```

### 兼容与迁移

已有两类 wheel 名称与平台标签不变；新增产物不替换旧产物。sdist 是新增文件，不影响 `uvx fcmd`。

### 边界与例外

- **已知缺口（必须保留）**：aarch64 与 musllinux 尚未在真实 arm64 / Alpine 机器上安装执行；
  CI 只证明「能构建、标签对」。首次发版必须人工验证并回填 `docs/releases/`。
- 本地 WSL 曾尝试 `musl-gcc` 构建：装 `musl-tools` / `patchelf`、给 musl 链接器补 `libgcc_s.so.1` 后能出包，
  但 `readelf` 显示包内 `libgcc_s-*.so.1` 依赖 `libc.so.6` 与 `ld-linux-x86-64.so.2`，是 glibc 污染，
  Alpine 不可用；`dist-musl` 已删除，未提交。这条死路写在这里，防止下次重复尝试。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| sdist | 构建成功、七个必需文件齐全、23 KB 量级 | `scripts/ci/build-sdist.sh` |
| sdist | `uvx --from dist/*.tar.gz fcmd --version` | 本地实测（已通过） |
| wheel | Windows / glibc x64 安装并跑 `--version` / `tools` | `scripts/ci/wheel-smoke.sh` |
| 交叉 wheel | 标签断言，不执行 | `.github/workflows/release-wheels.yml` |
| 实机 | arm64 Linux / Alpine 安装执行 | 首次发版人工，待补 |
| 语法 | workflow YAML 可解析 | `yamllint -d relaxed` |

## 分期

| 期 | 内容 | 风险 |
|---|---|---|
| **P1a** | sdist 构建、内容校验、uvx 验证 | 低：已实测通过 |
| **P1b** | aarch64 / musllinux 交叉 wheel、标签校验 | 中：交叉工具链与容器行为可能随 runner 变化 |
| **P1c** | arm64 / Alpine 实机验证、回填发布记录 | 中：没有实机就只能保持「未验证」 |

## 后果

- **正向**：四类平台有 wheel；sdist 可审阅；标签错误会在 CI 暴露。
- **负向**：矩阵从 2 个 job 增到 4 个，CI 时间与维护面增加；交叉 wheel 仍不能证明运行时可用的。
- **风险与缓解**：musllinux 产物的 glibc 污染是已知坑——只信 maturin 容器，构建后用 `readelf` 抽查依赖。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P1a | 已落地 | `scripts/ci/build-sdist.sh` | `scripts/ci/build-sdist.sh` | `6da4eb4` |
| P1b | 进行中 | `.github/workflows/release-wheels.yml` | 标签断言 + 首次发版实机验证 | `f9af2fd` |
| P1c | 未开始 | `docs/releases/` | arm64 / Alpine 人工验证 | 未提交 |

## 交接（会话结束更新）

- 当前阶段：sdist 已完成；交叉 wheel 已接入 CI，等待实机验证
- 已完成：sdist 构建与内容断言、四类 wheel 矩阵、标签校验、musl 死路记录
- 下一步：首次发版在 arm64 Linux 与 Alpine 各装一次，记录到 `docs/releases/`，再把 P1b/P1c 标为已落地
- 已知坑：本机 `musl-gcc` 会带 glibc；交叉 wheel 不能在 x86_64 CI 里执行；`maturin build` 不清理 `dist/` 会混旧 wheel