# 开发指南

> 面向在本仓库写代码 / 文档的人与 agent。工作规则见根目录 `AGENTS.md`，
> CLI 契约见 [S0001](specs/0001-cli-contract.md)，分发细节见 [S0002](specs/0002-distribution.md)。

## 1. 环境

| 依赖 | 版本 | 用途 |
| --- | --- | --- |
| Rust | 1.100.0（`rust-toolchain.toml` 固定） | 全部逻辑与二进制 |
| Linux 交叉检查目标 | `x86_64-unknown-linux-gnu`（`rustup target add x86_64-unknown-linux-gnu`） | 非 Linux 主机在 clippy 门禁中检查 Linux 分支 |
| uv | 0.8+ | 分发、wheel 构建、解释器管理 |
| Python | 3.10+ | 仅 PyO3 构建；治理门禁已改由 `fcmd check` 提供 |
| Git + bash | 任意较新版本 | 门禁脚本（Windows 用 Git Bash） |
| make | 任意 | 目标入口（可选，可直接跑 `scripts/make.sh`） |

Windows 上 `make` 必须能找到 Git for Windows 的 `bash.exe`；`Makefile` 已经优先定位
`C:/Program Files/Git/bin/bash.exe`，避免命中 Gow 的 win-bash 或 WSL 存根。

## 2. 快速开始

```bash
make preflight      # 工具链 + 脏工作区 + 快速门禁，一条命令回答「能不能开工」
make check-fast     # 内环：文档 / 台账 / 版本 / ADR / 命令 + fmt + clippy（非 Linux 主机含 Linux 目标交叉 clippy；首次编译约 2–4 分钟，之后增量）
make check          # 提交前：check-fast + cargo test
make adr            # ADR 未落地项一览（只读，不参与门禁；由 fcmd adr 提供）
fcmd release        # 发版预演（只读）；--apply 一次跑完全部步骤，见 docs/releasing.md
make feature-matrix # 工具级 feature：full / 最小 / 零工具 / 单工具
make wheel-smoke    # 改了 pyproject / fcmd-py / python 时必跑
make installer-smoke # 改了安装器 / 签名 / 二进制归档时必跑（Linux）
make audit          # 依赖漏洞审计（需要 cargo-audit）
```

国内直连 GitHub 拉 advisory-db 不稳定时，用镜像：

```bash
FCMD_AUDIT_DB_URL=https://ghfast.top/https://github.com/RustSec/advisory-db.git make audit
```

`make doctor` 只列工具链版本；`make gate-report` 看最近几次快速门禁的耗时趋势。

### CI 流水线（`.cnb.yml`）

PR 与 `main` push 按改动路径并行跑四条流水线，各自只做一件事：

| 流水线 | 触发面 | 做什么 |
| --- | --- | --- |
| `ci-governance` | `x-governance_paths`（代码 + 文档并集） | `fcmd check` 五项治理门禁，只编译一次 fcmd |
| `ci-static` | `x-code_paths` | 格式、clippy、feature 矩阵 |
| `ci-test` | `x-code_paths` | 全量单测与 CLI E2E |
| `ci-python` | `x-py_paths` | wheel 构建与四路冒烟（L3） |

- 治理是单独的 2 核流水线：`fcmd check` 本来就包含 ADR 校验，以前 `ci-static` / `ci-check` /
  `ci-adr` 在「代码 + 文档一起改」的提交上会三路重复编译同一份 fcmd，合并后每次提交只编一次。
- 耗时命令都经 `scripts/ci/run-timed.sh` 带单步超时预算（治理 10 分钟、clippy / 单测 15 分钟、
  feature 每组 8 分钟），卡住时单步失败并打印耗时，不用等整段 stage 超时；stage 超时只是兜底。
- cargo 依赖下载带 HTTP 超时与低速阈值（`CARGO_HTTP_TIMEOUT` / `CARGO_HTTP_LOW_SPEED_LIMIT`），
  镜像站半卡死时尽快报错，不把时间耗在无输出的等待上。

Windows 上本机 `cargo clippy` 只编译 Windows 分支，`#[cfg(target_os = "linux")]` / `#[cfg(unix)]`
的代码与测试要等到 Linux CI 才会暴露编译或 clippy 错误。为此非 Linux 主机的 `make clippy` /
`make check-fast` 会追加一次 `cargo clippy -p fcmd-core -p fcmd-cli --all-targets --target
x86_64-unknown-linux-gnu -- -D warnings`（与 CI `ci-static` 的 clippy 同口径；只做检查、不需要
Linux 链接器，依赖缓存后是增量秒级）。首次使用先安装目标 std：`rustup target add x86_64-unknown-linux-gnu`。

## 3. 目录与职责

| 路径 | 职责 | 边界 |
| --- | --- | --- |
| `crates/fcmd-core` | `Ctx` / `Printer` / `ExitCode` / `FcmdError` / `Runtime` | 不依赖 clap、pyo3；不放工具逻辑 |
| `crates/fcmd-cli` | clap 命令树、`tools/mod.rs` 单表注册与分发、按分类（`builtin` / `repo` / `file` / `data` / `calc` / `text` / `system`）组织的工具模块 | 只做解析与分发；业务在各工具模块；跨工具助手在 `tools/*.rs`（`common` / `io` / `gitops` / `repo_profile` 等） |
| `crates/fcmd-py` | PyO3 薄壳，产出 `fcmd._fcmd` | 不写任何业务分支（H4） |
| `python/fcmd` | `__init__`、console script 与 `api.py` SDK | 只转调 `_fcmd.main` / 调 `--json`；不写业务 |
| `python/tests` | `fcmd.api` 契约测试 | 纯 stdlib unittest，不联网（H7） |
| `scripts/` | 任务入口（`make.sh`）、CI 脚本（sh）、安装器、git 钩子 | 不削弱校验；治理规则在 `fcmd check`，这里只转发 |
| `docs/` | ADR / 规格书 / 指南 | 中文；不编造未验证的数据 |

## 4. 新增一个工具

1. 在 `crates/fcmd-cli/src/tools/<分类>/` 建 `<tool>.rs`（需要拆子模块时建 `<tool>/mod.rs`），
   照同分类的邻居写 `NAME`、`Args`、`run(ctx, args)`、`#[cfg(test)]`；分类目录与 `Category` 一致
   （`builtin` / `repo` / `file` / `data` / `calc` / `text` / `system`）。
2. 在 `crates/fcmd-cli/Cargo.toml` 加 `tool-<name> = []`，并加进 `full`；用到的依赖改成 `optional` 挂到该 feature。
3. 在 `tools/mod.rs` 的 `tools!` 表对应分类块加一行（模块名、`Args`、说明、`read_only`、别名、示例；带同一组 cfg）。
   模块声明、`Commands` 枚举、`name()`、`dispatch()` 与 `CATEGORIES` 都由这张表一次展开，不再逐处同步。
4. 在 `crates/fcmd-cli/tests/cli_e2e/` 的对应领域模块加契约测试（至少覆盖 `--json` 信封；共享助手在 `common/mod.rs`）。
5. 在 [S0001](specs/0001-cli-contract.md) 的命令树表加一行，并在对应的工具契约规格
   （[S0003](specs/0003-tool-contracts-text-data.md) / [S0004](specs/0004-tool-contracts-dev-files.md) /
   [S0005](specs/0005-tool-contracts-governance.md)）补 `data`、错误与退出码；用户可见行为写进 `README.md`。

不需要改：`fcmd tools` / `fcmd info`、`--help`、版本号、CI 配置、验收脚本里的工具名单。
漏掉第 2–3 步任一处，`make feature-matrix` 会在 full 或最小构建里报错。
`make feature-matrix` 与 `make wheel-smoke` 的期望清单由 `scripts/ci/expected-tools.sh` 从 `full` feature
推导，不手抄——新增工具只改 `Cargo.toml`，名单自动跟上（v0.5.0 发版就是手抄名单漏了 `check`）。

## 5. 测试布局

| 层 | 位置 | 要求 |
| --- | --- | --- |
| 单元 | 各模块 `#[cfg(test)]` | 纯函数、错误分类、已知向量 |
| CLI E2E | `crates/fcmd-cli/tests/cli_e2e/`（`main.rs` + 按领域拆分的子模块 + `common/mod.rs` 共享助手） | 只依赖 `CARGO_BIN_EXE_fcmd`，不 mock |
| 仓库自检 | `crates/fcmd-cli/tests/adr_repo.rs` | 本仓库 `docs/adr` 必须通过 `fcmd adr check` |
| wheel E2E | `scripts/ci/wheel-smoke.sh` | `uvx` / `python -m` / `import` / `fcmd.api` 四条安装路径 + binary 对照 |
| 安装器 | `scripts/ci/installer-smoke.sh` | 真实安装 / 卸载 + 签名、哈希、缺签名三种拒绝路径 |
| SDK | `python/tests/test_api.py` | 信封解析、错误 kind、stdin、用法错误 |
| 治理 | `crates/fcmd-cli/src/tools/repo/check/mod.rs`、`tests/check_repo.rs` | 文档 / 台账 / ADR 规则都只在 CLI 里（ADR 0020）：前两项在 `repo/check/`，ADR 在 `repo/adr/`，`check adr` 只做聚合 |

测试约束（H7）：不联网、不读写真实 `~/.fcmd`、不依赖 GPU。
需要数据目录时用 `FCMD_HOME` 指向临时目录。

## 6. 构建与分发

```bash
make wheel          # dist/fcmd-<ver>-cp310-abi3-<platform>.whl
make wheel-smoke    # 四条安装路径 + SDK 测试 + binary/wheel 同源对照
make build          # target/release/fcmd（不经过 Python）
make bench          # 性能基线：release 二进制跑固定场景，结果写临时文件（ADR 0029）
make bench-compare BASELINE=docs/benchmarks/<日期>-<os>-<arch>.json
make binary         # dist/fcmd-<ver>-<triple>.zip / .tar.gz（ADR 0014）
make installer-smoke # 用临时密钥跑安装器；Linux 专用
```

maturin 通过 `PYO3_PYTHON` 找解释器；`fcmd release --ci wheel` 会优先用 uv 管理的版本，
避免「本机能打、CI 打不出」。wheel 文件名里的 `cp310-abi3` 表示兼容 3.10+，不要手工改名。

## 7. 常见问题

| 现象 | 原因 | 处理 |
| --- | --- | --- |
| `uvx fcmd` 报 command not found | 还没发布到 PyPI | 本地验证用 `uvx --from ./dist/<wheel> fcmd` |
| maturin 报找不到 Python | 没有 `PYO3_PYTHON` | `uv python install 3.13`，再用脚本构建 |
| Windows 上 `make` 静默失败 | 命中了 Gow 的 bash | 确认 `make doctor` 能跑；必要时 `BASH_BIN=` 指定 Git Bash |
| `make clippy` / `make check-fast` 报缺少 Linux 目标 | 非 Linux 主机的 Rust 工具链没有 Linux std | `rustup target add x86_64-unknown-linux-gnu` 后重跑 |
| `cargo test` 链接失败（Windows） | 目标二进制正在运行 | 关掉占用 `fcmd.exe` 的进程后重试 |
| `uv run` 在仓库里创建 `.venv` | 项目被当成 Python 项目同步 | 正常现象；`.venv/` 已在 `.gitignore` |
| CI 绿、本机红 | 工具链或解释器版本不同 | 先跑 `make doctor` 对齐版本 |
| `uv tool upgrade fcmd` 报 `Distribution not found at: file:///…/dist/fcmd-*.whl` | 工具是用本地 wheel 装的，receipt 记的是那条 wheel 的绝对路径，`dist` 重建后旧文件已被删；本地 wheel 源本身也没有「新版本」可升级 | 重装而不是 upgrade，见本节末「本地 wheel 装出来的工具」 |
| `fcmd git clean` 报 `failed to remove …\_fcmd.pyd: Invalid argument` | 它想删的正是当前进程已经加载的扩展：Windows 删不掉映射中的 PE，ReFS 上还会返回 `ERROR_INVALID_PARAMETER` | `clean` 默认已保留 `_fcmd*.pyd` / `_fcmd*.so` / `_fcmd*.dylib`，`--all` 才会清；旧版本直接 `git clean -xfd -e '_fcmd*.pyd'` |
| Windows 旧控制台里 `fcmd` 输出的中文或 ✓ / ✗ 显示乱码 | 控制台代码页不是 UTF-8；`fcmd` 不调用 WinAPI 修改代码页（ADR 0027） | 优先用 Windows Terminal；在旧 `cmd` 先执行 `chcp 65001`。`--json` 与重定向到管道 / 文件的输出始终是不带 BOM 的 UTF-8 字节 |

清工作区别用「裸」的 `git clean -xfd` / `fcmd git clean` 一把梭：`-x` 会连 ignored 的构建产物
一起删，`target/`（含正在跑的 `target/debug/fcmd.exe`）、`.dev/`（隔离的开发工具环境）和
editable 安装的 `python/fcmd/_fcmd.pyd` 都在射程内——前两个删了要重建，后两个本身就是
运行中的镜像，常常删不掉还把命令拖红。`fcmd git clean` 默认已经护住自己的扩展与正在执行的
二进制，`--all` 才会清；只清构建产物用 `make clean`（只删 `dist/`、`.dev/`），要连未跟踪
文件一起清就显式加排除：

```bash
git clean -xfd -e '_fcmd*.pyd'   # 仓库里手动清；fcmd git clean 默认已经这么做了
```

本地 wheel 装出来的工具：`uv tool install --from dist/fcmd-<ver>-cp310-abi3-<platform>.whl fcmd`
会把 wheel 路径写进 receipt，`uv tool upgrade` 只照着同一个文件重装，不会去 `dist/` 找新版，
文件被删就报上面那条错。发版后显式重装；想省掉记版本号，把源指向仓库目录，之后 upgrade 会从当前源码重建：

```bash
uv tool install --force --from dist/fcmd-<ver>-cp310-abi3-<platform>.whl fcmd
uv tool install --force --from . fcmd   # 在仓库根执行，之后 uv tool upgrade fcmd 重新构建
```

## 8. 环境变量

| 变量 | 作用 |
| --- | --- |
| `FCMD_HOME` | 数据目录（缺省 `~/.fcmd`） |
| `FCMD_OUTPUT` | `json` 等价默认 `--json`；`text` 可压过配置文件里的 `json` |
| `NO_COLOR` | 非空禁用颜色 |
| `PYO3_PYTHON` | 构建 wheel 时指定解释器（仅构建期） |

## 9. 配置文件

`$FCMD_HOME/config.toml` 只有三个键：`output`、`color`、`quiet`。用 `fcmd config` 读写，
不要手工拼整份文件；`set` / `unset` 会保留注释与键顺序。

```bash
fcmd config path
fcmd config set output json
fcmd config get output
fcmd config unset output
```

优先级：CLI 参数 > 环境变量 > 配置文件 > 内置默认。配置文件写坏时，
除 `doctor` / `config` 外的命令退出 3——`doctor` 报告问题，`fcmd config` 用来修。

## 10. WSL 手动验收（ADR 0030）

共享盘验收步骤（在 `/mnt/<盘>` 可访问的 WSL 发行版里执行）：

1. 用 `uvx --from ./dist/fcmd-<ver>-cp310-abi3-manylinux...whl fcmd` 在 `/mnt/<盘>` 上对含 BOM + CRLF 的 `.env` 执行 `env set` / `unset`，再从 Windows 侧读取文件字节，确认 BOM、CRLF、注释与键顺序保留；
2. 设置 `FCMD_HOME=/mnt/c/Users/<user>/.fcmd`，在 WSL 与 Windows 两侧交替执行 `config set` / `config get`，确认互读同一份 `config.toml` 且格式保留；
3. 在 WSL 执行 `eval "$(uvx fcmd env export --shell bash)"`，确认只影响当前 shell，且没有任何 shell rc 或注册表被改写。

2026-12-16 记录（Ubuntu 24.04 WSL2，`rustc 1.100.1` / `cargo 1.100.1`）：当前环境中 `/mnt/c` 与 `/mnt/f`
是空的挂载占位目录，无法执行上面的 DrvFs 共享盘与 wheel 验收；改将源码快照复制到 WSL 内 `/tmp/fcmd-src`
运行 `cargo test -p fcmd-core --lib`（69 个单元测试，含 Unix 符号链接跟随 / 悬空链接 / 环 / 8 层与 9 层链）
与 `cargo test -p fcmd-cli --test cli_e2e env_`（10 个 `env` E2E，含 Unix 新文件 `0600`、符号链接保留与环 / 超层退出 3），
全部通过。待有可访问 `/mnt/<盘>` 的环境时补做上面三步的实机记录。