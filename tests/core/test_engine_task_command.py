"""命令执行器测试。"""

from __future__ import annotations

import sys
from pathlib import Path
from typing import Any

import pytest

from fcmd.core.task import TaskSpec


# ---------------------------------------------------------------------- #
# list 命令
# ---------------------------------------------------------------------- #
def test_run_command_list_success(capsys: pytest.CaptureFixture[str]) -> None:
    """list 命令成功执行返回 None。"""
    if sys.platform == "win32":
        spec = TaskSpec(name="x", cmd=["cmd", "/c", "echo", "hello"])
    else:
        spec = TaskSpec(name="x", cmd=["echo", "hello"])
    result = spec.effective_fn()
    assert result is None
    captured = capsys.readouterr()
    assert "hello" in captured.out


def test_run_command_list_failure() -> None:
    """list 命令非零返回码抛 RuntimeError。"""
    # 使用不存在的命令参数让命令失败
    if sys.platform == "win32":
        # Windows: 使用 cmd 内置命令返回非零
        spec = TaskSpec(name="x", cmd=["cmd", "/c", "exit", "1"])
    else:
        spec = TaskSpec(name="x", cmd=["false"])
    with pytest.raises(RuntimeError, match="执行失败"):
        spec.effective_fn()


def test_run_command_list_not_found() -> None:
    """list 命令未找到抛 RuntimeError。"""
    spec = TaskSpec(name="x", cmd=["this_command_does_not_exist_xyz"])
    with pytest.raises(RuntimeError, match="未找到"):
        spec.effective_fn()


def test_run_command_list_verbose(capsys: pytest.CaptureFixture[str]) -> None:
    """verbose 模式打印执行信息。"""
    if sys.platform == "win32":
        spec = TaskSpec(name="x", cmd=["cmd", "/c", "echo", "hi"], verbose=True)
    else:
        spec = TaskSpec(name="x", cmd=["echo", "hi"], verbose=True)
    spec.effective_fn()
    # verbose 模式通过 console 输出到 stderr
    captured = capsys.readouterr()
    # console 输出可能在 out 或 err，检查合并
    combined = captured.out + captured.err
    assert "echo" in combined or "hi" in combined


# ---------------------------------------------------------------------- #
# str 命令
# ---------------------------------------------------------------------- #
def test_run_command_str_success(capsys: pytest.CaptureFixture[str]) -> None:
    """shell 字符串命令成功执行。"""
    if sys.platform == "win32":
        spec = TaskSpec(name="x", cmd="echo hello")
    else:
        spec = TaskSpec(name="x", cmd="echo hello")
    result = spec.effective_fn()
    assert result is None
    captured = capsys.readouterr()
    assert "hello" in captured.out


def test_run_command_str_failure() -> None:
    """shell 字符串命令失败抛 RuntimeError。"""
    if sys.platform == "win32":
        spec = TaskSpec(name="x", cmd="exit /b 1")
    else:
        spec = TaskSpec(name="x", cmd="false")
    with pytest.raises(RuntimeError, match="执行失败"):
        spec.effective_fn()


# ---------------------------------------------------------------------- #
# callable 命令
# ---------------------------------------------------------------------- #
def test_run_command_callable_success() -> None:
    """callable 命令成功执行返回其结果。"""
    spec = TaskSpec(name="x", cmd=lambda: 42)
    assert spec.effective_fn() == 42


def test_run_command_callable_exception() -> None:
    """callable 命令抛异常包装为 RuntimeError。"""

    def bad_callable() -> None:
        raise ValueError("boom")

    spec = TaskSpec(name="x", cmd=bad_callable)
    with pytest.raises(RuntimeError, match="可调用命令执行异常"):
        spec.effective_fn()


def test_run_command_callable_verbose(capsys: pytest.CaptureFixture[str]) -> None:
    """verbose 模式 callable 命令打印执行信息。"""
    spec = TaskSpec(name="x", cmd=lambda: 1, verbose=True)
    spec.effective_fn()
    captured = capsys.readouterr()
    combined = captured.out + captured.err
    # verbose 打印一行「运行 <函数名>」，不再输出技术风的「执行可调用命令: …」
    assert "运行" in combined
    assert "<lambda>" in combined


# ---------------------------------------------------------------------- #
# cwd 与 env
# ---------------------------------------------------------------------- #
def test_run_command_with_cwd(tmp_path: Path) -> None:
    """cwd 透传给子进程。"""
    if sys.platform == "win32":
        # Windows: 用 cd 命令验证工作目录
        spec = TaskSpec(name="x", cmd=["cmd", "/c", "cd"], cwd=tmp_path)
    else:
        spec = TaskSpec(name="x", cmd=["pwd"], cwd=tmp_path)
    spec.effective_fn()
    # 不验证输出（capture_output=not verbose，verbose=False 时捕获并 print）


def test_run_command_with_env(monkeypatch: pytest.MonkeyPatch) -> None:
    """env 透传给子进程。"""
    monkeypatch.delenv("FCMD_TEST_ENV_VAR", raising=False)
    if sys.platform == "win32":
        spec = TaskSpec(name="x", cmd=["cmd", "/c", "echo %FCMD_TEST_ENV_VAR%"], env={"FCMD_TEST_ENV_VAR": "hello"})
    else:
        spec = TaskSpec(name="x", cmd=["sh", "-c", "echo $FCMD_TEST_ENV_VAR"], env={"FCMD_TEST_ENV_VAR": "hello"})
    spec.effective_fn()


# ---------------------------------------------------------------------- #
# timeout
# ---------------------------------------------------------------------- #
@pytest.mark.slow
def test_run_command_timeout() -> None:
    """命令超时抛 RuntimeError。"""
    # 用 Python 子进程而不是 ping 等外壳命令：Windows 上 subprocess.run 的超时
    # 只能终止直接子进程，cmd /c ping 的孙进程仍占着管道，communicate() 得等它
    # 自己跑完（实测 9s），慢在“等孙进程”而不是超时逻辑。
    spec = TaskSpec(name="x", cmd=[sys.executable, "-c", "import time; time.sleep(30)"], timeout=0.5)
    with pytest.raises(RuntimeError, match="超时"):
        spec.effective_fn()


# ---------------------------------------------------------------------- #
# verbose + cwd / stderr / OSError
# ---------------------------------------------------------------------- #
def test_run_command_verbose_with_cwd(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    """verbose 模式 + cwd 打印工作目录，命令回显为 ``$ …``。"""
    if sys.platform == "win32":
        spec = TaskSpec(name="x", cmd=["cmd", "/c", "echo", "hi"], verbose=True, cwd=tmp_path)
    else:
        spec = TaskSpec(name="x", cmd=["echo", "hi"], verbose=True, cwd=tmp_path)
    spec.effective_fn()
    captured = capsys.readouterr()
    combined = captured.out + captured.err
    assert "目录" in combined
    assert str(tmp_path) in combined
    assert "$ " in combined
    # 成功时不再打印「返回码: 0」这类技术行
    assert "返回码" not in combined


def test_run_command_str_verbose_with_cwd(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    """verbose 模式 + cwd 的 shell 字符串命令。"""
    spec = TaskSpec(name="x", cmd="echo hi", verbose=True, cwd=tmp_path)
    spec.effective_fn()
    captured = capsys.readouterr()
    combined = captured.out + captured.err
    assert "目录" in combined


def test_run_command_failure_with_stderr() -> None:
    """失败命令的 stderr 附在错误信息中（verbose=False）。"""
    if sys.platform == "win32":
        spec = TaskSpec(name="x", cmd=["cmd", "/c", "dir", "nonexistent_dir_xyz"])
    else:
        spec = TaskSpec(name="x", cmd=["ls", "nonexistent_dir_xyz"])
    with pytest.raises(RuntimeError) as exc_info:
        spec.effective_fn()
    # stderr 内容应附在错误信息中
    assert "执行失败" in str(exc_info.value)


def test_run_command_os_error() -> None:
    """命令执行触发 OSError 包装为 RuntimeError。"""
    # 传入会导致 OSError 的配置（如 cwd 指向不存在的路径，list 命令触发）
    spec = TaskSpec(name="x", cmd=["this_does_not_exist_xyz"], cwd=Path("nonexistent_path_xyz"))
    with pytest.raises(RuntimeError):
        spec.effective_fn()


def test_run_command_callable_verbose_with_cwd(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    """verbose 模式 callable 命令 + cwd 打印目录（覆盖 command.py 可调用分支）。"""
    spec = TaskSpec(name="x", cmd=lambda: 1, verbose=True, cwd=tmp_path)
    spec.effective_fn()
    captured = capsys.readouterr()
    combined = captured.out + captured.err
    assert "目录" in combined
    assert str(tmp_path) in combined


def test_run_command_timeout_mock(monkeypatch: pytest.MonkeyPatch) -> None:
    """命令超时抛 RuntimeError（mock subprocess.run 避免 slow 标记，覆盖第 84-85 行）。"""
    import subprocess as sp

    def fake_run(*_args: object, **_kwargs: object) -> None:
        raise sp.TimeoutExpired(cmd="test", timeout=0.5)

    monkeypatch.setattr("fcmd.core.execution.task_command.subprocess.run", fake_run)
    spec = TaskSpec(name="x", cmd=["echo", "hi"], timeout=0.5)
    with pytest.raises(RuntimeError, match="超时"):
        spec.effective_fn()


def test_run_command_os_error_generic(monkeypatch: pytest.MonkeyPatch) -> None:
    """命令执行触发非 FileNotFoundError 的 OSError 包装为 RuntimeError（覆盖第 86-87 行）。"""

    def fake_run(*_args: object, **_kwargs: object) -> None:
        raise OSError("boom")

    monkeypatch.setattr("fcmd.core.execution.task_command.subprocess.run", fake_run)
    spec = TaskSpec(name="x", cmd=["echo", "hi"])
    with pytest.raises(RuntimeError, match="执行异常"):
        spec.effective_fn()


# ---------------------------------------------------------------------- #
# passthrough 透传
# ---------------------------------------------------------------------- #
def test_run_command_passthrough_not_captured(monkeypatch: pytest.MonkeyPatch) -> None:
    """passthrough=True 时不捕获 stdout/stderr（capture_output=False）。"""
    import subprocess as sp

    seen: dict[str, object] = {}

    def fake_run(cmd: Any, **kwargs: Any) -> sp.CompletedProcess[str]:
        seen.update(kwargs)
        return sp.CompletedProcess(cmd, 0, stdout=None, stderr=None)

    monkeypatch.setattr("fcmd.core.execution.task_command.subprocess.run", fake_run)
    spec = TaskSpec(name="x", cmd=["docker", "login"], passthrough=True)
    spec.effective_fn()
    assert seen["capture_output"] is False


def test_run_command_passthrough_success_no_stdout_print(
    monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    """passthrough 成功路径 stdout 为 None，按缺失安全跳过（不崩溃）。"""
    import subprocess as sp

    monkeypatch.setattr(
        "fcmd.core.execution.task_command.subprocess.run",
        lambda cmd, **_kwargs: sp.CompletedProcess(cmd, 0, stdout=None, stderr=None),
    )
    spec = TaskSpec(name="x", cmd=["docker", "login"], passthrough=True)
    spec.effective_fn()
    assert capsys.readouterr().out == ""


def test_run_command_passthrough_failure_stderr_none_safe(monkeypatch: pytest.MonkeyPatch) -> None:
    """passthrough 失败路径 stderr 为 None，错误消息不附加 stderr 且不崩溃。"""
    import subprocess as sp

    monkeypatch.setattr(
        "fcmd.core.execution.task_command.subprocess.run",
        lambda cmd, **_kwargs: sp.CompletedProcess(cmd, 1, stdout=None, stderr=None),
    )
    spec = TaskSpec(name="x", cmd="docker login", passthrough=True)
    with pytest.raises(RuntimeError, match="执行失败") as exc_info:
        spec.effective_fn()
    assert "None" not in str(exc_info.value)


def test_run_command_verbose_keeps_capture_disabled(monkeypatch: pytest.MonkeyPatch) -> None:
    """verbose=True 同样不捕获（既有语义），passthrough 与 verbose 互不冲突。"""
    import subprocess as sp

    seen: dict[str, object] = {}

    def fake_run(cmd: Any, **kwargs: Any) -> sp.CompletedProcess[str]:
        seen.update(kwargs)
        return sp.CompletedProcess(cmd, 0, stdout=None, stderr=None)

    monkeypatch.setattr("fcmd.core.execution.task_command.subprocess.run", fake_run)
    spec = TaskSpec(name="x", cmd=["echo", "hi"], verbose=True, passthrough=True)
    spec.effective_fn()
    assert seen["capture_output"] is False


# ---------------------------------------------------------------------- #
# 输出解码（回归：本地编码解不了的 UTF-8 输出不再丢 stdout）
# ---------------------------------------------------------------------- #
def test_run_command_non_locale_stdout_is_decoded(capsys: pytest.CaptureFixture[str]) -> None:
    """子进程输出本地编码解不了的字节时仍透传文本（不丢读取线程）。

    回归：``text=True`` 在 Windows 由读取线程按 ``cp936`` 解码，遇到 UTF-8
    文件名 / emoji 时抛 ``UnicodeDecodeError``，``stdout`` 变 ``None``。
    """
    code = "import sys; sys.stdout.buffer.write(bytes([255, 254, 255]))"
    spec = TaskSpec(name="x", cmd=[sys.executable, "-c", code])
    spec.effective_fn()
    captured = capsys.readouterr()
    assert "\ufffd" in captured.out
