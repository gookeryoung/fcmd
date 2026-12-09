"""测试基础设施：跨测试共享的 pytest fixtures。

本文件提供 e2e 测试专用的 subprocess 执行 fixture：
- ``fcmd``  —— 子进程内执行 ``python -m fcmd ...``，返回
  :class:`CmdResult`（与 subprocess.CompletedProcess 兼容）
- ``tmp_home`` —— 隔离的 ``$HOME`` 目录，防止持久化副作用污染用户文件

fixture 工作目录默认指向 pytest ``tmp_path``，e2e 用例在其中读写文件，
不影响仓库。
"""

from __future__ import annotations

import os
import subprocess
import sys
from collections.abc import Callable, Iterator, Mapping
from pathlib import Path
from typing import Any

import pytest

# Python 3.10 上把 PySide6 导入映射到 PySide2；测试文件的 importorskip 也能命中。
from fcmd.gui.compat import install as _install_qt_compat

_install_qt_compat()


@pytest.fixture(scope="session", autouse=True)
def _shared_qapplication() -> Iterator[None]:
    """会话级 QApplication：Qt 控件必须先有 QApplication 才能构造。

    此前多个 Qt 用例（如 ``RecommendationRow``）依赖「同进程里别的用例先创建过
    QApplication」的隐式顺序；xdist 分片一旦换了派发顺序，工作进程就直接
    ``Aborted``（Linux CI 实测 worker crashed）。这里每个工作进程显式建一次，
    单文件运行 / IDE 单测 / 任意分片都不再依赖执行顺序。
    """
    try:
        from PySide6.QtWidgets import QApplication
    except ImportError:  # pragma: no cover - 没装 Qt 绑定的环境
        yield
        return
    if QApplication.instance() is None:
        # 无显示器的 Linux（CI 容器）必须离屏；显式设置过的环境尊重外部配置
        if sys.platform.startswith("linux") and "QT_QPA_PLATFORM" not in os.environ:
            os.environ["QT_QPA_PLATFORM"] = "offscreen"
        QApplication([])
    yield


@pytest.fixture(scope="session", autouse=True)
def _builtin_tools_registered() -> None:
    """会话启动时注册全部内置工具（含 DSL 声明式命令），幂等。

    保证任一测试文件可独立运行（单文件/IDE 单测/分片），
    不再依赖其他测试文件导入副作用触发工具发现。
    """
    from fcmd.cli._discovery import ensure_tools_discovered

    ensure_tools_discovered()


class CmdResult:
    """命令执行结果的便捷包装。

    提供 ``returncode`` / ``stdout`` / ``stderr`` 属性，
    以及 ``check_ok()`` 方法。
    """

    def __init__(self, proc: subprocess.CompletedProcess[str]) -> None:
        self._proc = proc

    @property
    def returncode(self) -> int:
        return self._proc.returncode

    @property
    def stdout(self) -> str:
        return self._proc.stdout

    @property
    def stderr(self) -> str:
        return self._proc.stderr

    def check_ok(self) -> None:
        """断言命令成功退出（returncode=0），失败时打印完整输出。"""
        if self._proc.returncode != 0:
            raise AssertionError(
                f"命令失败 (exit {self._proc.returncode}):\nstdout:\n{self._proc.stdout}\nstderr:\n{self._proc.stderr}"
            )


@pytest.fixture
def tmp_home(tmp_path: Path) -> Path:
    """隔离的 ``$HOME`` 目录（用于持久化 e2e 测试）。"""
    home = tmp_path / "fakehome"
    home.mkdir(parents=True, exist_ok=True)
    return home


@pytest.fixture
def fcmd(tmp_path: Path, tmp_home: Path) -> Callable[..., CmdResult]:
    """子进程内执行 fcmd 命令的 fixture。

    Parameters
    ----------
    tmp_path:
        pytest 自动注入的临时目录（作为 CWD）
    tmp_home:
        隔离的 ``$HOME``

    Returns
    -------
    callable
        ``fcmd(tool, *args, expect=0, stdin=None, env=None, timeout=30)``
        → :class:`CmdResult`
    """

    def run(
        tool: str | None,
        *args: str,
        expect: int | None = 0,
        stdin: str | None = None,
        env: Mapping[str, str] | None = None,
        timeout: float = 30.0,
    ) -> CmdResult:
        cmd: list[str] = [sys.executable, "-m", "fcmd"]
        if tool is not None:
            cmd.append(tool)
        cmd.extend(args)

        merged_env = dict(os.environ)
        merged_env["HOME"] = str(tmp_home)
        # 强制覆盖：父进程可能带着 PYTHONIOENCODING=cp936（Windows 中文环境），
        # 子进程若沿用会输出 GBK 字节，与下方 encoding="utf-8" 解码不一致。
        merged_env["PYTHONIOENCODING"] = "utf-8"
        if env:
            merged_env.update(env)

        proc = subprocess.run(
            cmd,
            capture_output=True,
            text=True,
            # 子进程输出已被 PYTHONIOENCODING 固定为 UTF-8；显式指定解码，
            # 避免 Windows 中文locale（cp936）下按本地编码解码失败。
            encoding="utf-8",
            input=stdin,
            cwd=str(tmp_path),
            env=merged_env,
            timeout=timeout,
            check=False,
        )
        result = CmdResult(proc)
        if expect is not None and proc.returncode != expect:
            raise AssertionError(
                f"命令退出码为 {proc.returncode}，期望 {expect}:\n"
                f"命令: {' '.join(cmd)}\n"
                f"stdout:\n{proc.stdout}\n"
                f"stderr:\n{proc.stderr}"
            )
        return result

    return run


@pytest.fixture(autouse=True)
def _forbid_wsl_distro_start() -> Any:
    """全局守卫：任何测试都不允许真正启动 / 改动 WSL 实例。

    起因：``llmw`` 的 vLLM 平台探测会对每个发行版执行 ``wsl -d <名称>``，而窗口
    构造就会调用它——跑测试（或打开 llmw）会把开发机上的 Ubuntu / kali-linux
    一个个启动起来。只读命令（``--version`` / ``-l -v`` / ``--status``）放行；
    带 ``-d`` / ``--exec`` / ``--terminate`` / ``--import`` 等的调用直接失败，
    逼用例注入假执行器，防止以后再次引入隐式启动。
    """
    from tests.helpers import forbid_wsl_distro_start

    restore = forbid_wsl_distro_start()
    yield
    restore()


def pytest_collection_modifyitems(items: list[pytest.Item]) -> None:
    """把 ``slow`` 用例排到最前（稳定排序，组内顺序不变）。

    ``xdist`` 按收集顺序分批派发用例：超时等待 / 子进程 / 性能采样这类单例
    5~11s 的慢用例若落在队尾，前面 99% 的快用例跑完后，进度条会长时间停在
    最后几个慢用例上不动。先派发慢用例，它们的执行时间就被后面成百上千个
    快用例覆盖掉，整轮总时长从「快用例 + 最后一个慢用例」降到「快用例」。
    """
    items.sort(key=lambda item: "slow" not in item.keywords)
