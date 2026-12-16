# ADR 0024: 搜索增强：过滤、上下文、单文件与严格 UTF-8

Status: Implemented
Date: 2026-12-16
Related: `crates/fcmd-cli/src/tools/file/search.rs`、[S0001](../specs/0001-cli-contract.md)、[S0004](../specs/0004-tool-contracts-dev-files.md)

## 背景

v0.5.5 的 `fcmd search` 已有 `name` / `content` 两个子命令、`--extension`、`--limit`、`--count`、默认缓存目录跳过与文件名 fnmatch。实际 agent 与开发场景里还缺几件基础能力：

- 不能按 glob 只搜部分文件，也不能排除 vendor / 生成目录；
- 命中后没有上下文行，定位语义要再开一次文件；
- 只能搜目录，指定一个文件也要绕到父目录；
- JSON 只有命中结果，没有扫描 / 跳过计数；
- 内容读取使用 `String::from_utf8_lossy`，非 UTF-8 文件会被替换字符污染后参与匹配，可能产生假命中，也不符合「不做有损替换」的严格文本口径。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
| --- | --- | --- | --- | --- | --- |
| D1 | 输入范围 | `name` / `content` 的首个位置参数支持目录或单个文件，统一找入口；路径不存在退出 4；单文件也走同一套过滤与计数 | 调用方不必区分文件 / 目录分支；单文件搜索行为与目录过滤一致 | ①单文件直接读并跳过过滤：`--glob` / `--exclude` 行为不一致；②新增 `--file` 开关：命令面膨胀 | `crates/fcmd-cli/src/tools/file/search.rs`、S0004 |
| D2 | 内容过滤 | `--glob <GLOB>` 只搜文件名匹配的文件（含 `/` 时按相对路径匹配）；`--exclude <GLOB>` 可重复，命中文件名、任一路径分量或相对路径即跳过；`--ignore-case` 同时影响正则与 glob；`--extension` 兼容 `.py` 与 `py` | 复用现有 fnmatch 语义；重复 exclude 覆盖常见多目录排除；忽略大小写统一到一次开关 | ①只支持扩展名：无法排除特定目录或文件名；②正则 `--exclude-regex`：与文件名 glob 混用两套匹配规则，学习成本高 | `crates/fcmd-cli/src/tools/file/search.rs` |
| D3 | 输出模式 | `--files-only` 每个命中文件只输出一次并返回路径字符串数组；`-C N` / `--context N` 给每处命中带前后 N 行，JSON 命中对象带 `before` / `after`，文本上下文行写 `<path>-<line>-<text>`；两者互斥退出 2 | 只给文件名适合管道；上下文行保留 `grep -C` 直觉；互斥避免一个文件行与命中行混杂 | ①`--files-only` 返回对象数组：调用方还要 map 路径；②上下文也作用于 files-only：语义冲突无收益 | `crates/fcmd-cli/src/tools/file/search.rs`、S0004 |
| D4 | 计数与路径 | `content --json` 增加 `scanned` / `skipped`；二进制（前 8192 字节含 NUL）或读取失败计入 skipped；JSON 路径统一正斜杠并剥 `./` 前缀；`--limit 0` 不限，`--count` 不受 limit 影响 | 调用方可判断覆盖范围；POSIX 路径让 JSON 跨平台可复现；保持旧字段与默认行为 | ①只给 matches 不给 skipped：无法知道是否被跳过；②保留 Windows 反斜杠：同一脚本跨平台输出不一致 | `crates/fcmd-cli/src/tools/file/search.rs`、S0004 |
| D5 | 非 UTF-8 策略 | `read_text_lines` 改为 `String::from_utf8(bytes).ok()?`，非 UTF-8 文本整体跳过并计入 `skipped`，不做有损替换 | 与严格文本工具一致；避免替换字符造成的假命中与错误位置 | ①继续 `from_utf8_lossy`：假命中且无法区分原本非法字节；②报错中止整个搜索：一个二进制文件会毁掉整次目录搜索 | `crates/fcmd-cli/src/tools/file/search.rs` |

## 不变量

- **I1 严格文本**：非 UTF-8 文件或前 8192 字节含 NUL 的文件不得产生任何内容命中，且必须计入 `skipped`（读取失败也计入）。
- **I2 过滤语义**：`--exclude` 可重复；任一 exclude 命中文件名、路径分量或相对路径即跳过；`--glob` 含 `/` 时按相对搜索根的 POSIX 路径匹配。
- **I3 互斥开关**：`--files-only` 与 `-C` / `--context` 同时给是用法错误（退出 2）。
- **I4 可移植路径**：JSON 中的搜索路径统一 `/`、剥前导 `./`，不出现反斜杠。
- **I5 计数一致**：`data.scanned` 是成功读取并搜索的文件数；`data.skipped` 是二进制 / 非 UTF-8 / 读取失败跳过的文件数；总数与 matches 的列举一致。

## 方案

### 命令面

```text
fcmd search name <PATH> <GLOB> [--case-sensitive] [--include-dirs] [--limit N] [--count] [--json]
fcmd search content <PATH> <REGEX> [--extension EXT]... [--glob GLOB] [--exclude GLOB]...
    [--ignore-case] [--files-only] [-C N] [--limit N] [--count] [--json]
```

- `PATH` 可为目录或单个文件；路径不存在退出 4；
- 默认跳过目录保持不变（`.git`、`__pycache__`、`.venv`、`.idea`、`.vscode`、`node_modules`、`dist`、`build`、`.pytest_cache`、`.tox`、`.mypy_cache`、`.ruff_cache`、`.pyrefly_cache`、`*.egg-info`）；
- 不递归进入符号链接目录；每个文件最多读 100000 行；
- 内容正则仍是 `regex-lite` 子集，语法错误退出 4。

### 输出契约

- `content --json` 成功时在既有 `matches` / `total` / `returned` / `truncated` 之外增加 `scanned` / `skipped`；
- `-C N` 时 `matches[]` 对象含 `before` / `after` 字符串数组；无上下文时仍为旧形状；
- `--files-only` 时 `matches` 为字符串数组并带 `"files_only":true`，`total` / `returned` / `truncated` 与文件计数一致；
- 文本模式：普通命中 `<path>:<line>:<text>`，上下文行 `<path>-<line>-<text>`，截断仍追加总数提示。

### 兼容与迁移

- 既有参数与默认输出保留；新增字段为兼容追加；
- 行为变化只有严格 UTF-8 跳过：以前靠替换字符命中的非 UTF-8 文件现在进入 `skipped`，这是有意纠正；
- `--context` 对 `files_only` 互斥，旧调用不会带这两个新参数。

### 边界与例外

- 二进制判定只看前 8192 字节是否含 NUL；非 UTF-8 判定覆盖整个文件读取后的字节序列；
- 非法 UTF-8 不做部分行匹配：即使前面字节合法，整个文件也跳过；
- 路径比较和输出统一 POSIX `/`，但文件系统访问仍使用平台 `Path` API。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| 单元 | `path_key` 正斜杠、`includes_glob` / `excludes_glob` 的路径与分量规则、`read_text_lines` 跳过 NUL 与非 UTF-8、保留正常 UTF-8 | `crates/fcmd-cli/src/tools/file/search.rs` |
| CLI E2E | `name` / `content` 过滤、`--ignore-case`、`--files-only`、`-C` 上下文与互斥用法错误、单文件路径、`scanned` / `skipped` 计数 | `crates/fcmd-cli/tests/cli_e2e/main.rs` |

## 分期

| 期 | 内容 | 风险 |
| --- | --- | --- |
| **P0** | 单文件输入、glob / exclude / ignore-case、files-only、上下文、JSON 计数、路径统一与 E2E | 低：只读搜索工具，兼容扩展 |
| **P1** | 内容读取改为严格 UTF-8，非 UTF-8 文件计入 skipped，补单元测试并更新 S0004 | 低：纠正旧有有损行为，文档明示 |

## 后果

- **正向**：搜索可以替代常见 `rg` 基础用法；JSON 带覆盖计数与稳定路径；非 UTF-8 不再产生假命中。
- **负向**：上下文与过滤增加参数解析和内存缓冲；严格 UTF-8 会让部分老 GBK 文件搜不到，需要用户自行转码。
- **风险与缓解**：glob 语义复杂 → 用单元测试锁住路径含 `/` 与路径分量规则；上下文截断 → JSON 保留 before/after 数组，E2E 断言字段形状。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
| --- | --- | --- | --- | --- |
| P0 | 已落地 | `crates/fcmd-cli/src/tools/file/search.rs` | `crates/fcmd-cli/src/tools/file/search.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs` | `83cdd4b` |
| P1 | 已落地 | `crates/fcmd-cli/src/tools/file/search.rs` | `crates/fcmd-cli/src/tools/file/search.rs` | `8d403ec` |

## 交接（会话结束更新）

- 当前阶段：P0 / P1 均已落地
- 已完成：`search name/content` 的过滤、上下文、单文件、计数与严格 UTF-8 跳过；S0004 同轮更新
- 下一步：后续若增加 `--hidden` / `--no-ignore`，沿用当前 `walk_target` 与过滤函数，不另起扫描器
- 已知坑：`--files-only` 与 `-C` 互斥；非 UTF-8 文件整文件跳过并计入 `skipped`；上下文行的文本格式用 `-` 分隔，普通命中用 `:` 分隔