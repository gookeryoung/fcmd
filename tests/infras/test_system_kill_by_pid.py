"""infras.system.kill_process_by_pid 单测。

验证按 PID 终止单个进程：
- terminate → wait_procs(3) → kill 的优雅退出链
- NoSuchProcess 视为成功、AccessDenied 明确报错
- 一次只处理一个 PID
"""

from __future__ import annotations

from typing import Any

import psutil
import pytest

from fcmd.infras.system import kill_process_by_pid


class _FakeProc:
    """psutil.Process 替身：记录 terminate/kill 调用与抛出的异常。"""

    def __init__(
        self,
        pid: int,
        *,
        terminate_exc: BaseException | None = None,
        kill_exc: BaseException | None = None,
    ) -> None:
        self.pid = pid
        self.terminated = False
        self.killed = False
        self._terminate_exc = terminate_exc
        self._kill_exc = kill_exc

    def terminate(self) -> None:
        if self._terminate_exc is not None:
            raise self._terminate_exc
        self.terminated = True

    def kill(self) -> None:
        if self._kill_exc is not None:
            raise self._kill_exc
        self.killed = True


def _patch(
    monkeypatch: pytest.MonkeyPatch,
    proc: _FakeProc | BaseException,
    *,
    alive: bool = False,
) -> None:
    """替换 psutil.Process / psutil.wait_procs。"""

    def fake_process(pid: int) -> Any:
        if isinstance(proc, BaseException):
            raise proc
        return proc

    def fake_wait_procs(targets: list[Any], timeout: float | None = None) -> tuple[list[Any], list[Any]]:
        assert timeout == 3
        assert len(targets) == 1
        if alive:
            return [], targets
        return targets, []

    monkeypatch.setattr(psutil, "Process", fake_process)
    monkeypatch.setattr(psutil, "wait_procs", fake_wait_procs)


class TestKillProcessByPid:
    """``kill_process_by_pid`` 按 PID 终止语义。"""

    def test_terminates_gracefully(self, monkeypatch: pytest.MonkeyPatch) -> None:
        """terminate 后进程退出，返回已终止。"""
        proc = _FakeProc(12345)
        _patch(monkeypatch, proc)
        assert kill_process_by_pid(12345) == "PID=12345 已终止"
        assert proc.terminated is True
        assert proc.killed is False

    def test_force_kills_stubborn_process(self, monkeypatch: pytest.MonkeyPatch) -> None:
        """terminate 后仍存活则 kill 强制终止。"""
        proc = _FakeProc(12345)
        _patch(monkeypatch, proc, alive=True)
        assert kill_process_by_pid(12345) == "PID=12345 已强制终止"
        assert proc.terminated is True
        assert proc.killed is True

    def test_already_gone_is_success(self, monkeypatch: pytest.MonkeyPatch) -> None:
        """Process(pid) 时进程已消失，视为成功。"""
        _patch(monkeypatch, psutil.NoSuchProcess(12345))
        assert kill_process_by_pid(12345) == "PID=12345 已退出"

    def test_access_denied_on_lookup(self, monkeypatch: pytest.MonkeyPatch) -> None:
        """访问进程被拒绝，明确报错。"""
        _patch(monkeypatch, psutil.AccessDenied(12345))
        assert kill_process_by_pid(12345) == "PID=12345 权限不足，无法访问进程"

    def test_access_denied_on_terminate(self, monkeypatch: pytest.MonkeyPatch) -> None:
        """terminate 被拒绝，明确报错。"""
        proc = _FakeProc(12345, terminate_exc=psutil.AccessDenied(12345))
        _patch(monkeypatch, proc)
        assert kill_process_by_pid(12345) == "PID=12345 权限不足，无法终止"

    def test_access_denied_on_kill(self, monkeypatch: pytest.MonkeyPatch) -> None:
        """kill 被拒绝，明确报错。"""
        proc = _FakeProc(12345, kill_exc=psutil.AccessDenied(12345))
        _patch(monkeypatch, proc, alive=True)
        assert kill_process_by_pid(12345) == "PID=12345 权限不足，无法强制终止"
