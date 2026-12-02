# 0061 portcheck 占用进程详情与按 PID 终止

- 状态：提案（待评审）
- 日期：2026-12-02
- 需求卡片：[0061](../requirements/0061-portcheck-occupant-detail-and-kill.md)
- 关联：[0047](0047-confirm-gate-and-filetime.md)（破坏性操作的确认闸门）、[0037](0037-unified-result-envelope.md)（`--json` 结果信封）

## 背景

用户在 `F:\Dev\cndb` 执行 `fcmd portcheck c 5173`，只看到「端口 127.0.0.1:5173 -> 占用」，要求两件事：（1）直接给出占用进程的详细信息；（2）增加一个「中止该进程」的操作。

**现状核实**（源码 `src/fcmd/tools/net/portcheck.py`，安装版 0.3.18 同源）：

- `check_port` 其实已经会打印 PID / 名称 / 状态 / 用户，但前提是 `psutil.net_connections(kind="tcp")` 能看到该监听连接；查不到时**静默跳过**，用户看不到任何原因。复现如下：先在本机临时绑 `127.0.0.1` 端口，psutil 能匹配到 PID/LISTEN；但 IPv6-only（`::1`）监听时 `is_port_in_use(p, "127.0.0.1")` 用 AF_INET bind 返回 False，psutil 却能看到 AF_INET6 连接——两种口径不一致，正是「显示占用但没详情 / 显示空闲其实被占」的根因之一。
- `get_port_occupant` 现字段只有 pid/name/user/proto/addr/state，没有 exe 路径与命令行。
- `infras/system.py` 只有 `kill_processes(names)` 按名称终止，没有按 PID 的入口。
- 框架已有确认闸门范式（`requires_confirmation` + `--confirm` / `--dry-run`，见 0047），`filetime set` 在用。

**已与需求方确认的范围**：占用信息补 exe 路径 + 命令行；终止走「按端口 + 指定 PID」，子命令名 `k`（与 c/s 单字母风格一致）；不传 PID 时只列候选并要求明确指定，不自动终止；真杀必须 `--confirm`，`--dry-run` 只预演。

## 决策

| 编号 | 决策 | 被否决的方案（原因） | 落点 |
|---|---|---|---|
| D1 | `c` 子命令的端口判定与退出码**完全不动**，只在「占用」态增补进程详情展示 | 把 `is_port_in_use` 改成直接用 `psutil.net_connections` 判定（会改变 Windows SO_REUSEADDR 语义，且跨主机族/权限差异会让已有空闲/占用结论漂移，违反 C1） | `tools/net/portcheck.py` `check_port` |
| D2 | `_occupant_row` / `get_port_occupant` 每条记录增补 `exe`、`cmdline` 两个字段：取 `proc.exe()` / `proc.cmdline()`，权限不足时分别回落 `<拒绝访问>` / `<拒绝访问>` 而非抛错 | 不取命令行只取 exe（需求方明确要两者）；让权限错误冒泡（会让 `c` 在无管理员权限时整条命令失败，比今天的静默跳过更糟） | `tools/net/portcheck.py:42/63` |
| D3 | occupant 为空时**明确提示**：文本打印一行说明「psutil 未查到占用进程，可能是权限不足 / 监听在其它主机族（如 IPv6 ::1）/ 进程已退出，可加 `--host` 指定」，JSON 分支给 `occupants: []` 且新增 `detail_note` 字段 | 维持静默跳过（正是本次需求要修的痛点）；把 IPv6-only 当作 bug 去改 `is_port_in_use`（属 C1 禁区，另立需求） | `tools/net/portcheck.py` `check_port` |
| D4 | 新增 `k` 子命令：`portcheck k <port> [--pid PID] [--host H] [--confirm/--dry-run]`（框架对有默认值的签名参数只生成 `--pid` 选项，不支持可选位置参数）。先按 `(host, port)` 调 `get_port_occupant` 复核 PID 集合，命中才终止；不传 `--pid` 只列候选并提示「请指定 PID」 | `k <port>` 直接杀光该端口所有连接（一个端口可能有多连接/多进程，误杀风险高）；按进程名终止（同名进程会被连带，且不满足 C4） | `tools/net/portcheck.py` |
| D5 | `k` 设 `requires_confirmation=True`：未带 `--confirm` / `--dry-run` 时由框架返回 CONFIRM_REQUIRED（退出 2）；`--dry-run` 打印「将终止 PID xxx 名称 yyy（exe）」但不调用 terminate | 不加闸门（终止进程不可逆，违反团队协作准则「高风险变更需确认」）；自行实现确认提示（重复造框架已有的轮子） | `tools/net/portcheck.py`、`core/toolkit/routing.py` |
| D6 | 按 PID 终止下沉 `infras/system.py` 新函数 `kill_process_by_pid(pid) -> str`：`Process(pid).terminate()` → `wait(timeout=3)` → 超时 `kill()`；`NoSuchProcess` 视为已消失（成功回显），`AccessDenied` 明确报错不伪装成功 | 在 tools 层直接调 psutil（违反分层，进程终止原语应归 infras）；复用 `kill_processes(names)`（按名终止不满足 C4） | `infras/system.py` |
| D7 | `k` 与 `c` 共用同一套 host 参数与 occupant 查询，复用现有 `_conn` / `_fake_proc` / `_patch_psutil` 测试替身；不新增 GUI / MCP 入口 | 同步加 GUI 按钮或 MCP 工具（扩大面，本次需求只涉及 CLI；MCP 白名单按 0037 另走） | `tests/tools/net/test_cli_portcheck.py` |
| D8 | `k` 的占用闸门以 `get_port_occupant` 的**有效 PID**（排除 pid=0 的 TIME_WAIT）为准，bind 探测 `is_port_in_use` 为 False 但有真实 LISTEN 进程时仍允许终止 | 只用 bind 探测：Windows 上服务以 `0.0.0.0:<port>` 监听时，对 `127.0.0.1:<port>` 的 bind 仍成功，探测误报「空闲」（实测 5173 被 node.exe 监听却报空闲）；改 `is_port_in_use` 本身（属 C1 禁区，且会影响 llm 等共用方） | `tools/net/portcheck.py` `kill_port_cmd` |

## 口径（C1..Cn → 落点）

| # | 约束 | 落点 |
|---|---|---|
| C1 | `c` 判定与退出码不变、探测口径不改 | D1；现有 `tests/tools/net/test_cli_portcheck.py` + 新增 `c` 两态用例 |
| C2 | 文本/JSON 都展示 PID/名称/状态/用户/exe/命令行；查不到给明确提示 | D2 / D3；`_occupant_row` 增字段、`check_port` 增 `detail_note`；替身单测覆盖有/无详情 |
| C3 | `portcheck k <port> --pid <pid>` 复核 PID 占用、不传 `--pid` 只列候选、确认闸门、dry-run | D4 / D5 / D8；新增 `k` 的工具函数与 6 类用例（含 bind 探测与 psutil 不一致） |
| C4 | 按 PID 终止：terminate → wait(3) → kill；不存在/拒绝访问/超时各自回显 | D6；`infras/system.py` 新函数 + 4 条路径单测 |
| C5 | 不破坏 c/s 与注册，帮助/README 同步 | D7；`make check-docs` + README 工具表 + 帮助文本 |

## Context（现状影响面逐条核实）

| # | 候选位置 | 结论 | 落地位置 |
|---|---|---|---|
| 1 | `tools/net/portcheck.py:63` `get_port_occupant` / `:42` `_occupant_row` | 确认：字段不全 | D2 增 `exe` / `cmdline` |
| 2 | `tools/net/portcheck.py:31` `check_port` | 确认：空详情静默跳过 | D3 明确提示 |
| 3 | `infras/net/port.py:12` `is_port_in_use` | 排除改动：IPv6-only 口径差异属 C1 禁区，本轮只提示不改判定 | D3 `detail_note` |
| 4 | `infras/system.py` `kill_processes(names)` | 确认：缺按 PID 入口 | D6 新增 `kill_process_by_pid` |
| 5 | `core/toolkit/routing.py:157` / `parser.py:216` | 确认：闸门范式可复用 | D5 设 `requires_confirmation=True` |
| 6 | `tests/tools/net/test_cli_portcheck.py` 替身 | 确认：可复用 | D7 新用例复用 `_conn` / `_fake_proc` / `_patch_psutil` |
| 7 | `README.md:276` 工具表 | 确认：需补 `k` 与新字段 | D7 更新工具表；`docs/cli.md` 若无 portcheck 条目则不新增 |

## 分期

| 期 | 内容 | 门禁 |
|---|---|---|
| P0 | 需求卡 + ADR 评审通过（本轮） | `make check-docs` 全绿 |
| P1 | `get_port_occupant` 增 `exe` / `cmdline` + `check_port` 空详情提示（c 子命令） | `make check-fast` + 新单测 |
| P2 | `infras/system.py` 增 `kill_process_by_pid` + `portcheck k` 子命令（确认闸门 / dry-run / JSON） | `make flow` 全绿 |
| P3 | README 工具表与帮助文本更新、收尾回填 | `make check-docs` + `make flow` 全绿 |

## 边界与代价

- **安全**：`k` 一次只处理一个 PID，且必须先用 `get_port_occupant` 复核该 PID 仍在目标 `(host, port)` 上；进程在复核后、终止前退出的竞态由 `NoSuchProcess` 成功回显兜住。
- **权限**：`psutil` 在权限不足时 exe/cmdline 会抛 `AccessDenied`，本方案一律回落占位符并继续，不中断 `c`；`k` 遇到 `AccessDenied` 明确报错。
- **不做的事**：不改 `is_port_in_use` 的绑定口径（IPv6-only 差异只提示）；不做批量/通配终止；不加 GUI / MCP 入口；不把「杀进程」做成 `s` 扫描结果里的一键操作。
- **已知坑**：`cmdline` 可能包含敏感参数（如 token），文本展示按需求方确认原样输出，不额外脱敏；若后续要脱敏需另立需求。
- **回归风险**：`c` 的文本输出新增行会改变逐字快照，已有快照型测试需同步更新（如有）。

## 落地状态

- P0 需求卡 + ADR + 基线 `make check-docs`：已完成（2026-12-02）。
- P1 `get_port_occupant` 增 `exe`/`cmdline` + `check_port` 空详情提示：已完成；`_occupant_row` 对 `Process(pid)` 失败与字段读取分别降级，查不到详情时文本/JSON 均给明确提示（不含 `PID=` 字样，兼容既有静默用例断言）。
- P2 `infras/system.py` 增 `kill_process_by_pid` + `portcheck k` 子命令：已完成；`k` 先复核 PID 占用再终止，`requires_confirmation=True`，函数自声明 `dry_run` 自行输出预演（框架不代做跳过）；不传 `--pid` 只列候选；JSON 用 `fcmd-result/1` / `fcmd-error/1`。单测覆盖确认闸门、dry-run、PID 复核、JSON、terminate→kill 链与权限异常。
- P3 README 工具表已更新；门禁待跑 `make flow`。
- P4（上线后修复）：`k` 占用闸门改用 psutil 有效 PID 判定（D8），修复 Windows 上 `0.0.0.0` 监听导致 bind 探测误报「空闲」、无法终止的问题；候选列表与 PID 复核统一用有效 PID 集合，排除 pid=0 的 TIME_WAIT 内核残留记录（无候选时提示「未查到可终止的占用进程」）。新增回归用例 2 条。相关 38 测试绿、ruff 绿。
- 状态仍为「提案（待评审）」：实现按评审前草案落地，待人工复核方案后收口。

## 交接

- 下一步：跑 `make flow`（check-fast → test）全绿后按 conventional commit 提交（本轮仅 0061 相关文件，不混入并行改动），不推送。
- 已知坑：Windows DSH 沙箱内 `ProcessPoolExecutor` 与 `mode 0o700` 目录写入受限，但本轮测试用真实 socket + psutil 替身，可正常运行；终止进程属不可逆操作，`--confirm` 闸门必须保留。
