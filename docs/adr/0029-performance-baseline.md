# ADR 0029: 性能基线与回归门禁

Status: Implemented
Date: 2026-12-16
Related: `scripts/ci/bench.py`、`Makefile`、`docs/perf.md`、`docs/benchmarks/`、`docs/development.md`、`docs/releasing.md`、[ADR 0014](0014-binary-installer-feature-switches-and-sdk.md)、[ADR 0017](0017-command-categories.md)

## 背景

项目一直强调启动开销与二进制体积（ADR 0014 的 feature 裁剪、AGENTS §5.2「引入并发前先测启动预算」），但仓库目前没有任何可重复的性能基线：没有 `bench/`、没有 `docs/benchmarks/`，`docs/` 里也没有性能指标。每次新增 clap 命令、扩大 `info` / `schema` 输出、增加依赖（例如 YAML 解析库）或改动搜索 / 哈希遍历逻辑，是否让冷启动和常用工作负载变慢，只能靠感觉判断。

性能测试容易走向两个极端：只在单元测试里断言毫秒数，会在共享 CI 与不同机器上随机失败；或者完全不做基线，等用户抱怨才发现退化。需要一套可重复、可比较、但不把噪声变成门禁的方案。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
| --- | --- | --- | --- | --- | --- |
| D1 | 测试载体 | 新增 `scripts/ci/bench.py`（Python 标准库 only），通过 `cargo build --release -p fcmd-cli --message-format=json` 找到 release 二进制，使用 `subprocess` + `time.perf_counter_ns()` 计时；临时目录中生成固定夹具并设置临时 `FCMD_HOME` | 不新增 Rust benchmark 依赖；Python 3.10+ 已是仓库开发前提；标准库跨 Windows / Linux 都能跑；测的是真实进程启动而非内部函数 | ①`criterion` 基准库：新依赖且不能测进程冷启动；②依赖外部 `hyperfine`：未保证每台开发机与 CI 都安装；③在单元测试里用 `Instant` 断言耗时：受机器负载影响大、必然偶发红；④只记录二进制体积：漏掉解析 / 遍历性能退化 | `scripts/ci/bench.py`、`Makefile` |
| D2 | 场景集合 | 固定一组可复现场景：`version`（`fcmd --version` 启动下限）、`info_json`（`fcmd info --json`）、`schema_json`（`fcmd schema --json`）、`hash_4m`（4 MiB 文件 SHA-256）、`json_check_1m`（1 MiB JSON `--check`）、`search_content`（固定 500 个文件 / 每文件 20 行，搜索 `needle --json`）、`yaml_to_json`（固定约 200 行 YAML） | 覆盖启动 + 元命令 + 文件遍历 + 数据解析，都是无网络、确定性的本地操作；每个场景只依赖固定大小夹具；可在一次运行中全部跑完 | ①场景太多：执行慢且维护夹具成本高；②只测启动：漏掉搜索 / 解析退化；③用真实仓库当夹具：随仓库增长基线漂移、结果不可比 | `scripts/ci/bench.py` |
| D3 | 统计口径与结果格式 | 每个场景 1 次预热 + 默认 21 次采样，输出中位数（`median_ms`）与 p95（`p95_ms`，nearest-rank）；结果落盘 JSON，顶层 `schema_version: "fcmd-bench/1"`，含时间、`fcmd_version`、os、arch、rustc 版本、二进制字节数与各场景明细 | 中位数抗抖动；p95 暴露偶发卡顿；记录环境元数据避免跨机器误比；JSON 便于归档和程序比较 | ①只报平均值：易被单次抖动拉偏；②只报最快一次：掩盖真实退化；③输出纯文本：难以自动比较；④不记录机器 / 版本：换了机器就误报回归 | `scripts/ci/bench.py`、`docs/benchmarks/` |
| D4 | 存储与门禁位置 | 结果文件存 `docs/benchmarks/YYYY-MM-DD-<os>-<arch>.json`；当前摘要写入 `docs/perf.md`；`make bench` 仅供手动 / 发版前运行，不进入 `make test` / `make check-fast` / 常规 CI；P1 增加 `--compare <baseline.json>` 手动回归比较模式 | `docs/benchmarks/**` 已被 `fcmd check` 豁免内容规则，适合存历史快照；普通门禁保持秒级与确定性；比较模式只在显式指定基线时失败，不把噪声变成默认阻断 | ①每次 CI 跑基准并设硬阈值：共享 runner 噪声导致偶发红；②不落盘基线：无法追踪版本间变化；③把基准塞进 `cargo test`：拖慢日常内环并违反 H7 确定性 | `Makefile`、`scripts/make.sh`、`docs/perf.md`、`docs/benchmarks/` |
| D5 | 回归比较规则 | `--compare` 仅在环境元数据匹配（os / arch / rustc / fcmd_version 由调用方显式确认）时比较；场景中位数超过基线 1.5 倍且绝对增量 ≥ 5ms（启动场景）或超过 1.3 倍且绝对增量 ≥ 20ms（工作负载场景）才报告回归；发版清单要求记录基线与变化说明 | 双重阈值（相对 + 绝对）过滤极小毫秒数的抖动；分类阈值符合启动与批量负载的噪声特征；版本变化时更新基线随发布说明一起提交 | ①纯相对阈值：1ms → 2ms 也会报红；②纯绝对阈值：大数值退化比例被忽略；③自动覆盖基线不评审：慢性退化被吞掉；④跨机器比较：CPU / 文件系统差异淹没代码影响 | `scripts/ci/bench.py`、`docs/perf.md`、`docs/releasing.md` |

## 不变量

- **I1 确定性夹具**：基准场景不联网、不读取真实用户文件、不写真实 `$FCMD_HOME`；临时目录在退出时清理；同一场景夹具大小与内容固定。
- **I2 结果可追溯**：每份结果 JSON 必须带 `schema_version`、时间、fcmd 版本、OS、架构、rustc 版本、二进制字节数与场景采样配置；字段只增不改。
- **I3 日常门禁不被计时污染**：`make test` 与 `make check-fast` 不运行基准、不包含任何耗时断言；性能基准只能由显式 `make bench` 或比较模式触发。
- **I4 环境匹配**：默认不比较不同 OS / 架构 / rustc / fcmd 版本的结果；跨环境比较必须由调用方显式选择并自行承担噪声风险。
- **I5 基线随改动更新**：有意性能变化或新增重依赖的提交 / 发布说明必须给出基线前后对比与取舍说明；未测量不得编造数字。

## 方案

### 脚本与命令

```text
python3 scripts/ci/bench.py --runs 21 --out docs/benchmarks/YYYY-MM-DD-<os>-<arch>.json
python3 scripts/ci/bench.py --compare docs/benchmarks/<baseline>.json
```

- `make bench`：构建 release 二进制后运行默认场景并写临时结果（不自动改仓库文件）；
- `make bench-compare`：传入 `BASELINE=...` 显式比较；
- 脚本参数：`--runs N`、`--scenarios a,b,c`、`--out FILE`、`--compare FILE`、`--json`（结果到 stdout）；
- 场景默认只跑固定夹具，通过 `--scenarios` 可缩短本地调试。

### 结果 JSON 形状

```json
{"schema_version":"fcmd-bench/1","generated_at":"2026-12-16T12:00:00Z","fcmd_version":"0.5.5","os":"windows","arch":"x86_64","rustc":"rustc 1.100.0","binary_bytes":12345678,"scenarios":[{"id":"version","command":["fcmd","--version"],"runs":21,"warmup":1,"median_ms":12.3,"p95_ms":15.1}]}
```

### 比较与发版流程

1. 发版前或性能相关改动后，在固定机器上 `make bench` 生成结果；
2. 与上一份同环境基线 `--compare`，确认没有触发双重阈值；
3. 如为有意变化，提交新基线 JSON 并更新 `docs/perf.md` 的摘要表与原因；
4. 发布说明引用变化百分比（由脚本计算，不手编）。

### 兼容与迁移

- 不修改 fcmd 命令行为、JSON 信封或退出码，只新增脚本、make 目标与文档目录；
- 无既有基线需迁移；首次运行（P0）生成第一份基线；
- 回滚：删除脚本与 make 目标即可，不影响产品二进制。

### 边界与例外

- 基准依赖机器负载；在共享 CI 或笔记本插电状态变化时结果波动属于正常噪声，比较模式不作为普通 CI 阻止合入门禁；
- `version` / `info_json` / `schema_json` 主要反映启动与 clap 树构建成本，不替代 microbenchmark；
- Python 脚本只做流程编排与统计，不承载产品业务逻辑（H4 同样适用于治理脚本边界）；
- 二进制体积只记录 `--release` 默认 `full` 构建，feature 裁剪体积变化另行按需测量。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| 脚本自检 | `python3 -m py_compile scripts/ci/bench.py`；`--runs 1 --scenarios version` 在临时目录跑通并输出合法 JSON；不联网 / 临时目录清理 | `scripts/ci/bench.py` |
| CI E2E | `make bench` 目标可手动触发；`make test` 与 `make check-fast` 不调用 bench（检查 Makefile 依赖） | `Makefile`、`scripts/make.sh` |
| 文档 | `docs/perf.md` 基线表存在且 `docs/benchmarks/*.json` 符合 `fcmd-bench/1`；`make check-fast` 通过 | `make check-fast` |

## 分期

| 期 | 内容 | 风险 |
| --- | --- | --- |
| **P0** | `scripts/ci/bench.py` 固定场景与 JSON 输出；`make bench`；首次基线文件与 `docs/perf.md`；开发文档说明 | 低：不改产品代码，脚本不进入默认门禁 |
| **P1** | `--compare` 环境校验与双重阈值比较；`make bench-compare`；发版清单补充性能基线确认项 | 低到中：阈值需过滤噪声，避免误报 |

## 后果

- **正向**：启动与常用工作负载有可重复基线；新增工具或依赖导致的慢化可被发现；历史快照可追溯；不需要新依赖或改变产品契约。
- **负向**：需要维护夹具与基线文件；跨机器比较仍受限；发版流程多一项手动确认。
- **风险与缓解**：噪声导致误报 → 中位数 + p95、双重阈值、默认不阻断 CI；夹具漂移 → 大小与内容固定并随脚本版本管理；基线过期 → 发布说明与 `docs/perf.md` 同轮更新。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
| --- | --- | --- | --- | --- |
| P0 | 已落地 | `scripts/ci/bench.py`、`Makefile`、`scripts/make.sh`、`docs/perf.md`、`docs/benchmarks/2026-12-16-windows-x86_64.json`、`docs/development.md` | `python -m py_compile scripts/ci/bench.py`；`--runs 1 --scenarios version --json`；全场景 `--runs 3` 冒烟；`make bench RUNS=2 SCENARIOS=version` | `80e173c` |
| P1 | 已落地 | `scripts/ci/bench.py`（`--compare` 环境匹配与双重阈值）、`scripts/make.sh`（`bench-compare`）、`docs/releasing.md` 发版清单 | 同环境基线对比退出 0；改写 `os` 的基线对比退出 2（拒绝比较） | `80e173c` |

## 交接（会话结束更新）

- 当前阶段：已落地（Implemented）；P0 与 P1 全部完成（2026-12-16 用户确认依次完成 0027–0030）
- 已完成：`bench.py` 固定 7 场景、1 预热 + 21 采样、median/p95、`fcmd-bench/1` 结果 JSON 与元数据；`--compare` 校验 os/arch/rustc/fcmd_version 并按启动 / 工作负载双重阈值判回归；`make bench` / `make bench-compare BASELINE=...`；首发 Windows x86_64 基线（实测写入 JSON 与 `docs/perf.md`）；发版清单补充基线条目
- 下一步：发版前在目标平台跑 `make bench` 并在环境一致时对比最近基线；有意性能变化时提交新基线 JSON、更新 `docs/perf.md` 摘要表并在发布说明写明原因
- 已知坑：不要在 `make test` 或普通 CI 里加耗时断言；比较前确认同 OS / 架构 / rustc / fcmd 版本；不要编造未实测的体积或耗时数字；`--runs 1` 的 p95 等于单次采样，只用于冒烟