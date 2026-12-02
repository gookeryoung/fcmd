# 需求卡片：filescan 规则匹配下沉 Rust（Maturin / PyO3）

- 编号：0059（卡片存 `docs/requirements/0059-rust-filescan-matcher.md`）
- 来源 / 提出人：用户（本会话提出）
- 日期：2026-12-02
- 关联 ADR：[0059](../adr/0059-rust-filescan-matcher.md)

> 本卡片是**需求原文与约束编号的唯一副本**：ADR 只引用 C1..Cn，不复制原文；需求澄清后先改这里，再同步 ADR「口径」表。

## 需求原句（逐字）

> 针对使用MATURIN实现性能优化，尤其是耗时的部分，制定可行方案。

## 可实施约束（C1..Cn）

| # | 需求句（原文片段） | 可实施约束 | 涉及模块 | 验收方式 |
|---|---|---|---|---|
| C1 | 「尤其是耗时的部分」 | 只对**实测证明占主导**的热点做原生加速；方案必须先给出本机分阶段计时与热点归因，且被优化的阶段占该工具总耗时 ≥ 50%，否则不立项 | `apps/filescan` | 本卡「现状影响面」的实测表 + `tests/apps/filescan/bench_filescan.py` |
| C2 | 「制定可行方案」 | 方案必须包含：可选依赖与降级路径、构建工具链、离线/CI 构建方式、回退开关、收益与代价（体积 / 分发 / 维护）的量化对比 | 仓库级 | ADR 决策表 D1–D8 无「待定」 |
| C3 | 「使用MATURIN」 | 构建必须由 `maturin` 完成并产出 `abi3` wheel；同一份 Rust 源码要能按 `requires-python >= 3.10` 一次编译、在 3.10 / 3.13 / 3.14 上通用 | `rust/fcmd-native`、`pyproject.toml` | CI 三版本 matrix 全部通过 |
| C4 | 「实现性能优化」 | 目标阶段（规则匹配）在固定语料上相对当前实现 **≥ 3×**；端到端 `filescan` 基准不低于 `bench_filescan.py` 现基线 | `apps/filescan/_engine.py` | `bench_filescan.py --check` + 新增 rust 前后对比用例 |
| C5 | 「性能优化」（不改语义） | 命中规则集合、命中明细的 `(行号, 起止偏移, 上下文)`、统计口径、取消语义与当前逐字节一致；原生扩展缺失时行为与今天完全相同 | `apps/filescan` | 全量 `tests/apps/filescan/` + 差分用例（同一语料 Python/Rust 双跑对比） |

## 现状影响面（候选，待 ADR 核实）

| # | 疑似受影响能力 | 候选位置 | 备注 |
|---|---|---|---|
| 1 | 逐行 × 逐规则匹配 | `src/fcmd/apps/filescan/_engine.py:992` `_collect_matches` | **实测占 filescan 总耗时 90%**（5000 文件 / 22.0 MB：16 条内置正则 3.03 s，`re.Pattern.search` 720 万次占 3.71 s / 5.55 s） |
| 2 | 规则编译 | `src/fcmd/apps/filescan/_matcher.py:244` `compile_matcher` | 返回 `re.Pattern`；`MATCH_KEYWORD` 走 `re.escape` + `(?<!\w)…(?!\w)`，其余 `re.compile(pattern, flags)` |
| 3 | 规则集编译入口 | `src/fcmd/apps/filescan/_engine.py:1867` | `compiled = tuple(compile_rule(rule) for rule in ruleset.rules if rule.id in referenced)` |
| 4 | 16 条内置规则 | `src/fcmd/apps/filescan/_builtin.py:26/36/50/150` | `cn_id` / `cn_phone` / `bank_card` / `credit_code` 用了 Python 专有 lookaround，Rust `regex` crate 编译失败 |
| 5 | 归一化 | `src/fcmd/apps/filescan/_engine.py:866` `_normalize_line` | NFKC + 逐簇 boundaries，匹配在归一化文本上、偏移回查原文，原生侧必须复现 |
| 6 | 命中构造 | `src/fcmd/apps/filescan/_engine.py:919` `_build_match` | 依赖 `match.span()`，原生侧需返回字节偏移并映射回字符偏移 |
| 7 | 调度 | `src/fcmd/apps/filescan/_engine.py:1740` / `:1769` / `:1905` | 已有进程池（`PROCESS_MIN_FILES=512`、`PROCESS_MIN_BYTES=2 MiB`、`_PROCESS_MAX_CHUNK=64`）与守护线程池两条路径 |
| 8 | 打包与分发 | `pyproject.toml:196`（hatchling）、`.github/workflows/release.yml:72`（`uv build`） | 当前 PyPI 产物是**纯 Python** sdist + wheel，引入原生扩展后必须换构建后端 |
| 9 | 基准基线 | `tests/apps/filescan/bench_filescan.py` | `BASELINES` 7 组，`DEFAULT_MIN_RATIO = 0.5` |

## 未决问题

- [x] 热点在哪？→ 规则匹配，占 filescan 总耗时 90%（见 ADR「背景」实测表）。
- [x] Rust `regex` 能否编译全部 16 条内置规则？→ 不能，4 条 lookaround 需先改写；改写后 10 个正反样本上 span 完全一致。
- [x] 是否值得做成必装依赖？→ 不值得：非扫描类命令占多，故走**可选扩展 + 纯 Python 回退**。
- [x] 线程池在原生侧释放 GIL 后能否并行？→ 能，8 线程 488 MB/s vs 持 GIL 128 MB/s（3.8×）。
- [ ] 需求方确认：是否接受「PyPI 主包继续保持纯 Python、原生 wheel 另发一个发行名」的分发方式（影响 `pip install` 的用户体验）。

## 卡点

- [x] 每条需求句都有 C 编号约束（无遗漏、无「待定」）
- [ ] 未决问题全部有结论，需求方确认（剩最后一条分发方式确认）
