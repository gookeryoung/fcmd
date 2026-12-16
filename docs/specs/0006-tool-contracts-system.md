# S0006 系统工具契约

规格编号：S0006
来源代码：`crates/fcmd-cli/src/tools/system/taskk.rs`
最后核对：2026-12-16
相关 ADR：[ADR 0019](../adr/0019-dry-run-apply-convention.md)、[ADR 0028](../adr/0028-error-self-correction.md)、[ADR 0035](../adr/0035-taskk-process-tool-and-system-category.md)、[ADR 0036](../adr/0036-external-command-output-decoding.md)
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