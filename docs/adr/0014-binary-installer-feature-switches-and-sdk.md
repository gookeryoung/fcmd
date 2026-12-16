# ADR 0014: 独立二进制安装器、工具级 feature 开关与可选 SDK

Status: Implemented
Date: 2026-12-14
Related: `Cargo.toml`、`crates/fcmd-cli/src/lib.rs`、`crates/fcmd-cli/src/tools/mod.rs`、`crates/fcmd-cli/src/registry.rs`、`crates/fcmd-py/src/lib.rs`、`python/fcmd/`、`scripts/ci/`、[S0002](../specs/0002-distribution.md)、[ADR 0001](0001-toolkit-architecture-and-distribution.md)、[ADR 0011](0011-release-only-on-cnb.md)、[ADR 0013](0013-version-and-build-consistency.md)、[ADR 0022](0022-windows-cross-compile.md)

> 2026-12-16 补充：Windows 二进制改为 CNB `release-windows` 交叉编译并用 Wine 冒烟，见
> [ADR 0022](0022-windows-cross-compile.md)；安装器、feature 开关与 SDK 决策不变。

## 背景

ADR 0001 的 P2 原本包含三件事：独立二进制安装器（签名）、工具级 feature 开关（裁剪体积）、可选 SDK 增强。P1 收口后 P2 仍未开始；继续留在 0001 会让一份已完成的架构 ADR 长期挂着未开始分期。本 ADR 接住这三件事，0001 只保留 D1–D5 与已落地分期。

当前事实：

- `README.md` 说「也可以装成独立二进制」，但仓库只提供 `cargo build --release -p fcmd-cli`；没有安装器、校验文件、签名或 PATH 集成（`docs/specs/0002-distribution.md:30`）。
- 独立二进制启动约 18 ms，wheel console script 约 66 ms（ADR 0001 风险段）；对不想装 Python 或 Rust 的用户，二进制是更短的路径。
- 当前 binary 与 wheel 都编译全部工具；工具面增长后，体积与依赖面同步增长，但没有裁剪手段。
- `import fcmd` 目前只暴露 `main` 与 `__version__`，没有面向脚本的稳定返回结构。

本 ADR 只定方案与边界，不实现；Status 保持 `Proposed`，待评审后再排期。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | 拆分与顺序 | 三个交付独立评审，按安装器 → feature 开关 → SDK 推进；不捆成一次发布 | 风险类型不同：分发与签名、编译矩阵、API 契约；分开回滚粒度更细 | 一次做完：签名与 feature 组合同时爆炸，出问题难定位；只做安装器：体积与 SDK 问题继续堆积 | 本 ADR 的分期表 |
| D2 | 安装器形态 | 用户级归档 + 安装脚本：Windows 用 zip + `install.ps1`，Linux 用 tar.gz + `install.sh`；装到 `%LOCALAPPDATA%\fcmd\bin` / `~/.local/bin`，不要求管理员或 root；提供卸载脚本 | P0 不引入 MSI / deb / rpm 的打包与签名矩阵；脚本可审计、可回滚 | 首发 MSI / deb / rpm：多套打包器与签名链；curl 管道安装：无法先校验；`cargo install`：要求 Rust 工具链 | `scripts/install.ps1`、`scripts/install.sh`、`docs/install.md` |
| D3 | 完整性与签名 | 发布 `SHA256SUMS` + minisign 分离签名；安装脚本内置公钥，先验签再解包；Windows Authenticode 作为后续增强，不阻塞 P0 | minisign 跨平台、密钥轻、脚本可内置公钥；只有 SHA-256 不能证明来源 | 只发 SHA-256：可被同源替换；cosign keyless：依赖 OIDC 身份与额外基础设施；GPG：密钥分发与 UX 成本高；必须 EV 证书：采购周期拖住 P0 | `scripts/ci/sign.sh`、`scripts/ci/verify-signature.sh`、`docs/install.md` |
| D4 | 工具级 feature 开关 | 按工具拆 Cargo feature（`tool-<name>`），`default = ["full"]`；wheel 始终 `full`；独立二进制可 `--no-default-features` 裁剪；`fcmd tools` 只列编译进来的工具 | wheel 的 `uvx` 承诺是全量；二进制用户可按需裁剪；clap 树天然反映编译集 | 运行时插件：ABI 与安全面（ADR 0001 D5）；每工具一个二进制：入口分裂（D1）；wheel 也裁剪：`uvx fcmd` 行为随构建而变 | `Cargo.toml`、`crates/fcmd-cli/src/lib.rs`、`crates/fcmd-cli/src/tools/mod.rs`、`crates/fcmd-cli/src/registry.rs` |
| D5 | 可选 SDK | 不新增发行包；在同一 wheel 内提供 `fcmd.api` 命名空间，薄封装稳定的 `--json` 契约；具体函数签名在 P2 启动时评审 | 一个发行包（D1）；SDK 只做调用与类型转换，不复制业务逻辑（H4） | 独立 `fcmd-sdk` 包：版本矩阵与分发成本；Python 重写工具：两套实现必漂；直接暴露内部 Rust 类型：契约不稳 | `python/fcmd/api.py`、`crates/fcmd-py/src/lib.rs` |
| D6 | 版本与同源 | 安装器、二进制、wheel 同一 tag / commit；`--version` 与 JSON 契约一致；H3 继续适用 | ADR 0013 已把版本单源与同源门禁化；安装器不能成为第二条版本线 | 安装器独立版本：用户无法判断兼容性；二进制单独构建：同源回归 | `scripts/ci/build-wheel.sh`、`scripts/ci/installer-smoke.sh` |

## 不变量

- **I1 先验签后安装**：校验和或签名失败必须停止，不得解包或写 PATH；安装脚本不得使用未校验的远程内容。
- **I2 用户级安装**：默认不要求管理员或 root；PATH 改动必须显式、可逆，并提供卸载路径。
- **I3 wheel 始终全量**：`uvx fcmd` 默认包含全部工具；feature 开关只作用于独立二进制。
- **I4 索引即编译集**：`fcmd tools` 仍由 clap 命令树生成；被裁掉的工具不出现，不能留下空条目或第二份清单。
- **I5 SDK 不含业务逻辑**：`fcmd.api` 只调用同一套 Rust 实现或稳定 JSON 契约，不在 Python 侧重写工具。
- **I6 版本同源**：安装器、二进制与 wheel 来自同一 tag / commit；版本与同源门禁继续适用。

## 方案

### 安装器（P0）

产物与安装路径：

- Windows：`fcmd-<version>-x86_64-pc-windows-msvc.zip`，解包后是 `fcmd.exe`、`README.md`、`LICENSE`。
- Linux：`fcmd-<version>-x86_64-unknown-linux-gnu.tar.gz`，解包后是 `fcmd`、`README.md`、`LICENSE`。
- 安装目录：Windows `%LOCALAPPDATA%\fcmd\bin`，Linux `~/.local/bin`；卸载脚本删除二进制与安装目录，不碰 `$FCMD_HOME`。

发布附件还包括 `SHA256SUMS`、`SHA256SUMS.minisig`。安装脚本内置 minisign 公钥，先验证签名与校验和，再解包；任何一步失败都退出非零，不写入半成品。

### feature 开关（P1）

- 每个工具一个 feature：`tool-doctor`、`tool-hash`、`tool-json`、`tool-wc`、`tool-config`、`tool-completions`；`tool-tools` 始终开启。
- `default = ["full"]`，`full` 聚合全部工具；wheel 构建显式 `--features full`，不随宿主机默认值变化。
- `Commands` 枚举、`tools/mod.rs` 的模块声明、`registry.rs` 的分类表使用同一组 `#[cfg(feature = ...)]`；漏一处会被默认与最小两种构建的测试挡住。
- 最小示例：`cargo build --release --no-default-features --features tool-hash,tool-tools`，构建出的 `fcmd tools` 只列 `hash` 与 `tools`。

### SDK（P2）

- 在现有 wheel 内增加 `fcmd.api`，不新增发行包；先覆盖 `hash`、`json`、`wc` 等稳定工具。
- API 只消费 `--json` 契约，返回结构化结果；错误映射沿用退出码与 `error.kind`，不定义第二套异常体系。
- 具体函数签名、同步/异步边界与是否复用 `fcmd_cli::run` 在 P2 启动时单独评审；本 ADR 只锁定「同一发行包、不复制业务逻辑」。

### 兼容与迁移

无现有安装器，无迁移。feature 开关是增量能力：默认 `full` 与当前行为一致；wheel 不变。SDK 是增量模块，不影响现有 `fcmd.main` 与 console script。

### 边界与例外

- 不承诺 macOS；P0 只覆盖 Windows x86_64 与 Linux x86_64，aarch64 安装器后续再加。
- 不做 GUI 安装器、不做自动更新；升级由用户重跑安装脚本完成。
- Windows Authenticode 需要代码签名证书；证书到位前只提供 minisign 签名，SmartScreen 提示按实际情况记录在安装文档。
- 不拆 per-tool 发行包；feature 开关只裁剪同一个 `fcmd` 二进制。

## 实现注记（2026-12-14）

- 签名文件沿用现有清单命名：`SHA256SUMS.txt.minisig` / `SHA256SUMS-windows.txt.minisig`，
  不另起 `SHA256SUMS.minisig`；签名对象仍是完整清单，安装器先验签再信任清单里的文件名。
- `tool-tools` 是 no-op feature：`tools` 命令始终编译（I4），保留该 feature 只为让最小构建的
  `--features tool-hash,tool-tools` 与工具名一一对应。`adr`（ADR 0015）同样始终编译，没有
  `tool-adr` 开关；它是治理入口，裁剪掉会让 `fcmd adr check` 在最小二进制里失效。
- Windows 安装器不分发 minisign：缺失时给出 `winget install --id jedisct1.minisign -e` 并退出，
  不引入未经校验的第三方二进制。
- 发布密钥为 Ed25519（minisign 2.x 生成时必须 `-E`，否则默认是 SLH-DSA 与 `.minisig2`）。
  公钥在 `scripts/minisign.pub` 并内置到两个安装脚本；私钥只在 CNB 密钥仓库的 `MINISIGN_SECRET_KEY`，
  不入库（H9）。轮换步骤见 `docs/releasing.md` §0.1。
- `install.sh` 支持 `--base-url`（镜像 / 离线目录），生产默认只从 CNB Release 下载；
  验签在解包与写 PATH 之前完成。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| 安装器 | 校验和/签名失败即停止；安装、卸载、PATH 提示；`fcmd doctor` 可运行 | `scripts/ci/installer-smoke.sh` |
| feature | `full` 与最小构建都能编译；`fcmd tools` 只列编译集；wheel 始终全量 | `cargo check` 矩阵、`crates/fcmd-cli/tests/cli_e2e.rs` |
| SDK | `import fcmd.api`；成功与失败信封映射；不新增依赖 | `python/tests/test_api.py` |
| 文档 | 安装、升级、卸载命令可复制执行 | `docs/install.md`、`make doc-lint` |

## 分期

| 期 | 内容 | 风险 |
|---|---|---|
| **P0** | 安装器、校验和、minisign 签名、安装/卸载文档 | 中：签名密钥托管与 Windows SmartScreen 需要人工流程 |
| **P1** | 工具级 feature 开关、最小构建、索引与测试矩阵 | 中：feature 组合多，容易漏 cfg 或让 wheel 意外变窄 |
| **P2** | `fcmd.api` 薄封装与稳定工具的 SDK 面 | 中：API 契约一旦发布就要长期兼容 |

## 后果

- **正向**：不装 Python/Rust 也能用；二进制可按需裁剪；脚本用户拿到结构化结果；分发仍只有一个 `fcmd`。
- **负向**：多一套安装器与签名维护；feature 组合增加测试矩阵；SDK 增加长期兼容面。
- **风险与缓解**：签名密钥丢失或泄露——离线保管、轮换预案写进发布文档；feature 漏 cfg——默认与最小两种构建都进 CI；SDK 契约漂移——只暴露 `--json` 已承诺字段。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P0 | 已落地 | `scripts/install.sh`、`scripts/install.ps1`、`scripts/ci/verify-signature.sh`、`crates/fcmd-cli/src/tools/release.rs`、`scripts/ci/installer-smoke.sh`、`docs/install.md` | `scripts/ci/installer-smoke.sh`（安装 / 卸载 / 三类拒绝路径） | 7bf222c |
| P1 | 已落地 | `crates/fcmd-cli/Cargo.toml`、`crates/fcmd-cli/src/lib.rs`、`crates/fcmd-cli/src/registry.rs`、`crates/fcmd-cli/src/tools/mod.rs`、`crates/fcmd-py/Cargo.toml`、`scripts/ci/check-features.sh` | `scripts/ci/check-features.sh`（四档构建，CI 每轮跑） | 1a484b5 |
| P2 | 已落地 | `python/fcmd/api.py`、`python/tests/test_api.py`、`scripts/ci/wheel-smoke.sh` | `python/tests/test_api.py`（8 例，stdlib unittest） | 8a90537 |

## 交接（会话结束更新）

- 当前阶段：P0 / P1 / P2 全部实现；S0001 / S0002 / README / 开发与发布文档已同步。
- 已完成：三档构建形态（wheel 全量、源码最小、独立二进制）、minisign 签名与两个安装器、
  `fcmd.api` 与 SDK 测试、CI stage、`make feature-matrix` / `make installer-smoke` 门禁。
- 下一步：① 把发布私钥写入 CNB 密钥仓库 `pypi.yml` 的 `MINISIGN_SECRET_KEY`（未配置时 `sign`
  stage 会让 tag 流水线变红，这是 I1 的预期行为）；② 下一个 tag 实跑 `binary → checksum → sign →
  installer-smoke`，并在 Windows 本机补发 zip 与 `SHA256SUMS-windows.txt`；③ 评估 Windows
  Authenticode 与 macOS / aarch64 二进制（不在本 ADR 范围）。
- 已知坑：minisign 2.x 默认 SLH-DSA，Ed25519 必须 `-E`，签名后缀也不同；Windows 机器需预装
  minisign；工具级 feature 要在 `Cargo.toml`、`lib.rs`、`registry.rs`、`tools/mod.rs` 四处同时加
  cfg，漏一处 `make feature-matrix` 会红；签名文件名为 `<清单>.minisig`。