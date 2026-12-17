# S0006 系统工具契约

规格编号：S0006
来源代码：`crates/fcmd-cli/src/tools/system/sysinfo.rs`、`crates/fcmd-cli/src/tools/system/taskk.rs`
最后核对：2026-12-17
相关 ADR：[ADR 0019](../adr/0019-dry-run-apply-convention.md)、[ADR 0027](../adr/0027-portable-machine-output.md)、[ADR 0028](../adr/0028-error-self-correction.md)、[ADR 0035](../adr/0035-taskk-process-tool-and-system-category.md)、[ADR 0036](../adr/0036-external-command-output-decoding.md)
相关约束：H5、H6、H7

## `taskk`

按命令名模式、监听 / 绑定端口或 PID 终止进程。默认执行终止；`--dry-run` 只列出命中目标（ADR 0019 的「默认执行 + `--dry-run`」类）。

```text
fcmd taskk [PATTERN]... [-P|--port PORT]... [-I|--pid PID]... [--dry-run]
```

- 至少给一个选择器（`PATTERN` / `--port` / `--pid`），多个选择器取并集；缺选择器由 clap 报用法错误（退出 2）。
- `PATTERN`：不带通配符时等价于 `<PATTERN>*` 的前缀匹配（`py` 匹配 `python.exe` / `pythonw.exe` / `py`）；含 `*` / `?` / `[` 时按原样 glob；可传多个，任一命中即可。Windows 匹配进程映像名（含 `.exe`，同时匹配去掉 `.exe` 的主干），不区分大小写；Linux 匹配可执行文件名，区分大小写。
- `-P, --port <PORT>`：取 `1..=65535`，可重复；命中监听该端口的 TCP 进程或绑定该端口的 UDP 进程。
- `-I, --pid <PID>`：取 `1..=4294967295`，可重复；按 PID 精确命中。
- `--dry-run`：只列出 `matched`，不调用终止命令，`killed` 为空。

### `--json` 数据

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `dry_run` | bool | 是否预演 |
| `matched` | array | 命中的进程，按 PID 升序：`{pid, name}`；通过 `--port` 命中时追加 `ports`（升序去重），为空时省略该字段 |
| `killed` | array\<number\> | 实际终止成功的 PID，与 `matched` 同序；`--dry-run` 时为空数组 |
| `skipped` | array | 为自保护跳过的匹配：`{pid, name, reason}`，`reason` 目前恒为 `"self"`；通常为空数组 |
| `failed` | array | 终止失败明细：`{pid, name, message}`；成功信封里恒为空数组，有失败时返回失败信封（见下） |

### 文本输出与退出码

- 成功（默认执行）：每个目标一行 `✓ 已终止 PID <pid>（<name>）`；按端口命中时括号内追加 `，端口 <p1>、<p2>`。
- `--dry-run`：每个目标一行 `将终止 PID <pid>（<name>）`（端口段同上）。
- 自保护跳过：`跳过当前进程 PID <pid>（<name>）`。
- `--quiet` 只输出错误；`--json` 只输出一个信封（H5）。

| code | kind | 退出码 | 场景 |
| --- | --- | --- | --- |
| `taskk.invalid-pattern` | data | 4 | `PATTERN` 为空或全空白 |
| `taskk.self-kill` | data | 4 | `--pid` 显式给出当前 fcmd 进程自身 PID |
| `taskk.no-match` | data | 4 | 选择器未命中任何可终止进程（含只命中自身而被跳过） |
| `taskk.kill-failed` | failure | 1 | 至少一个目标终止失败；`error.details` 等于 `failed` 数组，`message` 汇总最多 3 条明细 |
| `taskk.enumerate-failed` | failure | 1 | 枚举进程 / 端口或执行终止命令失败 |
| `taskk.command-missing` | precondition | 3 | 系统辅助命令不存在（Windows `tasklist` / `netstat` / `taskkill`，Linux `kill`） |
| `taskk.unsupported-platform` | precondition | 3 | 非 Windows / Linux 平台 |

全部错误带 `hint`（ADR 0028）。

### 平台与边界

- Windows：`tasklist /FO CSV /NH` 枚举进程（不枚举 PID 0/4），`netstat -ano` 取 TCP `LISTENING` 与 UDP 绑定端口，`taskkill /PID <pid> /F` 终止；Linux：读 `/proc` 枚举进程（不枚举 PID 0/1），读 `/proc/net/{tcp,tcp6,udp,udp6}` 与 `/proc/<pid>/fd` 解析端口归属，`kill -9 <pid>` 终止。
- 外部命令一律经 `fcmd_core::process`，不经 shell；输出按平台感知规则解码（ADR 0036），Windows 本地化的 `taskkill` / `tasklist` / `netstat` 提示不会出现乱码；不用 `unsafe`、不联网。
- 名字 / 端口匹配命中当前进程自身时进入 `skipped`（`reason="self"`），不终止自己；`--pid` 显式指向自身是错误。
- 只终止目标进程本身，不递归终止子进程树，不做优雅退出两阶段；进程在枚举与终止之间退出按终止失败处理。

## `sysinfo`

收集并打印当前环境的系统信息（操作系统、CPU、内存、交换区、磁盘、开机时间与工作目录）。只读、不写盘、不联网，无子命令与专有参数。

```text
fcmd sysinfo
```

- 文本输出第一行为 `系统信息`，其后每项一行「标签 : 值」；标签按中文显示宽度对齐。字节按 1024 进制格式化为一位小数（`B` 为整数，其余 `KB` / `MB` / `GB` / `TB` / `PB`），内存已用附带百分比。
- 磁盘指当前工作目录所在分区 / 挂载点；工作目录文本按平台原样显示，`--json` 的 `cwd` 按 ADR 0027 使用 `/` 分隔。
- 基础字段始终输出；内存、交换区、磁盘、开机时间属于可选分组 / 字段，采集失败或总量为 0（如容器里没有交换区）时直接省略而不编造空值（旧版 `sysinfo` 的容错口径）。
- `--quiet` 不输出正文；`--json` 只输出一个成功信封（H5）。

### `--json` 数据

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `os` | string | 操作系统名称：Windows 取系统 Caption；Linux 取 `/etc/os-release` 的 `PRETTY_NAME`（缺省 `Linux`） |
| `platform` | string | 平台与版本：Windows 为 `Windows <version>`，Linux 为 `Linux <内核版本>` |
| `arch` | string | 架构，取自 `std::env::consts::ARCH`（如 `x86_64`、`aarch64`） |
| `cpu` | string | 处理器型号；取不到时为 `"未知"` |
| `cpu_cores` | number 或 null | 逻辑核心数；取不到时为 `null` |
| `cwd` | string | 当前工作目录（机器路径，`/` 分隔） |
| `memory` | object（可选） | `{total, used, available, percent}`：字节数加一位小数百分比 |
| `swap` | object（可选） | `{total, used}`：字节数 |
| `disk` | object（可选） | `{total, used, free}`：当前工作目录所在分区 / 挂载点的字节数 |
| `boot_time` | string（可选） | 开机时间：系统时区下 `YYYY-MM-DD HH:MM:SS`；时区偏移读不到时为 UTC ISO 8601 |
| `boot_time_unix` | number（可选） | 开机时间 Unix 秒 |

### 错误与退出码

| code | kind | 退出码 | 场景 |
| --- | --- | --- | --- |
| `sysinfo.collect-failed` | failure | 1 | 读取当前目录失败，或 Windows PowerShell 采集 / 解析失败（含超时） |
| `sysinfo.command-missing` | precondition | 3 | Windows 找不到 `powershell` / `pwsh` |
| `sysinfo.unsupported-platform` | precondition | 3 | 非 Windows / Linux 平台 |

全部错误带 `hint`（ADR 0028）。

### 平台与边界

- Windows：经 `fcmd_core::process` 以 `-NoProfile -NonInteractive -Command` 调用 `powershell`（缺失时回退 `pwsh`），脚本只读查询 CIM（`Win32_OperatingSystem` / `Win32_Processor` / `Win32_PageFileUsage` / `Win32_LogicalDisk`）并输出一行 UTF-8 JSON；CPU 核心数取 std 的 `available_parallelism`，开机时间取 `LastBootUpTime` 与当前系统 UTC 偏移。内存 `used = total - available`，交换区取页面文件总量 / 当前用量，磁盘取当前工作目录所在盘符。
- Linux：读 `/etc/os-release`、`/proc/sys/kernel/osrelease`、`/proc/cpuinfo`、`/proc/meminfo`、`/proc/stat`（`btime`）；内存 `MemAvailable` 缺失时回退 `MemFree`，交换区 `used = SwapTotal - SwapFree`；磁盘用 `df -k -P <cwd>`、时区偏移用 `date +%z`（均经 `fcmd_core::process`）。单个文件或命令失败只省略对应数据。
- 零新增依赖、不用 `unsafe`、不联网（ADR 0035 D8）；外部命令不经 shell，输出按平台感知规则解码（ADR 0036）。