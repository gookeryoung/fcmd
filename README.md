# fcmd

**一个入口，一组工具。** Rust 实现全部逻辑，Python 只负责分发与编程接口：
`uvx` 一条命令即可调用，也可以装成独立二进制。

```bash
uvx fcmd tools
uvx fcmd hash README.md
uvx fcmd doctor --json
uvx fcmd config set output json
uvx fcmd completions bash > fcmd.bash
```

> 发行名、命令名、导入名都是 `fcmd`（原名 `crab` 在 PyPI 上重名，见 ADR 0008），
> 所以 `uvx fcmd` 直接可用，不需要 `--from`。
> 支持 Windows 10+ x64 与 Linux x64（glibc 2.34+），不提供 macOS wheel。

## 现在有什么

| 工具 | 作用 |
| --- | --- |
| `fcmd doctor` | 环境自检：运行形态、平台、数据目录可写性、解释器版本 |
| `fcmd hash` | 文件 / 标准输入的 SHA-256 / SHA-512，`--json` 可批量 |
| `fcmd json` | 校验、格式化、压缩 JSON（文件或标准输入） |
| `fcmd adr` | ADR 一览与落地校验（任何有 `docs/adr` 的仓库；`--json` 给 agent） |
| `fcmd wc` | 行数、词数、字节数（Windows 原生没有 `wc`） |
| `fcmd config` | 读写 `$FCMD_HOME/config.toml`（`output` / `color` / `quiet`） |
| `fcmd completions` | 生成 bash / zsh / fish / PowerShell / elvish 补全脚本 |
| `fcmd tools` | 工具索引：按分类分组（内置垫底），直接遍历 clap 命令树，不会漂 |

不带参数运行 `fcmd` 会打印同一份分类索引；终端里默认着色，遵循 `NO_COLOR` 与 `--color`。

设计约束只有三条：**一个入口**（不按工具拆 PyPI 包）、**一套退出码**、**每个工具都有 `--json`**。

## 开发

```bash
make preflight     # 开工体检
make check-fast    # 秒级门禁：台账 + 文档 + ADR + fmt + clippy
make check         # 完整门禁：加 cargo test
make adr           # ADR 未落地项一览（只读；由 fcmd adr 提供）
make wheel         # 构建 wheel（PyO3）
make sdist         # 构建 sdist（源码包，校验文件齐全）
make wheel-smoke   # 构建 + uvx 安装 + 冒烟
make audit         # 依赖漏洞审计（RustSec）
```

架构与决策见 `docs/adr/0001-toolkit-architecture-and-distribution.md`，
CLI 契约见 `docs/specs/0001-cli-contract.md`，环境与命令见 `docs/development.md`。

## 目录

```text
crates/fcmd-core/   共享运行时：上下文、输出信封、退出码
crates/fcmd-cli/    clap 解析 + 工具注册表 + 各工具实现
crates/fcmd-py/     PyO3 薄壳（无业务逻辑），产出 wheel 内的 _fcmd 扩展
python/fcmd/        Python 包：console script 与 python -m fcmd
scripts/            治理门禁、CI 脚本、git 钩子
docs/               ADR / 规格书 / 开发与发布指南
```

## 许可

MIT，见 [LICENSE](LICENSE)。