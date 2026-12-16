# ADR 索引与口径

> 决策记录（Architecture Decision Record）按编号存于本目录，文件名 `NNNN-<topic>.md`。
>
> **为什么要有 ADR**：方案文档只能记录「最后选了什么」，记录不了「当时否决了什么、为什么」。
> 后者才是半年后重新讨论同一话题时最贵的信息。一条决策被推翻过三次，通常不是因为选错了，
> 而是因为没人记得前两次为什么放弃。

## 什么时候写 ADR

按 `AGENTS.md` §3 定级为 **S2** 时才写：

- 新增或修改 CLI 契约（子命令、退出码、JSON 信封）、配置 schema、持久化格式；
- 分发方式变更（PyPI 名、wheel 矩阵、安装路径）、数据迁移；
- 架构分叉（多种实质不同的可选方案，且选择代价高）；
- 协作 / 提交流程的口径分叉；
- 引入需要权衡的硬约束（体积 / 启动开销 / 跨平台）取舍。

S0（bug 修复、文案、单点改动）与 S1（跨模块但无架构分叉）**不写 ADR**，
S1 的方案写进任务描述即可。

> 一次性例外（2026-12-14）：用户要求把已落地工作全部补成 ADR，因此 0002–0007 覆盖了
> 部分本可按 S1 处理的事项（例如依赖审计）。这是补记，不改变「S1 不写 ADR」的常规口径。
>
> 第二次一次性例外（2026-12-16）：用户要求「全部写ADR」，因此 0023–0026 补记本批已落地的
> 工具自描述、搜索增强、可靠性基线与 YAML 工具；0028–0030 为 2026-12-16 追加的 S2 事项，现已全部落地。常规口径不变。

## 状态口径

`Status` 只有三个值：

| 值 | 含义 |
| --- | --- |
| `Proposed` | 已起草，待人工评审 |
| `Accepted` | 已评审通过，但仍有未开始的分期 |
| `Implemented` | 分期全部落地 |

**不使用** `Superseded` / `Deprecated`：ADR 被新方案替代或需求作废时，
连同本文件、索引行、全仓引用一起删除，追溯走 `git log -- docs/adr/`。编号不再复用。

保留「已废弃」文档的代价是：检索面被永久污染，且没人知道哪份还有效。
git 已经能做归档，仓库不需要第二套。

## 编号

文件名 `NNNN-<topic>.md`：四位数字、kebab-case，单调递增、不复用；
标题里的 `ADR NNNN` 必须与文件名一致。这三条由校验器负责（`file-name` / `number-duplicate` /
`title-number-mismatch`）。

## 新建

```bash
fcmd adr init            # 只补 TEMPLATE.md 与 README.md（已存在则保留，--force 覆盖）
fcmd adr new <slug>      # 取现有最大编号 +1，按 TEMPLATE.md 落一份草稿
```

`adr new` 优先用本目录的 `TEMPLATE.md`，标题缺省把 slug 的短横线换成空格；
`Date` 不给 `--date YYYY-MM-DD` 就不写（标准库拿不到本地时区，不猜）。

## 校验

ADR 规则只有一份实现：`fcmd adr`（Rust）。`make adr` / `make adr-check` 只是转发别名，
所以任何有 `docs/adr` 的仓库装个 `fcmd` 就能校验，不需要再拷脚本（ADR 0015）。

`fcmd adr` 是只读视图：列出还没落地的期（进行中 / 未开始）与代码落点，方便决定下一步做什么；
它不替代校验，也不参与门禁。

`fcmd adr check`（`make adr-check`）校验本目录，并入 `make check-fast`；
CI 里还有 `crates/fcmd-cli/tests/adr_repo.rs` 拿本仓库真跑一遍：

- 文件名编号与标题编号一致、编号唯一；
- `Status` 只能是 `Proposed` / `Accepted` / `Implemented`；
- 「落地状态」表存在且表头正确，状态只取 未开始 / 进行中 / 已落地 / 未采用；
- **标「已落地」的期，代码落点里的路径必须真实存在，提交列必须填 commit sha**；
- `Status=Implemented` 时不允许还有「进行中」的期；
- 「交接」小节必须有「当前阶段」与「下一步」。

`--json` 失败时明细在 `error.details[]`（`level` / `rule` / `file` / `phase` / `message`）：
按 `rule` 判定，不要匹配文案。

这条校验是本目录唯一的可信度来源：没有它的落地表只是自我声明。

## 索引

本目录不维护手工索引表。需要全貌时：

```bash
ls docs/adr/
grep -l "关键词" docs/adr/*.md
```

ADR 数量到几十份、检索开始变慢时，再引入生成索引脚本。
在那之前，手工索引只会成为又一个会漂移的副本。