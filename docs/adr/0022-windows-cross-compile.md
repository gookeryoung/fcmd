# ADR 0022: Windows 产物改为 CNB 交叉编译与 Wine 冒烟

Status: Implemented
Date: 2026-12-16
Related: `.cnb.yml`、`crates/fcmd-cli/src/tools/repo/release/mod.rs`、`scripts/ci/build-windows.sh`、`scripts/ci/windows-smoke.sh`、[S0002](../specs/0002-distribution.md)、[S0005](../specs/0005-tool-contracts-governance.md)、[ADR 0011](0011-release-only-on-cnb.md)、[ADR 0021](0021-pypi-single-writer.md)

## 背景

[ADR 0011](0011-release-only-on-cnb.md) 把 Windows wheel 与二进制留在维护者的 Windows 机器上补发：
当时 CNB 没有 Windows 节点，且认为 PyO3 的 `win_amd64` 需要 Windows 侧的 Python 导入库。
2026-12-16 用户要求「改造为交叉编译，避免本机编译。实现冒烟，然后迁移」。

现在的前提已经变化：

- 依赖全是纯 Rust：`Cargo.lock` 无 `cc` / `cmake` / OpenSSL 之类 native 构建依赖；
- PyO3 0.30 在 Windows 改用 `raw-dylib` 链接 `python3.dll`（`generate-import-lib` 已标记
  deprecated 且是空 feature，不再需要 `python3-dll-a` / `llvm-dlltool`）；`abi3-py310` 不需要目标解释器；
- maturin 1.9+ 内置 cargo-xwin 集成，能在 amd64 Linux 容器里产出 `x86_64-pc-windows-msvc` 目标的
  `win_amd64` wheel；`cargo xwin build` 可以产出同一目标的独立二进制；
- `publish()` 原先必须依赖 Windows 主机只是因为要构建与签名 Windows 附件；PyPI 单点写入本身与平台无关。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | Windows 构建归属 | 新增 CNB `release-windows` 流水线：wheel 与二进制都在 `cnb:arch:amd64` 的 bookworm 节点交叉编译；本机 `--publish` 不再编译、签名或上传 Release 附件 | 用户明确要求避免本机编译；纯 Rust 依赖 + 交叉工具链已成熟 | 保留本机补发：每次发版仍需 Windows 机器，用户明确否决；继续 `windows-gnu`：产物不是 MSVC ABI，不能沿用 msvc 标签 | `.cnb.yml`、`scripts/ci/build-windows.sh` |
| D2 | 交叉编译工具链 | `rust:1.100.0-bookworm` + apt `llvm` / `clang` / `lld` / `zip`（bookworm 的 `clang` 包没有 `clang-cl` 文件，脚本用同名 symlink 让 `clang` 以 MSVC 兼容模式运行）+ `rustup target add x86_64-pc-windows-msvc` + 固定版本 `cargo-xwin 0.25.0` + `uvx maturin>=1.9,<2.0`；交叉构建不注入宿主 `PYO3_PYTHON` | maturin 内置 xwin；pyo3 raw-dylib 不需导入库 | 自行拼 lld-link 与 SDK 路径：重复 cargo-xwin 的维护面；用本机 Visual Studio 工具链：违背避免本机编译 | `scripts/ci/build-windows.sh`、`crates/fcmd-cli/src/tools/repo/release/mod.rs` |
| D3 | 产物标签与打包 | 目标三元组原样为 `x86_64-pc-windows-msvc`，wheel 标签 `win_amd64`；Linux 侧用 `zip -j` 把 `fcmd.exe` / `README.md` / `LICENSE` 平铺到归档根，布局与 Windows 上 `Compress-Archive` 一致 | 产物真为 MSVC ABI，不是改名冒充（ADR 0011 I2）；安装器按归档根找 `fcmd.exe` | 手工改 gnu 产物的文件名：违反 H11 / ADR 0011 I2；沿用 PowerShell 打包：Linux 节点没有 PowerShell | `release.rs` 的 `build_wheel` / `build_binary` |
| D4 | 跨平台冒烟 | `release-windows` 增加 `smoke` stage（`debian:trixie` 的 Wine 10，bookworm 的 Wine 8 缺 `bcryptprimitives.dll`）：Wine + Windows embeddable Python 3.10.11，核对 PE32+ x86-64、wheel 标签、import、`python -m fcmd`、`tools --json` 全集、`fcmd.api`，并做 17 组 binary/wheel 同源对照；不过就不签名、不上传 | 交叉产物必须证明「装得上、跑得动、与二进制同源」（H3）；Python 3.10 是 abi3 最低版本；Rust 1.100 / getrandom 0.3 产物的静态导入需要 Windows 10+ 的 `bcryptprimitives.dll` | 只检查文件结构：挡不住缺 DLL 导入与运行期差异；只靠真实 Windows 人工：每版都要人、无法挡回归 | `scripts/ci/windows-smoke.sh`、`.cnb.yml` |
| D5 | 本机 `--publish` | 只做 PyPI 单写者：等 15 个附件齐 → 取回 Release 上的 11 个文件 → 按四份 `SHA256SUMS*.txt` 校验 → 一次 `uv publish` 5 个文件 → 回查 PyPI；无 PyPI 凭据时只核对 Release 附件并跳过 `collect` / `pypi` / `verify`；不再要求 Windows 或 minisign | 保留 ADR 0021 的「半个版本不上 PyPI」；去掉本机构建依赖 | 让 CNB 直接写 PyPI：ADR 0021 已否决（多流水线竞态会把版本发成半个） | `release.rs` 的 `publish` / `publish_steps_planned` |
| D6 | `--ci` 接口 | 新增隐藏参数 `--target TRIPLE`，用于 `--ci wheel` 与 `--ci binary`；缺省仍取 host triple，本机 `make wheel` / `make binary` 与其他流水线行为不变 | 交叉目标需要显式传入，同时不破坏既有本机构建 | 为 Windows 单开 `--ci windows-wheel` 等阶段名：参数面与阶段名重复 | `release.rs` 的 `ReleaseArgs` / `build_wheel` / `build_binary` / `run_ci` |

## 不变量

- **I1 Windows 产物只由 CNB 产出**：tag 发版路径下，`win_amd64` wheel 与 `x86_64-pc-windows-msvc.zip`
  由 `release-windows` 交叉编译；本机 `--publish` 不编译任何产物。
- **I2 标签真实**：wheel 标签 `win_amd64`、归档名 `x86_64-pc-windows-msvc` 对应真实 MSVC 目标，
  不用 `windows-gnu` 改名冒充；PE 头断言为 PE32+ x86-64。
- **I3 冒烟不过不发布**：`smoke` stage 失败则后续 `checksum` / `sign` / `upload-release-assets` 不会执行；
  `verify-windows` 回查 Release 必须恰好含 wheel、zip、`SHA256SUMS-windows.txt` 与 `.minisig` 四个附件。
- **I4 本机发布无编译**：`--publish` 只等附件齐、取回、校验并一次性写 PyPI；不调用 maturin / cargo / minisign，
  也不上传 Release 附件；仅 ADR 0038 的显式恢复开关 `--republish-assets` / `--ci upload-assets` 可按已校验的 `dist/` 幂等补传。
  不上传 Release 附件。
- **I5 PyPI 单点写入不变**（ADR 0021）：四条流水线只出 Release 附件，PyPI 仍只由本机写一次。
- **I6 不依赖 GitHub**：发版仍只走 CNB（ADR 0011 I1）。

## 方案

### `release-windows` 流水线

| stage | 内容 |
| --- | --- |
| `build` | `scripts/ci/build-windows.sh`：apt 装 `llvm` / `clang` / `lld` / `zip`（缺 `clang-cl` 时把 `clang` symlink 为 `clang-cl`），`rustup target add x86_64-pc-windows-msvc`，装 `cargo-xwin 0.25.0` 与 `uv`；先 `cargo build --release -p fcmd-cli` 得到宿主 fcmd，再执行 `fcmd release --ci wheel --target x86_64-pc-windows-msvc --expected win_amd64` 与 `fcmd release --ci binary --target x86_64-pc-windows-msvc` |
| `smoke` | `debian:trixie` 镜像：apt 装 `ca-certificates` / `curl` / `file` / `python3` / `unzip` / `wine64`（Wine 10 提供 `bcryptprimitives.dll`）；`scripts/ci/windows-smoke.sh` 用 Wine + Windows embeddable Python 3.10.11 跑 PE 头、wheel 标签、`import fcmd`、`python -m fcmd`、`tools --json` 全集、`fcmd.api` 与 17 组 binary/wheel 输出对照 |
| `checksum` | `fcmd release --ci checksum --sums SHA256SUMS-windows.txt`（只收本版本 wheel 与 zip） |
| `sign` | `fcmd release --ci sign --sums SHA256SUMS-windows.txt`（`MINISIGN_SECRET_KEY` 来自密钥仓库） |
| `wait-release` | `fcmd release --ci wait`（等 `release-linux` 建好 Release） |
| `upload-release-assets` | `./dist/*.whl`、`./dist/*.zip`、`./SHA256SUMS-windows.txt`、`./SHA256SUMS-windows.txt.minisig` |
| `verify-release-assets` | `fcmd release --ci verify-windows`（回查 4 个附件齐全） |

流水线挂在 `tag_push`，与 `release-linux` / `release-aarch64` / `release-musllinux` 并行；`imports` 与
`release-linux` 相同（只取 `MINISIGN_SECRET_KEY`，不含 `PYPI_TOKEN`）。

### 本机 `--publish`

```text
等 Release 15 个附件齐（≤30 分钟）→ 取回 11 个文件 → 按四份 SHA256SUMS 校验
→ uv publish --check-url 一次性上传 5 个文件 → 回查 PyPI
```

步骤 id 为 `collect` / `pypi` / `verify`；没有 PyPI 凭据时只核对 Release 附件，三步标 `Skipped`，
不轮询 PyPI。预检不再要求 Windows 主机或本机 minisign。

### 兼容与迁移

- CLI 新增的 `--target` 是隐藏参数，既有 `--ci wheel` / `--ci binary` 缺省行为不变；`--publish` 的
  CLI 形态、`--json` 信封与退出码不变，但语义改为「只发布 PyPI、不构建/签名/上传附件」。
- 本机开发仍可 `make wheel` / `make binary` 自测；发版不再依赖它们。
- v0.5.5 是首次全链路实跑，已通过：实测暴露并修复了 bookworm 缺 `clang-cl`、Debian `wine64` 不在
  PATH、`WINEPREFIX` 需绝对路径，以及 bookworm Wine 8 缺 `bcryptprimitives.dll`（冒烟镜像改用
  `debian:trixie` 的 Wine 10）；首个迁移版本已在真实 Windows 上复核 `make wheel-smoke` 与
  `install.ps1` 安装 / 运行 / 卸载。
- 回退路径：若交叉编译流水线在迁移版本上不可用，回退为 `git revert` 本 ADR 的改动恢复本机构建；
  不保留双轨默认路径（避免两套产物来源漂移）。

### 边界与例外

- Wine 冒烟是 Linux 上最接近真实 Windows 的自动检查，但不等价于真实 Windows 内核与系统组件；
  首次迁移版本做一次真机复核，之后的 CI 冒烟作为常态门禁。
- `cargo-xwin` 首次构建会从微软下载 MSVC CRT / Windows SDK；CNB 上该下载源的稳定性属于外部风险，
  失败时流水线红在 `build` stage，不会产出半套附件。
- Windows Authenticode 仍未接入（不变）；minisign 由 CNB 统一签完所有平台清单。

## 测试清单

- 单元（`crates/fcmd-cli/src/tools/repo/release/mod.rs`）：`publish_plan_waits_for_release_before_touching_pypi`（三步顺序与
  15 附件/5 文件文案）、`publish_without_pypi_credentials_skips_collect_publish_and_verify`、
  `cross_target_helpers_resolve_and_reject_unknown_triples`（`resolve_target` / `is_cross_compile` / `archive_spec`）。
- 脚本语法：`bash -n scripts/ci/build-windows.sh scripts/ci/windows-smoke.sh`。
- CI（v0.5.5 实跑通过，2026-12-16）：`release-windows` 的 `build` → `smoke` → `checksum` → `sign` →
  `wait-release` → `upload-release-assets` → `verify-release-assets` 全绿，Release 含 Windows 4 个附件；
  PyPI 一次性发布 5 个文件，`release --status` 退 0。
- 手动（v0.5.5 真机复核，2026-12-16）：真实 Windows 上 `make wheel-smoke` 通过（四路安装 + 8 个 SDK 测试 +
  17 组同源对照）；`install.ps1` 从 CNB Release 下载、校验、安装、运行 `fcmd 0.5.5` 并卸载通过；
  `uvx --from fcmd==0.5.5 fcmd --version` 输出 `fcmd 0.5.5`。
- 文档：`make doc-lint` + `make constraint-check` + `make adr-check`。

## 分期

| 期 | 内容 | 风险 |
|---|---|---|
| **P0** | `--target` 交叉构建、Linux zip 打包、`release-windows` 流水线、Wine 冒烟、本机 `--publish` 去编译、文档/规格/ADR 同步 | 中：首次实跑才能验证 cargo-xwin 下载源与 Wine 稳定性 |

## 后果

- **正向**：发版不再依赖维护者的 Windows 机器；Windows wheel 与二进制与其他平台一样可复现；
  `--publish` 退化为纯 PyPI 单点写入，可以在任意系统执行。
- **负向**：多一条流水线与一套交叉工具链（LLVM + cargo-xwin）；Wine 冒烟增加流水线时长（首次安装 Wine 与
  embeddable Python）。
- **风险与缓解**：cargo-xwin 下载失败 → 重跑流水线；Wine 冒烟对新版本 Python 行为差异敏感 →
  embeddable Python 版本固定在测试覆盖的最低 abi3 版本 3.10.11，并通过 `WINDOWS_PYTHON_URL` 可覆盖；
  交叉产物与真机差异 → 首个迁移版本真实 Windows 复核。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P0 | 已落地 | `.cnb.yml`、`scripts/ci/build-windows.sh`、`scripts/ci/windows-smoke.sh`、`crates/fcmd-cli/src/tools/repo/release/mod.rs` | `crates/fcmd-cli/src/tools/repo/release/mod.rs` 的 `mod tests` | `b71c81c` |
| P0 实跑修复 | 已落地 | `.cnb.yml`、`scripts/ci/build-windows.sh`、`scripts/ci/windows-smoke.sh` | v0.5.5 tag 实跑 + 真机 `make wheel-smoke` / `install.ps1` | `bb7e0e4` |

## 交接（会话结束更新）

- 当前阶段：P0 已落地并在 v0.5.5 实跑通过（`b71c81c` + 修复 `bb7e0e4`）；Release 15 个附件齐全，
  PyPI 5 个文件已发布，`release --status` 退 0
- 已复核：真实 Windows `make wheel-smoke`、`install.ps1` 安装/运行/卸载、PyPI `uvx --from fcmd==0.5.5`
- 下一步：后续发版按常态 `tag_push` 自动走 `release-windows`，无需本机编译或补传
- 已知坑：CNB 没有 Windows 节点，MSVC 目标依赖 cargo-xwin 下载微软 SDK；bookworm 的 `clang` 包没有
  `clang-cl`，需 symlink；bookworm 的 Wine 8 缺 `bcryptprimitives.dll`，冒烟改用 `debian:trixie` 的
  Wine 10；Debian 的 `wine64` 可执行文件在 `/usr/lib/wine/wine64` 不一定在 PATH，`WINEPREFIX` 必须是
  绝对路径；Wine 下给 embeddable Python 传多行/非 ASCII 的 `-c` 参数会被截断，SDK 检查改为临时脚本并
  输出 ASCII；`--publish` 不再构建 Windows 产物，别再用它补 Release 附件