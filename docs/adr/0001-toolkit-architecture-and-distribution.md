# ADR 0001: Monorepo + Cargo Workspace + clap 子命令，并以 uvx 分发

Status: Accepted
Date: 2026-12-14
Related: `Cargo.toml`、`pyproject.toml`、`crates/*`、`.cnb.yml`、`.github/workflows/release-wheels.yml`、[S0001](../specs/0001-cli-contract.md)、[S0002](../specs/0002-distribution.md)

## 背景

要做的是一组「系列 CLI 工具」：能力会持续增加，但用户应该只记一个命令。
技术栈定为 Rust（逻辑）+ Python（分发与编程接口），并要求 `uvx` 能直接调用。
仓库从零开始（`F:\Dev\fcmd` 为空目录），所以这套结构会被后续所有工具继承，
选错的代价不是改一个文件，而是迁移全部工具与发布链路。

三个现实约束决定了方案：

1. **uvx 只认 Python 包**：`uvx` 安装的是 wheel；纯 Rust 二进制要进 wheel，必须经过
   PyO3 扩展或「把二进制塞进包」二选一。
2. **PyPI 名字**：项目最初定名 `crab`，2026-12-14 查询 `crab` 与 `crabtools` 均已被占用（HTTP 200），
   发行名只能另取；随后按 [ADR 0008](0008-rename-project-to-fcmd.md) 整体更名为 `fcmd`，
   发行名与命令名一致。
3. **平台原生**：PyO3 产物是平台相关的，Windows 用 MSVC 链接、Linux 用 glibc；
   CNB 的执行环境只有 Linux，产不出 Windows wheel。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | 分发单元 | 一个发行包 `fcmd`，一个命令 `fcmd`，工具以子命令形式增长 | uvx 一次安装即可用全部工具；版本只有一个 | 每个工具一个 PyPI 包：版本矩阵爆炸，`uvx` 要记 N 个名字；每个工具一个二进制：用户要装 N 次 | `pyproject.toml`、`crates/fcmd-cli/src/lib.rs` |
| D2 | wheel 内如何装 Rust | PyO3 扩展（`fcmd._fcmd`）+ 极薄 Python shim，ruff 同款结构 | 一个 wheel 同时给 `fcmd`、`python -m fcmd`、`import fcmd`；逻辑只有一份 | `bindings = "bin"`：启动最快，但没有 Python API，且无法 `import`；纯 Python 运行时下载二进制：首跑要联网，供应链不可控；subprocess 包装：双倍启动、信号与退出码映射复杂 | `crates/fcmd-py/src/lib.rs`、`python/fcmd/` |
| D3 | 发行名 | PyPI 名、console script、导入名统一为 `fcmd` | 用户只需记一个词；改名的来龙去脉见 [ADR 0008](0008-rename-project-to-fcmd.md) | 保留一个与命令名不同的发行名：`uvx` 每次都要 `--from`，多记一个容易忘的名字 | `pyproject.toml` |
| D4 | Python 的职责 | 只做分发（wheel / console script）与编程接口（`import fcmd`）；工具实现全部在 Rust | 两套实现必然漂开；`doctor` 要能如实报告两种形态 | 部分子命令用 Python 实现：启动路径分叉、依赖不可控、打包体积上升 | `python/fcmd/__main__.py`、`crates/fcmd-py/src/lib.rs` |
| D5 | 工具注册 | 编译期枚举 + 从 clap 命令树生成索引（`fcmd tools`） | 帮助、索引、E2E 三处不可能漂 | 动态插件加载：ABI 不稳、安全面变大；手工维护索引表：一定会漏 | `crates/fcmd-cli/src/tools/mod.rs`、`crates/fcmd-cli/src/tools/list.rs` |
| D6 | 输出与退出码 | 每个工具支持 `--json`；信封固定 `ok`、`tool`、`version`、`data`（或 `error`）；退出码 0/1/2/3/4/70 | 脚本与 agent 只依赖稳定字段，不解析文案 | 各工具自定义 JSON：消费方要写 N 套解析；只输出文本：无法自动化 | `crates/fcmd-core/src/output.rs`、`crates/fcmd-core/src/error.rs` |
| D7 | 版本源 | `Cargo.toml` 的 `[workspace.package].version` 是唯一源；maturin 读 Cargo 版本 | 二进制与 wheel 不可能不同版本 | 两处版本 + 同步脚本：同步脚本本身就是漂移源 | `Cargo.toml`、`pyproject.toml` |
| D8 | CI 分工 | CNB 跑门禁、Linux x86_64 `manylinux_2_34` wheel 与 sdist，并发布 PyPI 的 Linux 组；GitHub Actions 产其余三类 wheel 并发布到 PyPI；两者同一个 tag | PyO3 需要平台原生链接；谁构建谁发布，PyPI 上的文件名不重叠 | CNB 单点产全平台：只有 Linux runner，产不出 Windows wheel；只发 GitHub：CNB 用户拿不到制品 | `.cnb.yml`、`.github/workflows/release-wheels.yml`、[ADR 0009](0009-cnb-pypi-publishing.md) |
| D9 | 治理文档 | 沿用 speeda 的三层结构（ADR 记决策 / 规格书记现状 / 指南记用法）+ `H#` 台账 | 已在其仓库验证过：文档漂移能被门禁抓住 | 单一长文档：读者无法判断哪段可信 | `docs/`、`scripts/check_*.py` |
| D10 | 门禁分级 | L0 文档 / L1 配置 / L2 代码 / **L3 分发**（wheel 相关改动） | 分发是本项目最容易「本地绿、用户装不上」的环节 | 只有 L0–L2：wheel 打不出来时 CI 才发现 | `AGENTS.md` §3.2、`Makefile` |

## 不变量

- **I1 单一入口**：任何新工具只以 `fcmd` 的子命令出现；`[project.scripts]` 永远只有一条。→ H1
- **I2 同源**：wheel 与二进制走同一个 `fcmd_cli::run`；差异只允许出现在 `doctor` 的 runtime 行。→ H3
- **I3 契约稳定**：`--json` 信封字段与退出码语义是 ABI，改动必须先改 S0001 并升 minor。→ H5 / H6
- **I4 注册表自证**：`fcmd tools` 的列表由 clap 命令树生成，不允许出现第二份工具清单。
- **I5 版本单源**：任何 crate / pyproject 出现手写版本号即失败。→ H10
- **I6 测试隔离**：测试只写 `FCMD_HOME` 指向的临时目录，不联网、不读真实 `~/.fcmd`。→ H7
- **I7 静默写盘**：P0 工具对用户目录的唯一写操作是 `doctor` 的写探针（建目录 + 写删一个临时文件）；
  `config set` / `unset` 只在用户显式调用时写 `$FCMD_HOME/config.toml`。→ H9
- **I8 构建可复现**：wheel 构建的解释器由 uv 提供，maturin 版本有范围约束，abi3 保证一个 wheel 覆盖 3.10+。

## 方案

### 目录布局

```text
fcmd/
├── Cargo.toml              # workspace：版本、edition、依赖、profile
├── pyproject.toml          # maturin 后端；发行名 fcmd；dynamic version
├── crates/
│   ├── fcmd-core/          # 运行时：Ctx / Printer / ExitCode / FcmdError / Runtime
│   ├── fcmd-cli/           # lib + bin：clap 树、工具注册表、tools/*
│   └── fcmd-py/            # cdylib：PyO3 薄壳，只转调 fcmd_cli::run
├── python/fcmd/            # __init__.py（import 入口）、__main__.py（console script）
├── scripts/                # 治理门禁（Python）、CI 脚本（sh）、git 钩子
├── docs/                   # adr / specs / 指南 / 硬约束台账
└── .agents/skills/         # 规划 / 实现 / 审查 / 环境 / 发布 五张角色卡
```

### 三条调用路径

| 入口 | 链路 |
| --- | --- |
| `fcmd ...`（wheel） | console script → `fcmd.__main__.console_main` → `_fcmd.main` → `fcmd_cli::run` |
| `python -m fcmd ...` | `__main__.py` → 同上 |
| `fcmd ...`（二进制） | `main.rs` → `fcmd_cli::run` |

`fcmd_cli::run(args: Option<Vec<String>>) -> i32` 是唯一入口：解析、分发、错误映射、panic 兜底都在这里。
它返回退出码而不是调用 `process::exit`——PyO3 不能直接终止解释器。

### 为什么拆三个 crate

- `fcmd-core` 不依赖 clap / pyo3，可以被任何前端复用，也让「输出契约」只有一个实现。
- `fcmd-cli` 同时是 lib 与 bin：bin 给独立分发，lib 给 PyO3 复用，避免复制一份命令树。
- `fcmd-py` 单独成 crate 是因为 `pyo3/extension-module` 会改变链接行为（不链接 libpython）。
  把它隔离在叶子 crate，`fcmd-cli` 的二进制构建不受影响。

### wheel 构建

```bash
uv python install 3.13          # 或用 uv python find 复用已有解释器
PYO3_PYTHON=$(uv python find 3.13) \
  uvx --from 'maturin>=1.9,<2.0' maturin build --release --out dist
```

产物 `fcmd-<version>-cp310-abi3-<platform>.whl`。abi3 让同一个 wheel 覆盖 3.10 及以上，
不必为每个 Python 小版本各打一份。

### uvx 调用

```bash
uvx fcmd tools                       # PyPI 安装后
uvx --from ./dist/fcmd-0.1.0-...whl fcmd doctor   # 本地验证
```

发行名与命令名相同，`uvx fcmd` 直接可用，不需要 `--from`；
只有指向本地 wheel 文件时才要 `--from`。

### 兼容与迁移

无历史包袱。预留的迁移条件：

- 若某个工具膨胀到需要独立发布（例如自带大型模型或可选依赖），才允许拆第二个发行包；
  拆之前必须写新 ADR，并把 `fcmd tools` 的索引保持为超集。
- 若 PyO3 启动开销被实测证明不可接受（见「风险与缓解」），切到 `bindings = "bin"`
  只改 `fcmd-py` 与 `pyproject.toml`，`fcmd-cli` 与契约不动。

### 边界与例外

- **不引入异步运行时**：P0 工具都是本地同步操作（读写文件、算哈希），tokio 只会增加体积与启动开销。
  需要并发的工具在引入前先测启动预算。
- **不做动态插件**：工具是编译期固定的；「扩展」通过新增 crate 与枚举项完成。
- **不承诺 Windows 7 / 32 位 / macOS**：目标平台是 Windows 10+ x64 与 Linux x64；
  arm64、musllinux 见 P1。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| 单元 | 退出码表、错误分类、信封序列化、哈希已知向量 | `crates/fcmd-core/src/*.rs`、`crates/fcmd-cli/src/tools/hash.rs` |
| CLI E2E | `--version` / `--help` / 未知子命令 / `tools --json` / stdin 哈希 / 缺文件 / JSON 错误信封 | `crates/fcmd-cli/tests/cli_e2e.rs` |
| wheel E2E | 构建 → `uvx` 跑 → `python -m` 跑 → `import fcmd` | `scripts/ci/wheel-smoke.sh` |
| 契约 | 信封字段与退出码（H5 / H6） | 上述 E2E 的断言 |
| 手动 | 干净机器（无 Rust）上 `uvx fcmd doctor` | `docs/releasing.md` 的发布检查单 |

## 分期

| 期 | 内容 | 风险 |
| --- | --- | --- |
| **P0** | workspace + 三个 crate + `doctor`/`hash`/`tools` + wheel + uvx 冒烟 + 治理门禁 + 两套 CI 骨架 + 文档 | 低：已在本机跑通 |
| **P1** | 配置文件（`$FCMD_HOME/config.toml`）、更多工具、shell 补全、aarch64 / musllinux wheel、0.1.1 恢复 sdist、依赖漏洞审计 | 中：wheel 矩阵扩大，构建时间与秘密管理变复杂 |
| **P2** | 独立二进制安装器（签名）、工具级 feature 开关（裁剪体积）、可选 SDK 增强 | 中：签名与供应链需要额外人工流程 |

## 后果

- **正向**：新增工具只改一个枚举 + 一个模块；分发、帮助、索引、E2E 自动继承；
  版本与契约各只有一个源；`uvx` 与独立二进制共用同一套逻辑。
- **负向**：多一层 Python 启动开销（约几十毫秒）；wheel 构建比纯 Rust 多一套 Python 工具链；
  两个 CI 平台要各自维护（CNB 管门禁，GitHub 管跨平台 wheel）。
- **风险与缓解**：
  - PyO3 启动慢 → 预算 120 ms。2026-12-14 本机（Windows 11 / Python 3.13）实测
    `fcmd --version`：uvx 路径 107–115 ms、独立二进制 17–25 ms（均含进程启动）。
    超过预算就切 `bindings = "bin"`（D2 的退路已设计好）。
  - `fcmd` 被抢注 → 发版前先占用（人工动作，见交接）。
  - 两个发布者不一致 → 同一个 tag、同一份 `SHA256SUMS.txt`，发布后回查附件。

### P1 依赖增量（2026-12-14）

配置与补全各引入一个库，都是 MIT / Apache-2.0 双许可、纯 Rust、无 `unsafe`：

| 依赖 | 版本 | 用途 | 代价 |
| --- | --- | --- | --- |
| `toml` | 0.8.23 | 解析 `$FCMD_HOME/config.toml`（serde） | 间接带 `toml_edit` / `winnow` / `indexmap` 等 9 个包 |
| `clap_complete` | 4.6 | 从同一棵 clap 命令树生成补全 | 复用 clap，不引入第二份命令定义 |

两者都满足 MSRV 1.90（`toml` 0.8 要求 1.66+）。Windows wheel 从 481 KB 增至 708 KB（+227 KB），
`uvx` 启动实测 108–122 ms，仍在 120 ms 预算附近；若后续超预算，优先把 `toml` 换成更小的解析器
或改成惰性加载，而不是牺牲 `--json` 契约。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P0 | 已落地 | `crates/fcmd-core/src/lib.rs`、`crates/fcmd-cli/src/lib.rs`、`crates/fcmd-py/src/lib.rs`、`python/fcmd/__main__.py`、`scripts/make.sh`、`.cnb.yml` | `crates/fcmd-cli/tests/cli_e2e.rs`、`scripts/ci/wheel-smoke.sh` | `803b781` |
| P1 | 进行中 | `crates/fcmd-core/src/config.rs`、`crates/fcmd-cli/src/tools/{config,completions}.rs`、`scripts/ci/build-sdist.sh`、`.github/workflows/{release-wheels,audit}.yml`（已落地：config / completions / sdist / audit / aarch64+musllinux wheel） | `crates/fcmd-core/src/config.rs` 单测、`cli_e2e.rs`、`cargo audit` | `83ea27a`、`f9af2fd` |
| P2 | 未开始 | — | — | — |

## 交接（会话结束更新）

- 当前阶段：P1（配置、补全、sdist、依赖审计、aarch64/musllinux wheel 已接入）
- 已完成：workspace / 三个 crate / 工具（doctor / hash / json / wc / config / completions / tools）/ wheel + sdist / uvx 冒烟 / 治理门禁 / 两套 CI 骨架 / 依赖审计 / 文档 / MIT 许可
- 下一步：交叉 wheel 在对应平台首次实机验证；PyPI 发布已接入 CNB（[ADR 0009](0009-cnb-pypi-publishing.md)），补 Windows wheel 的自动化；继续补工具
- 已知坑：maturin 构建需要 `PYO3_PYTHON`；Windows wheel 必须在 Windows 上构建；
  配置文件写坏时普通命令退出 3，`doctor` / `config` 仍可运行；aarch64 / musllinux 交叉 wheel 只校验标签，不在 CI 执行