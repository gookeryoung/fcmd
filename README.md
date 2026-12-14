# crab

**一个入口，一组工具。** Rust 实现全部逻辑，Python 只负责分发与编程接口：
`uvx` 一条命令即可调用，也可以装成独立二进制。

```bash
uvx --from crab-cli crab tools
uvx --from crab-cli crab hash README.md
uvx --from crab-cli crab doctor --json
uvx --from crab-cli crab config set output json
uvx --from crab-cli crab completions bash > crab.bash
```

> PyPI 上的发行名是 `crab-cli`，命令行名是 `crab`（两者不同名，uvx 需要 `--from`）。
> P0 尚未发布到 PyPI；本地验证用 `uvx --from ./dist/<wheel 文件> crab ...`。
> 支持 Windows 10+ x64 与 Linux x64（glibc 2.17+），不提供 macOS wheel。

## 现在有什么

| 工具 | 作用 |
| --- | --- |
| `crab doctor` | 环境自检：运行形态、平台、数据目录可写性、解释器版本 |
| `crab hash` | 文件 / 标准输入的 SHA-256 / SHA-512，`--json` 可批量 |
| `crab json` | 校验、格式化、压缩 JSON（文件或标准输入） |
| `crab wc` | 行数、词数、字节数（Windows 原生没有 `wc`） |
| `crab config` | 读写 `$CRAB_HOME/config.toml`（`output` / `color` / `quiet`） |
| `crab completions` | 生成 bash / zsh / fish / PowerShell / elvish 补全脚本 |
| `crab tools` | 工具索引（直接遍历 clap 命令树，不会漂） |

设计约束只有三条：**一个入口**（不按工具拆 PyPI 包）、**一套退出码**、**每个工具都有 `--json`**。

## 开发

```bash
make preflight     # 开工体检
make check-fast    # 秒级门禁：台账 + 文档 + ADR + fmt + clippy
make check         # 完整门禁：加 cargo test
make adr           # ADR 未落地项一览（只读）
make wheel         # 构建 wheel（PyO3）
make sdist         # 构建 sdist（源码包，校验文件齐全）
make wheel-smoke   # 构建 + uvx 安装 + 冒烟
make audit         # 依赖漏洞审计（RustSec）
```

架构与决策见 `docs/adr/0001-toolkit-architecture-and-distribution.md`，
CLI 契约见 `docs/specs/0001-cli-contract.md`，环境与命令见 `docs/development.md`。

## 目录

```text
crates/crab-core/   共享运行时：上下文、输出信封、退出码
crates/crab-cli/    clap 解析 + 工具注册表 + 各工具实现
crates/crab-py/     PyO3 薄壳（无业务逻辑），产出 wheel 内的 _crab 扩展
python/crab/        Python 包：console script 与 python -m crab
scripts/            治理门禁、CI 脚本、git 钩子
docs/               ADR / 规格书 / 开发与发布指南
```

## 许可

MIT，见 [LICENSE](LICENSE)。