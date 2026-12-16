# ADR 0035: 进程终止工具 taskk 与「系统」分类

Status: Implemented
Date: 2026-12-16
Related: `crates/fcmd-cli/src/tools/system/taskk.rs`、`crates/fcmd-cli/src/registry.rs`、`crates/fcmd-cli/src/tools/mod.rs`、`crates/fcmd-cli/tests/cli_e2e/system.rs`、[S0001](../specs/0001-cli-contract.md)、[S0006](../specs/0006-tool-contracts-system.md)、[ADR 0017](0017-command-categories.md)、[ADR 0019](0019-dry-run-apply-convention.md)、[ADR 0028](0028-error-self-correction.md)

## 背景

Windows 用 `taskkill /PID`、Linux 用 `kill`，按端口找进程还要另记 `netstat -ano` / `lsof` / `ss`；开发时残留的 `python` / `node` 进程往往只知道前缀，逐个查 PID 再杀太绕。`fcmd` 已有跨平台的文件、数据、计算、文本工具，但没有任何管理操作系统进程的能力，现有分类里也没有「进程」这类工作对象。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | CLI 形状 | `fcmd taskk [PATTERN]... [-P / --port PORT]... [-I / --pid PID]... [--dry-run]`；选择器可组合、取并集，至少一个（clap `ArgGroup`，缺参退出 2） | 一种命令覆盖三种常用定位方式；大小写短选项与题面一致；并集让「按名字 + 端口」一次清干净 | 每种选择器一个子命令（`taskk port` / `taskk pid`）：更啰嗦且难组合；照搬 `taskkill /IM` / `/FI`：Windows 专属语义，跨平台名不副实 | `taskk.rs` 的 `TaskkArgs` |
| D2 | 名称匹配 | 无通配符按前缀：`py` 等价 `py*`；含 `*` / `?` / `[` 按原样 glob；多个模式任一命中；Windows 不区分大小写并同时匹配去 `.exe` 的主干，Linux 区分大小写 | 贴合「`taskk py` 匹配所有 `py*` 命令」的直觉；显式写通配符时保留完整 glob 能力；匹配映像名而非 PID，贴近 `taskkill /IM` / `pkill` | 默认子串匹配：`py` 误伤 `copy` 类名字；只支持精确匹配：还得先查名字；引入 regex 依赖：违背零新增依赖 | `taskk.rs` 的 `pattern_matches` |
| D3 | 端口 / PID 匹配 | `--port` 命中监听该端口的 TCP 进程与绑定该端口的 UDP 进程，可重复；`--pid` 精确匹配、可重复；均可与模式组合取并集 | 开发者占端口的场景 TCP 为主、UDP 也要能清；并集行为可预测 | 只支持 TCP：UDP 占用时无解；各选择器互斥：组合场景要跑两遍；接受逗号列表：多一种分隔解析规则 | `taskk.rs` 的 `listening_ports` |
| D4 | 终止语义 | 默认执行强制终止（Windows `taskkill /F /PID`，Linux `kill -9`）；`--dry-run` 只列出目标（ADR 0019）；不支持 `--apply` | 与 `--dry-run` 约定一致，写状态类工具默认执行；强制终止保证控制台 / 无响应进程也能清掉且两平台语义一致 | 默认预演 + `--apply`：清进程是高频小操作，多敲一个开关；先 SIGTERM 再超时 SIGKILL：多一轮延时和状态机，Windows 控制台进程本就没有优雅路径；默认 `/T` 杀进程树：误杀范围扩大 | `taskk.rs` 的 `terminate` |
| D5 | 安全与错误 | 模式 / 端口命中自身时记入 `skipped`（`reason="self"`）并跳过，`--pid` 显式指向自身报 `taskk.self-kill`；不枚举系统保护 PID（Windows 0/4，Linux 0/1）；无命中 `taskk.no-match`（4）；终止失败 `taskk.kill-failed`（1，`details=failed`）；枚举失败 `taskk.enumerate-failed`（1）；辅助命令缺失 `taskk.command-missing`（3）；空模式 `taskk.invalid-pattern`（4）；全部带 `hint` | 自伤与误杀系统进程是不可逆事故；错误码 / kind / 退出码沿用 H6 与 ADR 0028 的「可自纠错」口径 | 静默跳过自身：用户以为已杀；无命中退出 0：脚本无法区分「没在跑」与「杀成功」；部分失败仍退出 0：调用方会漏看失败项 | `taskk.rs` 的 `run` / `kill_failed` |
| D6 | JSON 契约 | 成功 `data`：`dry_run` / `matched[]`（`{pid,name}`，按端口命中时带 `ports[]`）/ `killed[]` / `skipped[]` / `failed[]`；有失败时只返回错误信封，`error.details[]` 为 `failed[]` | 列出命中、已杀、跳过、失败四类事实，预演与执行同形；字段名稳定 | 预演用单独的 `would_kill`：同一语义两套字段；失败也返回成功信封：违背 H5 的 `ok` 唯一判据 | `taskk.rs` 的 `Report` / `Matched` |
| D7 | 工具分类 | 新增分类 `system` / 「系统」（颜色 96 亮青），展示顺序排在「文本」之后、「图像」之前；`taskk` 归入该系统分类 | 工作对象是操作系统进程，不属于仓库 / 文件 / 数据 / 计算 / 文本；`other` 按 ADR 0017 I6 不承载真实工具；`builtin` 限定 fcmd 自身运转 | 塞进 `builtin`：语义漂移；塞进 `file`：进程不是文件系统对象；复用 `other`：违反 ADR 0017 I6 且有测试拦截 | `registry.rs` 的 `Category::System`、`tools/mod.rs` |
| D8 | 跨平台实现与依赖 | 零新增依赖：Windows 调 `tasklist` / `netstat` / `taskkill`，Linux 读 `/proc` 并调 `kill`；外部命令经 `fcmd_core::process`；解析逻辑纯函数单测 + E2E 用复制的休眠可执行文件与临时 `TcpListener` | AGENTS §5.2 不引第三方依赖 / 不用 `unsafe`；`sysinfo` / `windows-sys` / `libc` 都会增 wheel 体积、MSRV 与许可证面；`/proc` 与系统自带命令在目标平台稳定存在 | `windows-sys` 调 Win32 API + `libc::kill`：新依赖 + `unsafe`；`lsof` / `ss`：不保证预装；`wmic`：已被 Windows 移除 | `taskk.rs` 的 Windows / Linux 分支 |

## 不变量

- **I1 选择器并集且必选**：缺选择器退出 2；同时给多个选择器时结果取并集，不互相覆盖。
- **I2 预演零终止**：`--dry-run` 绝不调用终止命令，`killed` 恒为空。
- **I3 自保护与系统保护**：不终止当前 fcmd 进程；不枚举 / 匹配 Windows PID 0/4 与 Linux PID 0/1。
- **I4 契约稳定**：`data` 字段名与错误 `code` / `kind` / 退出码按 S0006 与 H6 固定，只增不改；错误一律带 `hint`。
- **I5 零新依赖、不经 shell**：不新增第三方 crate、不用 `unsafe`、不拼 shell 字符串；外部命令统一经 `fcmd_core::process`。
- **I6 分类 id 稳定**：新增 `system` 后既有分类 id 与顺序含义不变；`Builtin` 仍垫底，`Other` 仍不承载工具。

## 方案

- `crates/fcmd-cli/src/tools/system/taskk.rs`：参数定义、三种选择器的匹配与并集、平台枚举 / 端口解析 / 终止、文本与 JSON 输出、错误映射与单元测试。
- `crates/fcmd-cli/src/registry.rs`：`Category` 增加 `System`（id `system`、标题「系统」、色 96），`Category::ALL` 在 `Text` 与 `Image` 之间插入，长度 8 → 9。
- `crates/fcmd-cli/src/tools/mod.rs`：`tools!` 表新增 `system: System { Taskk(...) }` 块与 `tool-taskk` feature；`fnmatch` 模块的 cfg 加入 `tool-taskk` 复用通配匹配。
- 规格与文档：S0001 命令树 / 分类 / 开关表补行，新建 S0006 记录 `taskk` 契约；S0005 的 `info` / `tools` 分类枚举补 `system`；README 补工具表与分类列表；ADR 0017 归属表登记 `taskk`。

### 兼容与迁移

纯增量：新子命令、新分类 id 与新增 `--dry-run` 不改变既有命令、信封字段或退出码语义。下游按 `category` 做白名单过滤的脚本会多看到 `system`，但仍只由 `info` / `tools` 输出；`Category::ALL` 顺序变化只影响展示。

### 边界与例外

- 不做进程树递归（`taskkill /T` / 进程组），不提供优雅退出信号选择；需要时由用户自行组合平台命令。
- 不解析命令行参数来匹配（只匹配可执行文件名 / 映像名），避免 `python script.py` 之类被误伤。
- Linux 进程名优先取 `/proc/<pid>/exe` 文件名，退化到 `cmdline` 首项与 `comm`；非当前用户的进程可能只能看到 `comm`。
- 端口枚举只在目标平台实现；非 Windows / Linux 直接返回 `taskk.unsupported-platform`。
- `failed` 非空时文本模式仍先打印已成功的行，再输出汇总错误（退出 1）。

## 测试清单

- 单元（`taskk.rs`）：前缀 / 通配匹配、空模式、自身 PID 拒绝、自身跳过记录、Windows `tasklist` CSV 与 `netstat` 解析、Linux `/proc/net` 解析。
- CLI E2E（`crates/fcmd-cli/tests/cli_e2e/system.rs`）：缺选择器退出 2、非法端口 / PID、`--dry-run` 按前缀匹配且不杀、按名称模式杀、按 `-I` 杀、按 `-P` 匹配临时监听端口、无命中退出 4 与错误码、帮助含短选项。
- 契约：`contract.rs` 的 `help_lists_every_tool` 与分类抽查加入 `taskk`；`list.rs` 地图行顺序断言加入「系统」。
- 仓库自检：`make check-fast`、`make check`。

## 分期

| 期 | 内容 | 风险 |
|---|---|---|
| **P0** | `taskk` 工具、`system` 分类、规格 / README / ADR 回填与测试 | 中 |

## 后果

- **正向**：一条跨平台命令完成按前缀 / 端口 / PID 清进程，预演安全可查；分类索引多出「系统」一行，进程类工具有了归属。
- **负向**：Windows 依赖系统自带命令的输出格式，需按平台写解析与单测；系统调用的强杀不可撤销，用户需先用 `--dry-run`。
- **风险与缓解**：自伤 / 误杀 → 自身跳过、显式自身 PID 报错、保护 PID 不枚举、默认 `--dry-run` 可查；解析随系统语言漂移 → `tasklist` CSV 与 `netstat -ano` 只取数字列与英文协议 / 状态词，单测锁定样本。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
| --- | --- | --- | --- | --- |
| P0 | 已落地 | `crates/fcmd-cli/src/tools/system/taskk.rs`、`crates/fcmd-cli/src/registry.rs`、`crates/fcmd-cli/src/tools/mod.rs` | `crates/fcmd-cli/tests/cli_e2e/system.rs` | `228ef2c` |

## 交接（会话结束更新）

- 当前阶段：P0 完成
- 已完成：`taskk` 三种选择器匹配 / 干跑 / 终止、`system` 分类、S0001 / S0005 / S0006 / README / ADR 0017 回填与单测、E2E
- 下一步：无；后续系统类工具直接登记到 `system` 分类
- 已知坑：Windows 解析 `tasklist` CSV 与 `netstat -ano` 固定列；`--dry-run` 才会零副作用，默认执行即强杀