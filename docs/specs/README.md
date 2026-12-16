# 规格书目录（specs）

> 规格书描述**当前系统的形状**：格式、矩阵、字段、阈值、目录布局。
> 它不是决策记录（那是 `docs/adr/`），也不是教程（那是 `docs/*.md`）。

## 为什么需要这一层

三件不同的事混在一起时，文档必然失真：

| 类型 | 回答的问题 | 生命周期 | 存放位置 | 编号 |
| --- | --- | --- | --- | --- |
| **ADR** | 「为什么选 A 不选 B」 | 决策被推翻时替代或删除 | `docs/adr/` | `NNNN` |
| **规格书** | 「现在的格式 / 矩阵 / 阈值是什么」 | 随实现演进，**以代码为准** | `docs/specs/` | `S` + `NNNN` |
| **指南** | 「怎么用 / 怎么构建」 | 随用法演进 | `docs/*.md` | 无 |

## 编号规则

- 格式 `S` + 四位数字：`S0001`、`S0002`……
- **编号是主键，文件名与标题都可以改，编号不能改。** 引用一律写编号（`见 S0001`）。
- 编号不复用。规格书作废时**直接删除**文件与索引行，追溯走 `git log -- docs/specs/`。
- 新建规格书取「当前最大编号 + 1」。

## 与代码的关系（最重要的一条）

**规格书不是真相来源，代码才是。** 规格书是代码的**快照 + 可读说明**。

- 规格书里的字段 / 路径必须能在代码里找到对应位置；
- 代码改了而规格书没改 → 这是缺陷，不是「文档滞后」；
- `make doc-lint` 校验规格书编号与引用的文件是否存在。

## 现有规格

| 编号 | 规格 | 内容 | 主要来源 |
| --- | --- | --- | --- |
| [S0001](0001-cli-contract.md) | CLI 契约 | 命令树、全局开关、退出码、JSON 信封、环境变量 | `crates/fcmd-cli/src/lib.rs`、`crates/fcmd-core/src/output.rs` |
| [S0002](0002-distribution.md) | 分发与版本 | 发行名、wheel 矩阵、uvx 用法、版本源、Python API | `pyproject.toml`、`crates/fcmd-py/src/lib.rs` |
| [S0003](0003-tool-contracts-text-data.md) | 文本与数据工具契约 | `code` / `url` / `xml` / `regex` / `toml` / `yaml` / `env` / `ini` / `path` / `stat` / `wc` / `csv` / `diff` / `id` / `rand` / `date` / `conv` / `color` / `case` / `text` / `math` / `ip` 的 `data` 与错误语义 | `crates/fcmd-cli/src/tools/{data,text,calc,file}/` |
| [S0004](0004-tool-contracts-dev-files.md) | 开发与文件工具契约 | `hash` / `filetime` / `json` / `which` / `search` / `rename` / `git` 的 `data` 与错误语义 | `crates/fcmd-cli/src/tools/{file,data,repo}/` |
| [S0005](0005-tool-contracts-governance.md) | 治理与发布工具契约 | `doctor` / `adr` / `check` / `bump` / `release` / `toolchain` / `config` / `completions` / `info` / `tools` / `schema` 的 `data` 与错误语义 | `crates/fcmd-cli/src/tools/{builtin,repo}/` |
| [S0006](0006-tool-contracts-system.md) | 系统工具契约 | `sysinfo` / `taskk` 的 `data`、平台采集与错误语义 | `crates/fcmd-cli/src/tools/system/{sysinfo,taskk}.rs` |
| [S0007](0007-tool-contracts-text.md) | 文本工具契约 | `ascii` / `pad` 的 `data` 与错误语义 | `crates/fcmd-cli/src/tools/text/{ascii,pad}.rs` |
| [S0008](0008-tool-contracts-time.md) | 时间工具契约 | `time` 的时区约定、`data` 与错误码 | `crates/fcmd-cli/src/tools/calc/time.rs` |

## 什么时候写规格书

- 出现**对外格式**（配置、协议字段、JSON 输出）时；
- 出现**矩阵或阈值**（支持哪些平台、启动预算）时；
- 某份文档里有会被反复引用的**表格**时。

不写规格书的情况：一次性方案、已废弃的规划、纯决策取舍（写 ADR）。

## 维护约定

- 单份 ≤ 16 KB；超限先拆文件（`make doc-lint` 会卡）。
- 每份规格书顶部标注 `规格编号` / 来源代码 / 最后核对日期 / 相关 ADR / 相关 `H#`。
- 规格书之间不互相复制字段定义，用编号 + 链接。
- 改了对外格式、退出码或分发方式 → **同一轮**更新对应规格书（`AGENTS.md` §3.2）。