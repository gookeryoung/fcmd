"""portcheck - 端口检查工具。

检查端口是否被占用，支持单个端口检查与端口范围扫描。纯 Python socket 实现，跨平台。
端口被占用时，用 ``psutil.net_connections`` 查询占用进程详情（PID、名称、用户等）。

示例
----
    fcmd portcheck c 8080                 # 检查 8080 端口
    fcmd portcheck c 8080 --host 0.0.0.0  # 检查指定主机
    fcmd portcheck s 8000 8100            # 扫描 8000-8100 范围
    fcmd portcheck k 8080                     # 只列候选，不终止
    fcmd portcheck k 8080 --force             # 终止该端口全部有效占用进程
    fcmd portcheck k 8080 --pid 12345 --force  # 只终止指定 PID
    fcmd portcheck k 8080 --force --dry-run   # 预演将终止的进程
"""

from __future__ import annotations

from typing import Any

import fcmd
from fcmd.core.result import emit_result, report_error
from fcmd.infras.net import is_port_in_use as _is_port_in_use

__all__ = [
    "check_port",
    "get_port_occupant",
    "is_port_in_use",
    "scan_ports",
]

# occupant 查询失败的统一提示：文本与 JSON 共用，避免两种渲染漂移
_OCCUPANT_QUERY_NOTE = "未查到占用进程详情（可能权限不足 / 监听在其它主机族如 IPv6 ::1 / 进程已退出），可加 --host 指定"


def is_port_in_use(port: int, host: str = "127.0.0.1") -> bool:
    """检查指定端口是否被占用。

    实现位于 ``fcmd.infras.net.is_port_in_use``（基础件，供 llm 等工具域共用），
    此处保留同名转发以维持本工具的公开接口。

    Parameters
    ----------
    port:
        目标端口号（1-65535）
    host:
        目标主机（默认 ``127.0.0.1``）

    Returns
    -------
    bool
        端口被占用时返回 ``True``，否则 ``False``
    """
    return _is_port_in_use(port, host)


def _occupant_row(conn: Any) -> dict[str, str]:
    """把 psutil 的连接对象转成占用进程字典。

    名称/用户查询失败（进程已退出 / 权限不足）时降级为 ``<unknown>``
    与 ``<需要更高权限>``，不影响已拿到的 PID 与地址信息。
    """
    import psutil

    pid = conn.pid
    laddr = conn.laddr
    row = {
        "pid": str(pid),
        "name": "<unknown>",
        "user": "",
        "proto": "TCP",
        "addr": f"{laddr.ip}:{laddr.port}" if laddr is not None else "-",
        "state": conn.status or "-",
        "exe": "<unknown>",
        "cmdline": "<unknown>",
    }
    try:
        proc = psutil.Process(pid)
    except psutil.NoSuchProcess:
        return row
    except psutil.AccessDenied:
        row["user"] = "<需要更高权限>"
        row["exe"] = "<拒绝访问>"
        row["cmdline"] = "<拒绝访问>"
        return row

    try:
        row["name"] = proc.name()
        row["user"] = proc.username()
    except psutil.NoSuchProcess:
        return row
    except psutil.AccessDenied:
        row["user"] = "<需要更高权限>"

    try:
        row["exe"] = proc.exe() or "<unknown>"
    except psutil.AccessDenied:
        row["exe"] = "<拒绝访问>"
    except psutil.NoSuchProcess:
        pass
    try:
        cmdline = proc.cmdline()
        row["cmdline"] = " ".join(cmdline) if cmdline else "<unknown>"
    except psutil.AccessDenied:
        row["cmdline"] = "<拒绝访问>"
    except psutil.NoSuchProcess:
        pass
    return row


def get_port_occupant(port: int) -> list[dict[str, str]]:
    """查询占用指定端口的进程详情（跨平台，基于 psutil）。

    Parameters
    ----------
    port:
        目标端口号

    Returns
    -------
    list[dict[str, str]]
        每个占用进程一个字典，包含 ``pid``/``name``/``user``/``proto``/
        ``addr``/``state``/``exe``/``cmdline`` 字段；同一 PID 只出现一次。
        无匹配、psutil 未安装或权限不足时返回空列表。
    """
    try:
        import psutil
    except ImportError:  # pragma: no cover - psutil 是核心依赖
        return []

    try:
        conns: Any = psutil.net_connections(kind="tcp")
    except (psutil.AccessDenied, OSError):
        return []

    occupants: list[dict[str, str]] = []
    seen: set[int] = set()
    for conn in conns:
        if conn.laddr is None or conn.laddr.port != port:
            continue
        if conn.pid is None or conn.pid in seen:
            continue
        seen.add(conn.pid)
        occupants.append(_occupant_row(conn))
    return occupants


def check_port(port: int, host: str = "127.0.0.1") -> None:
    """检查并打印单个端口占用状态。

    端口被占用时，进一步查询并打印占用进程详情（PID、名称等）。

    Parameters
    ----------
    port:
        目标端口号（1-65535）
    host:
        目标主机（默认 ``127.0.0.1``）
    """
    if not 1 <= port <= 65535:
        print(f"端口号无效: {port} (应在 1-65535 范围内)")
        return
    if is_port_in_use(port, host):
        print(f"端口 {host}:{port} -> 占用")
        occupants = get_port_occupant(port)
        if not occupants:
            print(f"  {_OCCUPANT_QUERY_NOTE}")
        for occ in occupants:
            pid = occ.get("pid", "?")
            name = occ.get("name", "?")
            state = occ.get("state", "?")
            user = occ.get("user")
            detail = f"  PID={pid}  名称={name}  状态={state}"
            if user:
                detail += f"  用户={user}"
            detail += f"  exe={occ.get('exe', '?')}  命令行={occ.get('cmdline', '?')}"
            print(detail)
    else:
        print(f"端口 {host}:{port} -> 空闲")


def scan_ports(start: int, end: int, host: str = "127.0.0.1") -> None:
    """扫描端口范围并打印被占用的端口。

    Parameters
    ----------
    start:
        起始端口号
    end:
        结束端口号（含）
    host:
        目标主机（默认 ``127.0.0.1``）
    """
    if start < 1 or end > 65535 or start > end:
        print(f"端口范围无效: {start}-{end} (应在 1-65535 范围内且 start <= end)")
        return
    occupied: list[int] = []
    for port in range(start, end + 1):
        if is_port_in_use(port, host):
            occupied.append(port)
    if not occupied:
        print(f"端口范围 {start}-{end} 内无占用端口")
        return
    print(f"端口范围 {start}-{end} 内占用端口 ({len(occupied)} 个):")
    for port in occupied:
        print(f"  {host}:{port}")


@fcmd.tool("portcheck", subcommand="c", help="检查端口占用")
def check_port_cmd(port: int, host: str = "127.0.0.1", json_output: bool = False) -> None:
    """检查单个端口是否被占用。

    Parameters
    ----------
    port:
        目标端口号（1-65535）
    host:
        目标主机（默认 ``127.0.0.1``）
    """
    if json_output:
        if not 1 <= port <= 65535:
            report_error(
                "portcheck",
                "c",
                code="INVALID_ARGUMENT",
                message=f"端口号无效: {port} (应在 1-65535 范围内)",
                field="port",
                expected="1-65535 之间的整数",
                json_output=True,
            )
            return
        in_use = is_port_in_use(port, host)
        occupants = get_port_occupant(port) if in_use else []
        data: dict[str, Any] = {
            "host": host,
            "port": port,
            "in_use": in_use,
            "occupants": occupants,
        }
        if in_use and not occupants:
            data["detail_note"] = _OCCUPANT_QUERY_NOTE
        emit_result("portcheck", "c", data)
        return
    check_port(port, host)


@fcmd.tool("portcheck", subcommand="s", help="扫描端口范围")
def scan_ports_cmd(start: int, end: int, host: str = "127.0.0.1", json_output: bool = False) -> None:
    """扫描端口范围，列出被占用的端口。

    Parameters
    ----------
    start:
        起始端口号
    end:
        结束端口号（含）
    host:
        目标主机（默认 ``127.0.0.1``）
    """
    if json_output:
        if start < 1 or end > 65535 or start > end:
            report_error(
                "portcheck",
                "s",
                code="INVALID_ARGUMENT",
                message=f"端口范围无效: {start}-{end} (应在 1-65535 范围内且 start <= end)",
                field="start",
                expected="1 <= start <= end <= 65535",
                json_output=True,
            )
            return
        occupied = [port for port in range(start, end + 1) if is_port_in_use(port, host)]
        emit_result(
            "portcheck",
            "s",
            {"host": host, "start": start, "end": end, "count": len(occupied), "occupied": occupied},
        )
        return
    scan_ports(start, end, host)


@fcmd.tool(
    "portcheck",
    subcommand="k",
    help="终止占用指定端口的进程（需 --force 才执行；--pid 可只终止指定进程）",
    param_help={
        "port": "目标端口号（1-65535）",
        "pid": "要终止的进程 PID；省略时配合 --force 终止该端口全部有效占用进程",
        "host": "目标主机（默认 127.0.0.1）",
        "dry_run": "仅预演，打印将终止的进程但不实际执行",
        "force": "执行闸门：不带此开关时只列候选/预演，绝不终止进程",
    },
    examples=[
        "fcmd portcheck k 5173                     # 只列候选，不终止",
        "fcmd portcheck k 5173 --force             # 终止该端口全部有效占用进程",
        "fcmd portcheck k 5173 --pid 12345 --force  # 只终止指定 PID",
        "fcmd portcheck k 5173 --force --dry-run   # 预演将终止的进程",
    ],
)
def kill_port_cmd(  # noqa: PLR0911, PLR0912, PLR0913, PLR0917 - CLI 入口参数多、失败路径多
    port: int,
    pid: int | None = None,
    host: str = "127.0.0.1",
    json_output: bool = False,
    dry_run: bool = False,
    force: bool = False,
) -> None:
    """按端口终止占用进程；``--force`` 为执行闸门，``--pid`` 可收窄到指定进程。

    Parameters
    ----------
    port:
        目标端口号（1-65535）
    pid:
        要终止的进程 PID；省略时配合 ``force`` 终止该端口全部有效占用进程
    host:
        目标主机（默认 ``127.0.0.1``）
    json_output:
        以 ``fcmd-result/1`` 信封输出结果
    dry_run:
        仅打印将终止的进程，不实际调用 terminate
    force:
        执行闸门；为 False 时只列候选/预演，绝不终止任何进程
    """
    if not 1 <= port <= 65535:
        report_error(
            "portcheck",
            "k",
            code="INVALID_ARGUMENT",
            message=f"端口号无效: {port} (应在 1-65535 范围内)",
            field="port",
            expected="1-65535 之间的整数",
            json_output=json_output,
        )
        return
    occupants = get_port_occupant(port)
    # psutil 的监听表比 bind 探测可靠：Windows 上服务以 0.0.0.0 监听时，
    # 对 127.0.0.1:<port> 的 bind 仍会成功，bind 探测会误报"空闲"（0061 D8）。
    # pid=0 的 TIME_WAIT 记录没有可终止的进程，不算占用。
    live_occupants = [occ for occ in occupants if occ["pid"] not in {"0", "-1"}]
    if not is_port_in_use(port, host) and not live_occupants:
        report_error(
            "portcheck",
            "k",
            code="NOT_FOUND",
            message=f"端口 {host}:{port} 未被占用",
            field="port",
            json_output=json_output,
        )
        return

    def _label(occ: dict[str, str]) -> str:
        return f"PID={occ['pid']} 名称={occ['name']}（{occ.get('exe', '?')}）"

    if pid is not None:
        target = next((occ for occ in live_occupants if occ["pid"] == str(pid)), None)
        if target is None:
            report_error(
                "portcheck",
                "k",
                code="INVALID_ARGUMENT",
                message=f"PID {pid} 未占用端口 {host}:{port}",
                field="pid",
                expected="占用进程列表中的 PID（可先不带 --pid 查看候选）",
                json_output=json_output,
            )
            return
        targets = [target]
    else:
        targets = live_occupants

    labels = [_label(occ) for occ in targets]
    if not force:
        if dry_run:
            if json_output:
                emit_result(
                    "portcheck",
                    "k",
                    {
                        "host": host,
                        "port": port,
                        "action": "dry_run",
                        "would_terminate": labels,
                        "force_required": True,
                        "pid": pid,
                    },
                )
            else:
                print(f"[dry-run] 若加 --force 将终止：{'、'.join(labels)}（未实际执行）")
            return
        if not live_occupants:
            note = "未查到可终止的占用进程（可能权限不足 / 监听在其它主机族 / 仅有内核残留记录）"
            if json_output:
                emit_result(
                    "portcheck",
                    "k",
                    {
                        "host": host,
                        "port": port,
                        "action": "list_candidates",
                        "occupants": [],
                        "detail_note": note,
                    },
                )
            else:
                print(f"端口 {host}:{port}：{note}")
            return
        if json_output:
            emit_result(
                "portcheck",
                "k",
                {
                    "host": host,
                    "port": port,
                    "action": "list_candidates",
                    "occupants": live_occupants,
                    "hint": "请用 --force 终止；加 --pid 可只终止指定进程",
                },
            )
        else:
            print(
                f"端口 {host}:{port} 的占用进程候选（未加 --force，未执行终止；"
                "用 --force 终止全部，--pid 可只终止指定进程）："
            )
            for occ in live_occupants:
                print(
                    f"  PID={occ['pid']}  名称={occ['name']}  exe={occ.get('exe', '?')}  状态={occ.get('state', '?')}"
                )
        return

    if dry_run:
        if json_output:
            emit_result(
                "portcheck",
                "k",
                {
                    "host": host,
                    "port": port,
                    "action": "dry_run",
                    "would_terminate": labels,
                    "pid": pid,
                    "occupants": targets,
                },
            )
        else:
            print(f"[dry-run] 将终止 {'、'.join(labels)}，未实际执行（去掉 --dry-run 即真正终止）")
        return

    from fcmd.infras.system import kill_process_by_pid

    results: list[dict[str, Any]] = []
    for occ in targets:
        pid_value = int(occ["pid"])
        result = kill_process_by_pid(pid_value)
        results.append({"pid": str(pid_value), "occupant": occ, "result": result})
    if json_output:
        emit_result(
            "portcheck",
            "k",
            {
                "host": host,
                "port": port,
                "action": "terminate",
                "results": results,
            },
        )
    else:
        for item in results:
            print(f"终止端口 {host}:{port} 占用进程 {_label(item['occupant'])}")
            print(f"  {item['result']}")


@fcmd.main("portcheck")
def main() -> None:
    pass  # pragma: no cover - @fcmd.main 装饰器替换函数体，pass 永不执行


if __name__ == "__main__":  # pragma: no cover
    main()
