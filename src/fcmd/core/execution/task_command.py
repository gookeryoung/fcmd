"""命令执行器：把 :class:`~fcmd.core.task.TaskSpec` 的 ``cmd`` 字段（list /
shell 字符串 / 可调用对象）转换为统一执行入口。

本模块作为纯执行逻辑集中地，``TaskSpec`` 仅持有配置，执行逻辑位于此处，
便于独立测试与维护。注意与 :mod:`fcmd.infras.command` 区分：后者是 CLI
工具的 subprocess 封装（返回 :class:`CommandResult`），本模块服务于
DAG 任务执行链。
"""

from __future__ import annotations

import os
import subprocess
from pathlib import Path
from typing import Any, cast

from fcmd.core.task import TaskSpec
from fcmd.shared.proc import run_decoded

__all__ = ["run_command"]


def _run_callable_command(cmd: Any, verbose: bool, cwd: Path | None) -> Any:
    """执行可调用对象，异常包装为 :class:`RuntimeError`。"""
    name = getattr(cmd, "__name__", "callable")
    if verbose:
        from fcmd.console import get_console

        get_console().print(f"  运行  {name}", style="dim", markup=False)
        if cwd is not None:
            get_console().print(f"  目录  {cwd}", style="dim", markup=False)
    try:
        return cmd()
    except Exception as e:
        # 用户提供的可调用对象可抛任意异常，包装为 RuntimeError 统一上报
        raise RuntimeError(f"可调用命令执行异常: {name}: {e}") from e


def _run_subprocess_command(cmd: str | list[str], spec: TaskSpec[Any]) -> None:
    """通过 :func:`subprocess.run` 执行 list / shell 命令。

    非零返回码抛 :class:`RuntimeError`（``verbose=False`` 时附 stderr）；
    ``cwd`` / ``env`` 通过 subprocess 参数隔离。``passthrough=True`` 时不
    捕获 stdout/stderr（透传到终端，供交互式命令使用）；此形态下 stdout/
    stderr 为 ``None``，结果处理按缺失安全跳过。

    捕获时用 :func:`fcmd.shared.proc.run_decoded` 解码：本地编码解不了的
    UTF-8 输出（如 ``git``）不再让读取线程抛 ``UnicodeDecodeError``、把
    ``stdout`` 变成 ``None``。
    """
    verbose = spec.verbose
    passthrough = spec.passthrough
    cwd = spec.cwd
    timeout = spec.timeout

    is_list = isinstance(cmd, list)
    if is_list:
        cmd_str = " ".join(arg for arg in cmd)
        label = "命令"
    else:
        cmd_str = cast(str, cmd)
        label = "Shell 命令"

    if verbose:
        from fcmd.console import print_command

        print_command(cmd_str)
        if cwd is not None:
            from fcmd.console import get_console

            get_console().print(f"  目录  {cwd}", style="dim", markup=False)

    # 合并环境变量
    run_env: dict[str, str] | None = None
    if spec.env:
        run_env = dict(os.environ)
        run_env.update(spec.env)

    try:
        result = run_decoded(
            cast(str | list[str], cmd),
            capture=not (verbose or passthrough),
            shell=not is_list,  # nosec B604 - ``run`` 字段语义即 shell 命令；``cmd`` 列表不经过 shell
            cwd=cwd,
            env=run_env,
            timeout=timeout,
            check=False,
        )
    except FileNotFoundError:
        raise RuntimeError(f"{label}未找到: {cmd_str}") from None
    except subprocess.TimeoutExpired:
        raise RuntimeError(f"{label}执行超时: {cmd_str} ({timeout}s)") from None
    except OSError as e:
        raise RuntimeError(f"{label}执行异常: {cmd_str}: {e}") from e

    if verbose and result.returncode != 0:
        from fcmd.console import get_console

        get_console().print(f"  返回码 {result.returncode}", style="dim", markup=False)

    _handle_subprocess_result(result, verbose, cmd_str, label)


def _handle_subprocess_result(
    result: subprocess.CompletedProcess[str], verbose: bool, cmd_str: str, label: str
) -> None:
    """处理 subprocess 结果：成功时透传 stdout，失败时抛 :class:`RuntimeError`。

    ``capture_output=False``（verbose/passthrough）形态下 stdout/stderr 为
    ``None``，按缺失安全跳过。
    """
    if result.returncode == 0:
        if not verbose and result.stdout:
            print(result.stdout, end="", flush=True)  # cmd 任务透传 stdout
        return

    err_msg = f"{label}执行失败: {cmd_str}（返回码 {result.returncode}）"
    if not verbose and result.stderr and result.stderr.strip():
        err_msg += f"\n{result.stderr.strip()}"
    raise RuntimeError(err_msg)


def run_command(spec: TaskSpec[Any]) -> Any:
    """执行 ``spec.cmd`` 指定的命令（list / shell 字符串 / 可调用对象）。

    - 可调用对象：直接调用，异常包装为 :class:`RuntimeError`。
    - list / str：通过 :func:`subprocess.run` 执行，非零返回码抛
      :class:`RuntimeError`（``verbose=False`` 时附 stderr）。
    - ``verbose=True`` 时通过 rich console 打印执行信息与返回码。
    - ``verbose=True`` 或 ``passthrough=True`` 时 stdout/stderr 不捕获
      （后者供交互式命令透传终端）。
    - ``cwd`` / ``env`` 通过 subprocess 参数隔离（进程级状态仅在 fn 任务路径
      使用，cmd 路径不依赖 ``os.chdir`` / ``os.environ``）。
    """
    cmd = spec.cmd
    if callable(cmd) and not isinstance(cmd, (list, str)):
        return _run_callable_command(cmd, spec.verbose, spec.cwd)
    return _run_subprocess_command(cast(str | list[str], cmd), spec)
