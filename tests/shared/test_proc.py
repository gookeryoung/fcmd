"""子进程输出解码测试：UTF-8 / GB18030 回退与 ``run_decoded`` 透传语义。"""

from __future__ import annotations

import subprocess
import sys

import pytest

from fcmd.shared.proc import decode_output, run_decoded


# ============================================================================ #
# decode_output
# ============================================================================ #
def test_decode_output_none_is_empty() -> None:
    """未捕获（``None``）归一为空串，调用方不再需要判空。"""
    assert decode_output(None) == ""


def test_decode_output_str_passthrough() -> None:
    """已是文本时原样返回（测试替身可能返回 str）。"""
    assert decode_output("hello") == "hello"


def test_decode_output_utf8() -> None:
    """UTF-8 字节按 UTF-8 解码（git 等管道输出的默认编码）。"""
    assert decode_output("中文😀".encode()) == "中文😀"


def test_decode_output_gb18030_fallback() -> None:
    """非 UTF-8 的简体中文本地编码回退到 GB18030。"""
    data = "中".encode("gb18030")
    with pytest.raises(UnicodeDecodeError):
        data.decode("utf-8")
    assert decode_output(data) == "中"


def test_decode_output_undecodable_uses_replacement() -> None:
    """两种编码都解不了时用替换符收敛，不抛异常。"""
    text = decode_output(b"\xff\xfe\xff")
    assert "\ufffd" in text


# ============================================================================ #
# run_decoded
# ============================================================================ #
def test_run_decoded_non_locale_output_does_not_crash() -> None:
    """子进程输出本地编码解不了的字节时仍拿到完整文本。

    回归：``text=True`` 下 Windows 读取线程抛 ``UnicodeDecodeError``，
    ``subprocess.run`` 返回 ``stdout=None``，调用方随后 ``.strip()`` 崩溃。
    """
    result = run_decoded([sys.executable, "-c", "import sys; sys.stdout.buffer.write(b'\\xff\\xfe\\xff')"])
    assert result.returncode == 0
    assert result.stdout is not None
    assert "\ufffd" in result.stdout


def test_run_decoded_utf8_output() -> None:
    """UTF-8 输出按原样解码（不受进程本地编码影响）。"""
    code = "import sys; sys.stdout.buffer.write('中文😀'.encode())"
    result = run_decoded([sys.executable, "-c", code])
    assert result.stdout == "中文😀"


def test_run_decoded_capture_false_keeps_none() -> None:
    """``capture=False`` 与 ``subprocess.run`` 一致：stdout / stderr 为 ``None``。"""
    result = run_decoded([sys.executable, "-c", "print('hi')"], capture=False)
    assert result.stdout is None
    assert result.stderr is None


def test_run_decoded_check_true_raises() -> None:
    """``check=True`` 原样透传给 ``subprocess.run``。"""
    with pytest.raises(subprocess.CalledProcessError):
        run_decoded([sys.executable, "-c", "import sys; sys.exit(1)"], check=True)
