"""sshcopyid - SSH 公钥部署工具。

命令行参数统一以 argv 列表传给 ssh（不经过 shell），公钥文件接到 ssh 的
stdin，远端脚本作为单个 argv 元素传递：

- Linux：``sshpass -e`` 从 ``SSHPASS`` 环境变量读密码（密码不进 argv），
  公钥文件直接作为 ssh 的 stdin。
- Windows：探测最优 SSH 客户端（plink 优先 → OpenSSH 次之），plink 分支
  用 ``-pw`` 自动传密码；公钥文件同样走 stdin。
- 主机名 / 用户名 / 端口先做白名单校验，拒绝会被 ssh 当成选项的值。
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
from collections.abc import Sequence
from pathlib import Path
from typing import Any

import fcmd as fx
from fcmd.infras import dev as dev_infra

_REMOTE_SCRIPT = (
    "mkdir -p ~/.ssh && chmod 700 ~/.ssh && cat >> ~/.ssh/authorized_keys && chmod 600 ~/.ssh/authorized_keys"
)

#: 主机名允许域名、IPv4、带方括号的 IPv6；用户名为常见 POSIX 账户字符。
#: 两者都会作为 argv 元素传入 ssh，但仍需拒绝以 ``-`` 开头的值，避免被当成
#: ssh 选项（选项注入），例如 ``-oProxyCommand=...``。
_HOST_RE = re.compile(r"^[A-Za-z0-9._:\[\]-]+$")
_USER_RE = re.compile(r"^[A-Za-z0-9._-]+$")


def _validate_target(hostname: str, username: str, port: int) -> None:
    """校验连接参数，拒绝会被 ssh 当作选项或 shell 片段的值。"""
    if not _HOST_RE.fullmatch(hostname) or hostname.startswith("-"):
        raise ValueError(f"非法主机名: {hostname!r}")
    if not _USER_RE.fullmatch(username) or username.startswith("-"):
        raise ValueError(f"非法用户名: {username!r}")
    if not 1 <= port <= 65535:
        raise ValueError(f"非法端口: {port}")


def _ssh_argv(ssh_exe: str, *, port: int, timeout: int, username: str, hostname: str) -> list[str]:
    """构造 OpenSSH 命令行；公钥通过 stdin 传入，不做 shell 重定向。"""
    return [
        ssh_exe,
        "-p",
        str(port),
        "-o",
        "StrictHostKeyChecking=no",
        "-o",
        "UserKnownHostsFile=/dev/null",
        "-o",
        f"ConnectTimeout={timeout}",
        f"{username}@{hostname}",
        _REMOTE_SCRIPT,
    ]


def _run_ssh(
    argv: Sequence[str],
    keypath: Path,
    *,
    env: dict[str, str] | None = None,
    capture: bool = False,
) -> subprocess.CompletedProcess[Any]:
    """把公钥文件接到 ssh 的 stdin，避免把路径插值进 shell 字符串。"""
    with keypath.open("rb") as stdin:
        return subprocess.run(
            list(argv),
            stdin=stdin,
            env=env,
            check=False,
            capture_output=capture,
            text=capture,
        )


def _failure_message(hostname: str, username: str, port: int) -> str:
    return f"部署失败，可手动执行: ssh-copy-id -p {port} {username}@{hostname}"


@fx.tool(
    "sshcopyid",
    help="部署 SSH 公钥到远程服务器",
    description="SSH 公钥部署工具（Linux: sshpass 自动密码，Windows: plink 优先自动密码 / OpenSSH 需交互）",
)
def sshcopyid(  # noqa: PLR0913, PLR0917 - 参数与 TOML 声明保持一致
    hostname: str,
    username: str,
    password: str,
    port: int = 22,
    keypath: Path = Path("~/.ssh/id_rsa.pub"),
    timeout: int = 30,
) -> None:
    """部署 SSH 公钥到远程服务器。

    Parameters
    ----------
    hostname:
        远程服务器主机名或 IP 地址
    username:
        远程服务器用户名
    password:
        远程服务器密码（Linux 经 SSHPASS 环境变量传递，不进命令行；Windows
        检测到 plink 时经 -pw 命令行参数传递，OpenSSH 分支不自动注入密码）
    port:
        SSH 端口（默认 22）
    keypath:
        公钥文件路径（默认 ~/.ssh/id_rsa.pub，使用前展开为绝对路径）
    timeout:
        SSH 连接超时秒数（默认 30）
    """
    expanded_keypath = Path(keypath).expanduser()
    # 公钥不存在：保持原 SKIPPED 可观察行为（无执行、退出码 0）
    if not expanded_keypath.exists():
        return

    _validate_target(hostname, username, port)
    credentials = f"{username}@{hostname}"

    if sys.platform == "win32":
        client = dev_infra.resolve_windows_ssh_client()
        if client is not None and client[0] == "plink":
            # plink 没有 stdin 重定向语义之外的免交互方式，``-pw`` 是官方参数；
            # 公钥仍走 stdin，密码不进入 shell 字符串。
            argv = [
                client[1],
                "-ssh",
                "-pw",
                password,
                "-batch",
                "-P",
                str(port),
                credentials,
                _REMOTE_SCRIPT,
            ]
        else:
            ssh_exe = client[1] if client is not None else "ssh"
            argv = _ssh_argv(ssh_exe, port=port, timeout=timeout, username=username, hostname=hostname)
        result = _run_ssh(argv, expanded_keypath)
    else:
        env = dict(os.environ)
        env["SSHPASS"] = password
        argv = [
            "sshpass",
            "-e",
            *_ssh_argv("ssh", port=port, timeout=timeout, username=username, hostname=hostname),
        ]
        result = _run_ssh(argv, expanded_keypath, env=env, capture=True)

    if result.returncode != 0:
        print(_failure_message(hostname, username, port))
        raise RuntimeError(f"SSH 公钥部署失败（退出码 {result.returncode}）")

    print(f"SSH 密钥已部署到 {username}@{hostname}:{port}")


@fx.main("sshcopyid")
def main() -> None:
    pass  # pragma: no cover - @fcmd.main 装饰器替换函数体，pass 永不执行


if __name__ == "__main__":
    main()
