# 需求卡片：portcheck 占用进程详情与按 PID 终止

- 编号：0061（卡片存 `docs/requirements/0061-portcheck-occupant-detail-and-kill.md`）
- 来源 / 提出人：用户（本会话提出，2026-12-02）
- 日期：2026-12-02
- 关联 ADR：[0061](../adr/0061-portcheck-occupant-detail-and-kill.md)

> 本卡片是**需求原文与约束编号的唯一副本**：ADR 只引用 C1..Cn，不复制原文；需求澄清后先改这里，再同步 ADR「口径」表。

## 需求原句（逐字）

> (cndb) F:\Dev\cndb>fcmd portcheck c 5173
> 端口 127.0.0.1:5173 -> 占用，需要直到占用进程的信息，并且增加中止该进程的操作

（后续经需求方确认的细化选择：占用信息补「exe 路径 + 命令行」；终止走「按端口 + 指定 PID」，子命令名用 `k`；不带 PID 时先列出候选并要求明确指定，避免误杀。见 ADR「背景」。）

## 可实施约束（C1..Cn）

| # | 需求句（原文片段） | 可实施约束 | 涉及模块 | 验收方式 |
|---|---|---|---|---|
| C1 | 「端口 127.0.0.1:5173 -> 占用」 | `c` 子命令必须保持现有「已占用 / 空闲」判定与退出码不变；`infras.net.is_port_in_use` 的探测口径（Windows 不设 SO_REUSEADDR、POSIX 设）不得改变 | `tools/net/portcheck.py`、`infras/net/port.py` | 现有 `tests/tools/net/test_cli_portcheck.py` 全绿；新增用例确认 `c` 在占用/空闲两态输出不变 |
| C2 | 「需要直到占用进程的信息」 | psutil 能看到监听进程时，`c` 必须在文本与 `--json` 两路都展示 PID、名称、状态、用户、exe 路径、命令行；查不到时必须给出**明确提示**（不能像现在这样静默跳过），提示需覆盖「权限不足 / 跨主机族 / IPv6-only 监听」三类成因 | `tools/net/portcheck.py` | 用 monkeypatch 替身覆盖「有详情」「无详情」两路；文本断言含新字段与提示语，JSON 断言字段齐全 |
| C3 | 「增加中止该进程的操作」+「按端口 + 指定 PID」+ 需求方追加「`--confirm` 改为 `--force`，启用则允许中止所有」 | 新增 `portcheck k <port> --force [--pid <pid>]`：`--force` 为执行闸门；带 `--pid` 时先复核该 pid 仍占用 `host:port`（用 `get_port_occupant` 的 PID 集合判定）才终止，不带 `--pid` 时终止该端口全部有效占用进程；不带 `--force` 时只列候选/预演（退出 0），绝不终止；`--dry-run` 只预演不真杀 | `tools/net/portcheck.py`、`infras/system.py` | 新增用例覆盖：命中后终止、pid 不匹配不终止、无 pid 列候选、`--force` 终止全部、`--pid` 收窄、`--dry-run` |
| C4 | 「中止该进程」（安全边界） | 终止实现必须按 **PID** 而非名称：优先 `psutil.Process(pid).terminate()` → `wait(timeout=3)` → 超时 `kill()`；`NoSuchProcess` 视为已消失（成功回显），`AccessDenied` 明确报错且不伪装成功；一次只处理一个 PID，不做批量/通配 | `infras/system.py` | 单测用伪造 Process 覆盖正常终止/不存在/拒绝访问/超时四条路径 |
| C5 | 「(cndb) … fcmd portcheck c 5173」 | 新能力不得破坏现有 `c` / `s` 子命令签名与工具注册（单字母风格、别名与 `--json` 行为）；CLI 帮助与 README 工具表必须同步说明新增字段与 `k` 用法 | `tools/net/portcheck.py`、`README.md`、`docs/cli.md`（如已记录 portcheck） | `make check-docs` 全绿；README 工具表提到 `k` 与 exe/命令行；帮助文本可查到 `k` |

## 现状影响面（候选，待 ADR 核实）

| # | 疑似受影响能力 | 候选位置 | 备注 |
|---|---|---|---|
| 1 | 占用进程详情查询 | `src/fcmd/tools/net/portcheck.py:63` `get_port_occupant` / `:42` `_occupant_row` | 现字段 pid/name/user/proto/addr/state；无 exe/cmdline；同 PID 去重 |
| 2 | `check_port` 展示 | `src/fcmd/tools/net/portcheck.py:31` `check_port` | occupant 为空时静默跳过，无任何提示 |
| 3 | 端口占用判定 | `src/fcmd/infras/net/port.py:12` `is_port_in_use` | Windows bind 不设 SO_REUSEADDR，POSIX 设；IPv6-only 监听与 psutil 口径不一致 |
| 4 | 按 PID 终止基础设施 | `src/fcmd/infras/system.py` | 现只有 `kill_processes(names)` 按名称终止；需新增按 PID 的同风格函数 |
| 5 | 执行闸门 | `src/fcmd/tools/net/portcheck.py` `kill_port_cmd` | 框架 `--confirm` 无法表达「终止全部」，改在函数内自行校验 `force` 参数 |
| 6 | 子命令注册与测试替身 | `src/fcmd/tools/net/portcheck.py:100+`、`tests/tools/net/test_cli_portcheck.py` | `_conn` / `_fake_proc` / `_patch_psutil` 替身可复用；新增 `k` 需新增覆盖 |
| 7 | 文档 | `README.md:276`、`docs/cli.md` | 工具表需补 `k` 与新字段说明 |

> 编号与 ADR「Context」表对齐：ADR 逐条给「确认 / 排除 / 新增」并补齐 `file:line`。本阶段只粗查，精查归 ADR。

## 未决问题

- [x] 终止范围？→ 按端口 + 指定 PID（需求方确认）。
- [x] 新增哪些进程信息字段？→ exe 路径 + 命令行（需求方确认）。
- [x] 子命令名？→ `k`（需求方确认，与 c/s 单字母风格一致）。
- [x] 不带 PID 时怎么办？→ 只列候选并要求明确指定，不自动终止（需求方确认）。
- [x] 执行闸门？→ 必须 `--force` 才真杀（无 `--pid` 时终止全部），`--dry-run` 预演；不带 `--force` 只列候选（沿用 0047 的闸门意图，但按需求方要求改名并扩展语义）。

## 卡点

- [x] 每条需求句都有 C 编号约束（无遗漏、无「待定」）
- [x] 未决问题全部有结论，需求方确认

> 「决策记录表无待定」是 ADR 的卡点，不在本卡片判定。
