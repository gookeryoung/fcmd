# S0002 分发与版本

规格编号：S0002
来源代码：`pyproject.toml`、`Cargo.toml`、`crates/fcmd-py/src/lib.rs`、`python/fcmd/`
最后核对：2026-12-16
相关 ADR：[ADR 0001](../adr/0001-toolkit-architecture-and-distribution.md) D2 / D3、[ADR 0003](../adr/0003-license-platform-and-pypi-timing.md)、[ADR 0006](../adr/0006-distribution-artifacts-sdist-and-cross-wheels.md)、[ADR 0007](../adr/0007-dependency-audit-cargo-audit.md)、[ADR 0008](../adr/0008-rename-project-to-fcmd.md)、[ADR 0009](../adr/0009-cnb-pypi-publishing.md)、[ADR 0011](../adr/0011-release-only-on-cnb.md)、[ADR 0013](../adr/0013-version-and-build-consistency.md)、[ADR 0014](../adr/0014-binary-installer-feature-switches-and-sdk.md)、[ADR 0021](../adr/0021-pypi-single-writer.md)、[ADR 0022](../adr/0022-windows-cross-compile.md)、[ADR 0038](../adr/0038-release-installer-assets-and-wslman.md)
相关约束：H1、H2、H3、H10

> 这份规格描述「用户怎么装到 fcmd、装到的是什么」。发布步骤是操作指南，见 `docs/releasing.md`。

## 三个名字

| 名字 | 值 | 出现在哪里 |
| --- | --- | --- |
| 发行名 | `fcmd` | PyPI、`pip install`、`uvx` |
| 命令名 | `fcmd` | 终端、`[project.scripts]` |
| 导入名 | `fcmd` | `import fcmd`、`python -m fcmd` |

三个名字相同，`uvx fcmd <工具>` 一条命令即可，不需要 `--from`。
改名原因见 [ADR 0008](../adr/0008-rename-project-to-fcmd.md)：原名 `crab` 在 PyPI 已被占用。

## 安装形态

| 形态 | 命令 | 运行时 |
| --- | --- | --- |
| 临时调用（推荐） | `uvx fcmd <工具>` | uv 缓存目录，随用随弃 |
| 长期安装 | `uv tool install fcmd` | `~/.local/bin/fcmd`（uv 管理） |
| 项目依赖 | `uv add --dev fcmd` | 项目 `.venv` |
| 本地 wheel | `uvx --from ./dist/fcmd-<ver>-cp310-abi3-<plat>.whl fcmd` | 同临时调用 |
| 独立二进制（Release） | `install.ps1` / `install.sh`（见 [install.md](../install.md)） | `%LOCALAPPDATA%\fcmd\bin` / `~/.local/bin`，无 Python |
| 本机构建二进制 | `cargo build --release -p fcmd-cli` | `target/release/fcmd`，开发用 |

## 独立二进制与安装器

P0 只覆盖 Windows x86_64 与 Linux x86_64（glibc），不提供 macOS / aarch64 安装器（ADR 0014）。

| 平台 | 归档 | 安装目录 | 安装入口 |
| --- | --- | --- | --- |
| Windows | `fcmd-<version>-x86_64-pc-windows-msvc.zip` | `%LOCALAPPDATA%\fcmd\bin` | `scripts/install.ps1` |
| Linux | `fcmd-<version>-x86_64-unknown-linux-gnu.tar.gz` | `~/.local/bin` | `scripts/install.sh` |

发布附件还包含按平台的 `SHA256SUMS*.txt` 与 `<清单文件名>.minisig`。安装器内置 Ed25519 公钥：
先验签、再校验归档哈希，任何一步失败都以非零退出且不写半成品；安装不要求管理员，PATH 只提示不代改，
卸载只删二进制与空安装目录，不碰 `$FCMD_HOME`。手动验签与平台限制见 [install.md](../install.md)。

Windows Authenticode 尚未接入，SmartScreen 提示按安装文档处理；它不阻塞 P0（ADR 0014 边界）。

## wheel 矩阵

abi3（`abi3-py310`）让一个 wheel 覆盖 Python 3.10+，每个平台一份：

| 平台标签 | 产出环境 | 状态 |
| --- | --- | --- |
| `win_amd64` | CNB `release-windows`（Linux 节点交叉编译 `x86_64-pc-windows-msvc`，cargo-xwin） | P0，0.1.0–0.5.4 由本机构建；后续版本由 `release-windows` 产出（ADR 0022） |
| `manylinux_2_34_x86_64` | CNB `release-linux`（bookworm） | P0，0.1.0 / 0.1.1 / 0.4.0 / 0.4.1 / 0.4.2 已发布（glibc 2.34+，见 ADR 0010） |
| `manylinux_2_34_aarch64` | CNB `release-aarch64`（`cnb:arch:arm64:v8`） | P1，0.4.2 已发布 |
| `musllinux_1_2_x86_64` | CNB `release-musllinux`（`rust:1.100.0-alpine` 原生构建） | P1，0.4.2 已发布 |

CNB 直接在 bookworm 上构建，产出的是 `manylinux_2_34`（glibc 2.34+）；[ADR 0010](../adr/0010-glibc-baseline-2-34.md)
把 2.34 定为 Linux x86_64 的唯一基线，不再产 2.17 的 x86_64 wheel。Ubuntu 20.04 及更老的发行版
没有可用 wheel，只能从 sdist 构建（需要 Rust）。

aarch64 与 musllinux 已由 [ADR 0011](../adr/0011-release-only-on-cnb.md) 的 P1 接入：前者走 CNB 的
`cnb:arch:arm64:v8` 节点，后者在 `rust:1.100.0-alpine` 里原生构建。两条流水线都先断言
wheel 标签再装包冒烟；0.4.2 首次三平台实跑全部通过，此后状态按「已发布」记。

**macOS 不在支持范围内**：不产 `macosx_*` wheel，也不为它维护 runner。用户说明里写清这一点。

没有匹配 wheel 时，`pip` / `uv` 会尝试从 sdist 构建，需要 Rust 工具链——这不是支持的路径，
文档里必须明确「不要指望它」。

## 工具级 feature

wheel 与默认 `cargo build` 始终全量（`full`）；只有独立二进制可以裁剪：

| feature | 作用 |
| --- | --- |
| `full` | 聚合 `Cargo.toml` 里的全部 `tool-*` feature（每个工具一个，名字与 clap 子命令一致），默认开启 |
| `tool-tools` | 对称写法；`tools` 命令始终编译，本 feature 不控制任何东西 |
| — | `adr`（ADR 0015）、`bump`、`release`（ADR 0016）、`info`、`schema` 与 `tools` 始终编译，没有开关 |

```bash
# 最小构建：只留 hash、tools 与 adr
cargo build --release --no-default-features --features tool-hash,tool-tools
```

`fcmd tools`、`fcmd info` 与 `--help` 只反映编译集；不按工具拆发行包（H1）。wheel 的构建脚本显式
`--features full`，`uvx fcmd` 的行为不随构建变化（ADR 0014 I3）。
CI 用 `scripts/ci/check-features.sh` 同时验证 full、最小、零工具与单工具四种构建。
期望的工具清单由 `scripts/ci/expected-tools.sh` 从 `full` feature 推导（外加始终编译的
`adr` / `bump` / `release` / `info` / `schema`），验收脚本里不再手抄名单——手抄的清单会漏，漏了就是发版红。

## 版本

- **唯一源**：`Cargo.toml` 的 `[workspace.package].version`。
- `pyproject.toml` 写 `dynamic = ["version"]`，由 maturin 从 Cargo 读取。
- `fcmd --version` 输出 `fcmd <version>`；信封里的 `version` 同源。
- 发版 tag 形如 `v0.1.0`，与版本号严格一致。
- 安装器按 `SHA256SUMS*.txt` 里的文件名选归档；归档、二进制与 wheel 来自同一个 tag，不引入第二条版本线（ADR 0014 D6）。

`make version`（转发到 `fcmd check version`）校验：每个 crate 都写 `version.workspace = true`，pyproject 没有静态版本。

## 构建

```bash
# 本机（Windows / Linux 均可）
make wheel

# 源码包（PyPI 与源码审阅用；从它安装需要 Rust 工具链，不是推荐路径）
make sdist

# 等价的手工命令
PYO3_PYTHON=$(uv python find 3.13) \
  uvx --from 'maturin>=1.9,<2.0' maturin build --release --out dist
uvx --from 'maturin>=1.9,<2.0' maturin sdist --out dist
```

交叉编译（`release-windows` 流水线，需要 LLVM/clang/lld + cargo-xwin + Windows MSVC target）：

```bash
fcmd release --ci wheel --target x86_64-pc-windows-msvc --expected win_amd64
fcmd release --ci binary --target x86_64-pc-windows-msvc
```

本机 `make wheel` / `make binary` 仍可用于开发自测，但发版不再依赖本机 Windows 产物。

sdist 由 `fcmd release --ci sdist`（`make sdist` 同口径）构建并校验必需文件（`LICENSE`、`pyproject.toml`、
Python shim、`crates/fcmd-py` 等）；缺文件时直接失败，避免坏包流到 PyPI。

构建需要：Rust 1.100 工具链、uv、一个 3.10+ 解释器（uv 可代管）。
产物落在 `dist/`，不入库。`dist/` 跨版本复用，所以产物按版本划边界：构建前清掉同一目标的旧归档，
`--ci checksum` 与 `--ci publish-pypi` 只收 `fcmd-<当前版本>` 开头的文件——旧版本残留既进不了校验和，
也不会被 Release 的 `dist/*.whl` 通配顺手上传。

## Python API

```python
from fcmd import main, __version__

code = main(["doctor", "--json"])   # 返回退出码，不调用 sys.exit
```

| 符号 | 类型 | 说明 |
| --- | --- | --- |
| `fcmd.main(args: list[str] 或 None)` | 函数 | 传 `None` 时读取 `sys.argv[1:]`，返回退出码 |
| `fcmd.__version__` | str | 与 `fcmd --version` 一致 |
| `fcmd.api` | 模块 | 同一 wheel 内的 SDK：`call` / `hash` / `json_document` / `wc` |

`main` 不抛业务异常：错误通过返回码与输出表达。

### `fcmd.api` SDK

```python
from fcmd import api

result = api.hash("README.md")
if result.ok:
    print(result.data["items"][0]["digest"])
else:
    print(result.error.kind, result.error.message)
```

- 每次调用都是一次 `python -m fcmd <工具> --json` 子进程，与命令行、uvx 走同一份 Rust 实现；
- 返回 `Result`：`ok` / `tool` / `version` / `exit_code` / `data` / `error`，`error.kind` 与退出码沿用信封；
- 工具失败返回 `ok=False`，不抛业务异常；只有拿不到 JSON 信封（用法错误、解释器缺失）才抛 `RuntimeError`；
- 只做参数透传与信封解析，不复制 hash / json / wc 的业务（H4 / ADR 0014 I5）；
- 不新增运行时依赖，SDK 随同一个 wheel 发布。

## CI 归属

| 平台 | 负责 | 产物 |
| --- | --- | --- |
| CNB `release-linux` | 门禁（fmt / clippy / test / 治理 / feature 矩阵）+ Linux x86_64 glibc wheel + sdist + Linux 二进制归档 + 安装器冒烟 + minisign 签名 + Release | CNB Release 附件（`manylinux_2_34_x86_64` + `.tar.gz` + `SHA256SUMS.txt` + `SHA256SUMS.txt.minisig` + Linux 二进制 tar.gz） |
| CNB `release-aarch64` | `cnb:arch:arm64:v8` 节点上的 aarch64 wheel | CNB Release 附件（`manylinux_2_34_aarch64` + `SHA256SUMS-aarch64.txt`） |
| CNB `release-musllinux` | `rust:1.100.0-alpine` 原生构建的 musl wheel | CNB Release 附件（`musllinux_1_2_x86_64` + `SHA256SUMS-musllinux.txt`） |
| CNB `release-windows` | Linux 节点交叉编译 Windows wheel + Windows 二进制 zip，Wine + Windows embeddable Python 冒烟，minisign 签名 | CNB Release 附件（`win_amd64` + `fcmd-*-x86_64-pc-windows-msvc.zip` + `SHA256SUMS-windows.txt` + `.minisig`） |
| 本机（任意系统） | 不构建、不签名；等 Release 15 个附件齐后**一次性发布 PyPI 的 5 个文件** | PyPI（`win_amd64` / `manylinux_2_34_x86_64` / `manylinux_2_34_aarch64` / `musllinux_1_2_x86_64` / `.tar.gz`） |

仓库只有 CNB 一个远程，`.github/` 里只留 `audit.yml` 作参考，不参与发版。
CNB 的构建节点只有 `cnb:arch:amd64` 与 `cnb:arch:arm64:v8`，没有 Windows 节点；Windows 产物由
`release-windows` 在 amd64 Linux 上以 `--target x86_64-pc-windows-msvc` 交叉编译（`cargo-xwin`
提供 MSVC CRT / Windows SDK，PyO3 0.30 在 Windows 用 raw-dylib 链接 `python3.dll`，ADR 0022）。
四条 CNB 发版流水线并行：Release 由 `release-linux` 创建，另外三条等它就绪后再补附件；
校验文件按平台各写一份，避免同名附件在 Release 里互相覆盖。

**PyPI 单点写入**（[ADR 0021](../adr/0021-pypi-single-writer.md)、[ADR 0037](../adr/0037-release-end-to-end-gates.md)）：四条流水线只出 Release 附件，
`fcmd release --apply`（以及只补后半场的 `release --publish`）先等 4 条 tag 流水线全绿，再等 Release 15 个附件齐、
按四份 `SHA256SUMS*.txt` 逐条校验后，用一次 `uv publish --check-url` 上传 5 个文件（本机不再编译或上传 Windows 产物）。
`--apply` 在推分支后先等 CNB 4 条 push 门禁全绿才打 tag，任一门禁失败不会创建 tag。这样任何一条流水线没跑完或失败，
PyPI 上都不会出现「半个版本」。

**安装包类产物画像（wslman，[ADR 0038](../adr/0038-release-installer-assets-and-wslman.md)）**：fcmd 自身的分发链路不变（CNB 构建并上传，本机 `--publish` 仍不上传 Release 附件）。`release` 的 `wslman` 画像因 CNB 无 Windows 节点，由 Windows 本机在已提交的干净树上调用 `scripts/package.ps1` / `scripts/verify-artifacts.ps1` 产出
`WSLMan_<ver>_<arch>-setup.exe`（≤ 10 MiB）、`-portable.zip` 与 `release/SHA256SUMS.txt`，再由 `fcmd release` 走 CNB Release API 幂等上传（缺失上传 / 同哈希跳过 / 异哈希默认冲突，只有 `--replace-assets` 才替换）并下载回算 SHA256 回查。