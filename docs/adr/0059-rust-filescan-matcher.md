# 0059 filescan 规则匹配下沉 Rust（Maturin / PyO3）

- 状态：提案（待评审）
- 日期：2026-12-02
- 需求卡片：[0059](../requirements/0059-rust-filescan-matcher.md)
- 关联：[0019](0019-filescan.md)（filescan 的规则 / 并行 / 基准设计）、
  [0058](0058-daemon-thread-pool.md)（扫描线程池已改为守护池）、[0001](0001-layering.md)（分层）

## 背景

`filescan` 在真实语料上慢在**规则匹配**，不在 I/O、解码或哈希。本机（Windows、`.venv`
Python 3.14.6、语料 `.bench-tmp/corpus` 5000 个 4 KiB 文件 / 22.0 MB）实测：

| 阶段 | 耗时 | 占比 | 说明 |
|---|---:|---:|---|
| `re.Pattern.search` 720 万次 | 3.71 s | **67%** | `_collect_matches` 逐行 × 16 条内置规则 |
| 读文件 + 解码 | 0.14 s | 2.5% | 22 MB，`decode_text` 走 `DEFAULT_ENCODINGS` |
| 其余（遍历 / 统计 / 命中构造） | 1.69 s | 30% | `cProfile` 总 5.55 s |

隔离对照（workers=1，同一语料）：1 条关键词规则 0.29 s（75.9 MB/s、17292 文件/s）→
16 条内置正则 3.03 s（7.2 MB/s、1648 文件/s）。**规则匹配部分 2.74 s / 3.03 s = 90%**，
与语料大小无关（20 × 2 MiB 大文件场景同样是 7.6 MB/s 的纯 CPU 吞吐）。

其它候选热点已排除：

| 候选 | 实测 | 结论 |
|---|---|---|
| 哈希（`hash` / `dup`） | md5 1175 MB/s、sha256 4295 MB/s（OpenSSL） | 排除 |
| 编解码（`textio`） | `detect_encoding` 2.8 ms、`decode_text` 5.3 ms、`splitlines` 10.2 ms（9 MB） | 排除 |
| 重复文件 | 5000 文件 1.8 s，热点在 `concurrent/futures/_base.py:193 as_completed` | 排除（IO/调度等待） |
| 内容搜索 | 45 万次 lambda 0.07 s，合计 0.37 s | 排除 |
| 线程数 | `workers=4` 3.62 s vs `workers=1` 3.22 s | 排除（GIL） |

**Rust 侧能力已实测**（探针 crate `.bench-tmp/rsprobe`，PyO3 0.28 + `regex` 1.12 + `abi3-py310`）：

| 实验 | Rust | Python | 倍数 |
|---|---:|---:|---:|
| 12 条无 lookaround 规则，0.85 MB / 18000 行 | 3.2 ms | 59.0 ms | **18.2×** |
| 16 条规则（4 条 lookaround 已改写为「无断言正则 + 手工边界校验」） | 6.4 ms | 89.8 ms | **14.1×** |
| 4 条 lookaround 原样交给 `fancy-regex` | 95.1 ms | 23.6 ms | **0.25×（更慢）** |
| 混合（12 条 `regex` + 4 条 `fancy-regex`） | 98.5 ms | 88.6 ms | 0.9×（零收益） |
| 10 条规则 / 5000 文件 / 20.9 MB，1 线程 | 0.086 s（242 MB/s） | — | — |
| 同上，8 线程**释放 GIL** | 0.043 s（488 MB/s） | — | 相对持 GIL 128 MB/s **3.8×** |

端到端投影（5000 文件）：现状 read+decode+Python 匹配 2.82 s；read+decode 0.14 s +
Rust 匹配 0.16 s → **0.30 s，9.4×**。

两条硬结论：

1. `fancy-regex` 是死路（慢 4×，混合方案零收益），**必须把 4 条 lookaround 规则改写成
   「无断言正则 + 命中后校验相邻字符是否落在规则自身的字符集」**，全部 16 条才都能进
   Rust `regex`。改写式已在 10 个正反样本上与 Python 原正则的 `finditer` span 列表逐一比对，
   **完全一致**。
2. 原生侧**必须 `allow_threads`（PyO3 0.28 更名为 `detach`）**：持 GIL 时线程池反而随线程数
   变慢（1→4 线程 0.086 s→0.164 s），释放后 4 线程 0.052 s、8 线程 0.043 s。这条直接决定
   「线程池还是进程池」的取舍（见 D6）。

## 决策

| 编号 | 决策 | 被否决的方案（原因） | 落点 |
|---|---|---|---|
| D1 | 原生层只做**规则匹配内核**：编译期 `compile(patterns) -> bad_idx`、运行期 `scan(text) -> Vec<(rule_idx, line_no, start, end)>`；不做遍历、不做解码、不做报告 | 把整个 `walk + read + decode` 搬进 Rust（收益只有 0.14 s / 5%，却要把 `_classify_entry` / 跳过规则 / 符号链接 / 取消语义全部复刻一遍） | `rust/fcmd-native/src/lib.rs` |
| D2 | 原生扩展是**可选加速器**：`src/fcmd/shared/native.py` 用 `importlib.util.find_spec` 探测，缺失即走现有 `compile_matcher` + `_collect_matches`，行为与今天逐字节相同 | 设为必装依赖（`pip install fcmd` 就强制要 Rust 工具链或平台 wheel，非扫描类命令占多，收益为零却把安装面扩大） | `src/fcmd/shared/native.py` |
| D3 | 4 条 lookaround 内置规则改写为「无断言正则 + 边界校验」：`cn_id`、`cn_phone`、`bank_card`、`credit_code`，边界字符集取规则自身字符类 | 用 `fancy-regex` 兜底（慢 4×，混合方案 0.9× 零收益，实测见背景表）；保留 lookaround 只让 12 条走 Rust（收益从 14× 掉到约 2.5×，因为 4 条仍占 23.6 ms） | `_builtin.py`、`_matcher.py` |
| D4 | 边界校验在**两处同源**：Python 侧 `compile_matcher` 生成的包装对象与 Rust 侧共用同一份「正则 + 前/后字符集」定义，由 `_builtin.py` 单点声明 | Python 与 Rust 各写一套边界逻辑（两份实现必然漂移，差分测试也只能事后发现） | `_builtin.py`（`Boundary` 字段）、`_matcher.py` |
| D5 | 偏移一律用**字节偏移**：Rust 返回 `start/end` 为 UTF-8 字节，Python 侧按行缓存「字节→字符」映射再交给 `_build_match` | 让 Rust 直接算字符偏移（每行都要遍历字符计数，抵消掉一部分收益，且与 `_normalize_line` 的 boundaries 表对不上） | `_engine.py` `_build_match` 调用点 |
| D6 | 原生可用时**优先走线程池**（`use_processes` 降级为 `False`），进程池仅在原生缺失时保留 | 原生可用仍走进程池（`spawn` 子进程每批 IPC + 初始化开销，实测批上限 `_PROCESS_MAX_CHUNK=64`，5000 文件要 79 个批次的往返；且进程池在本沙箱直接 `PermissionError` 起不来） | `_engine.py:1905` |
| D7 | 构建换 `maturin` 作为 **native 子包的构建后端**，主包 `fcmd` 保持 hatchling 纯 Python；两者同仓、同版本号、分开出包 | 主包整体换 maturin（`requires-python >=3.10` 需要为 3 平台 × 多 Python 出 wheel，CI 时间翻数倍；且纯 Python 用户被迫下载二进制） | `pyproject.toml`、`rust/fcmd-native/pyproject.toml` |
| D8 | 编译产物按 `abi3-py310` 出 **一次编译、3.10+ 通用** 的 wheel；CI 只跑 `ubuntu-latest` × 3.10/3.13/3.14 验证**导入与差分**，wheel 由 `release.yml` 在原生 runner 矩阵里出 | 每 Python 版本单独编译（CI 时间 ×3，且与 C3 的 abi3 要求冲突） | `.github/workflows/` |

## 口径（C1..Cn → 落点）

| # | 约束 | 落点 |
|---|---|---|
| C1 | 只优化实测主导热点（≥50% 总耗时） | 本 ADR「背景」表：规则匹配 90%；`bench_filescan.py` 前后对比 |
| C2 | 方案含降级、构建、回退开关、收益/代价量化 | D2（降级）、D7 / D8（构建）、「边界与代价」的 `FCMD_NATIVE=0` 回退开关与体积/分发代价 |
| C3 | maturin 构建 + abi3，一份源码跑 3.10/3.13/3.14 | `rust/fcmd-native/Cargo.toml`（`abi3-py310`）、CI matrix |
| C4 | 目标阶段 ≥3×，端到端不低于现基线 | `tests/apps/filescan/bench_filescan.py`、新增 `tests/apps/filescan/test_native_matcher.py` |
| C5 | 命中集合 / 明细 / 统计 / 取消语义逐字节一致；缺失时行为不变 | 差分用例（同语料 Python/Rust 双跑 `==`）+ 全量 `tests/apps/filescan/` |

## 分期

| 期 | 内容 | 门禁 |
|---|---|---|
| P0 | 4 条 lookaround 规则改写（纯 Python，不引入 Rust）：`_builtin.py` 加边界字符集、`_matcher.py` 生成「无断言正则 + 校验」包装、补正反样本用例 | `make check-fast` + `make test`；`bench_filescan.py --check` 不低于基线 |
| P1 | `rust/fcmd-native` crate + `shared/native.py` 探测层 + `compile` / `scan` 两个函数；Python 侧差分用例 | 三版本导入 + 差分全绿 |
| P2 | `_engine._collect_matches` 接线（D5 偏移映射、D6 调度切换），保留纯 Python 路径 | 全量 `tests/apps/filescan/` + `bench_filescan.py --check` |
| P3 | 打包：`maturin` 出 native wheel、`release.yml` 矩阵、README / 安装说明 | CI 全绿 + 本地 wheel 安装验证 |

## 边界与代价

- **体积**：探针 crate 产出的 `.pyd` 1.8 MB、wheel 0.74 MB；`import` 成本 0.43 ms，子进程 wall 仅 +0.7 ms，可忽略。
- **分发**：PyPI 主包保持纯 Python；原生 wheel 走独立发行名（`fcmd-native`），`pip install fcmd` 不强制。
- **回退开关**：环境变量 `FCMD_NATIVE=0` 强制走纯 Python（用于排查「Rust 与 Python 结果不一致」），默认自动探测。
- **不做的事**：不改 `walk_files` / 文档抽取 / 报告渲染；不做 SIMD / `memmap` 优化（`memchr`、`memmap2` 已可用但当前 I/O 不是瓶颈）；`aho-corasick` 全字节多模式扫描实测更慢（7 MB/s），只留给纯关键词场景。
- **已知坑**：`credit_code` 的边界字符集是 `[0-9A-HJ-NPQRTUWXY]` 而非 `isalnum`（尾部 `X` 属字母但不属该集合，用 `isalnum` 会误判）；`_normalize_line` 开启时匹配跑在 NFKC 文本上，偏移必须经 boundaries 表回查。

## 落地状态

- P0–P3 均未开始（本 ADR 为提案，等待方案评审）。

## 交接

- 下一步：评审通过后先做 P0（纯 Python 改写，可独立验收），再起 `rust/fcmd-native`。
- 已知坑：本机 `make` 不可用（`uv` 报 `F:\DevCache\uv\.lock: 拒绝访问 (os error 5)`），门禁需手工等价命令；`cargo` 只能 `--offline`（schannel `SEC_E_NO_CREDENTIALS`）。
