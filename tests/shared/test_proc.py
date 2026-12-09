"""子进程输出解码测试：UTF-8 / GB18030 回退与 ``run_decoded`` 透传语义。"""

from __future__ import annotations

import os
import subprocess
import sys
from pathlib import Path
from typing import Any

import pytest

from fcmd.shared import proc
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


# ============================================================================ #
# 边界：空 / bytearray / 四字节 GB18030 / 未知编码 / 混合字节
# ============================================================================ #
def test_decode_output_empty_bytes() -> None:
    """空输出解码为空串（不是 ``None``）。"""
    assert decode_output(b"") == ""


def test_decode_output_bytearray() -> None:
    """bytearray 也走同一解码路径。"""
    assert decode_output(bytearray("中".encode("gb18030"))) == "中"


def test_decode_output_gb18030_four_byte_char() -> None:
    """GB18030 四字节字符（``\x95\x32\x82\x36``）不是合法 UTF-8，仍能回退解码。"""
    data = "\U00020000".encode("gb18030")
    with pytest.raises(UnicodeDecodeError):
        data.decode("utf-8")
    assert decode_output(data) == "\U00020000"


def test_decode_output_unknown_codec_falls_back(monkeypatch: pytest.MonkeyPatch) -> None:
    """候选编码不存在（``LookupError``）时继续往后回退，不向外抛。"""
    monkeypatch.setattr("fcmd.shared.proc._OUTPUT_ENCODINGS", ("no-such-codec",))
    assert decode_output(b"hi") == "hi"


def test_decode_output_mixed_bytes_never_raises() -> None:
    """UTF-8 与非法字节混排时用替换符收敛，不抛异常。"""
    assert decode_output(b"ok \xff\xfe tail").startswith("ok ")


# ============================================================================ #
# 边界：run_decoded 的 check / 找不到命令 / cwd+env 透传
# ============================================================================ #
def test_run_decoded_check_without_capture_raises() -> None:
    """``capture=False`` + ``check=True`` 失败时仍抛 ``CalledProcessError``。"""
    with pytest.raises(subprocess.CalledProcessError):
        run_decoded([sys.executable, "-c", "import sys; sys.exit(2)"], capture=False, check=True)


def test_run_decoded_file_not_found() -> None:
    """命令不存在时原样抛 ``FileNotFoundError``（由调用方包装）。"""
    with pytest.raises(FileNotFoundError):
        run_decoded(["this_command_does_not_exist_xyz"])


def test_run_decoded_passes_cwd_and_env(tmp_path: Path) -> None:
    """``cwd`` / ``env`` 原样透传，输出仍能解码。"""
    code = "import os; print(os.getcwd()); print(os.environ['FCMD_PROC_TEST'])"
    result = run_decoded([sys.executable, "-c", code], cwd=tmp_path, env={"FCMD_PROC_TEST": "hello", "PATH": ""})
    assert "hello" in result.stdout


# ============================================================================ #
# 边界：BOM（UTF-8 / UTF-16 / UTF-32）
# ============================================================================ #
def test_decode_output_utf8_bom_stripped() -> None:
    """UTF-8 BOM 被剥离，不把 U+FEFF 混进正文（PowerShell 7 常见）。"""
    assert decode_output(b"\xef\xbb\xbfhi") == "hi"


def test_decode_output_utf16_bom() -> None:
    """UTF-16（含 BOM）按 BOM 解码，不落到 GB18030 乱码。"""
    assert decode_output("中文".encode("utf-16")) == "中文"


def test_decode_output_utf16_be_bom() -> None:
    """UTF-16 BE（含 BOM）按 BOM 解码。"""
    assert decode_output(b"\xfe\xff" + "hi".encode("utf-16-be")) == "hi"


def test_decode_output_utf32_bom_precedes_utf16() -> None:
    """UTF-32 LE（``FF FE 00 00``）必须先于 UTF-16 LE（``FF FE``）判定。"""
    assert decode_output("中".encode("utf-32")) == "中"


def test_run_decoded_utf16_output() -> None:
    """子进程直接写 UTF-16 字节时仍得到原文（``wsl.exe`` / PowerShell 风格）。"""
    code = "import sys; sys.stdout.buffer.write('\u4e2d\u6587'.encode('utf-16'))"
    result = run_decoded([sys.executable, "-c", code])
    assert result.stdout == "\u4e2d\u6587"


# ============================================================================ #
# hidden_window_kwargs：GUI 打包后（无控制台）不弹子进程黑框
# ============================================================================ #
def test_hidden_window_kwargs_no_console(monkeypatch: pytest.MonkeyPatch) -> None:
    """父进程没有控制台时补上 ``CREATE_NO_WINDOW``（llmw 每秒采样 nvidia-smi）。"""
    monkeypatch.setattr(proc, "console_attached", lambda: False)
    kwargs = proc.hidden_window_kwargs()
    if os.name != "nt":
        assert kwargs == {}
        return
    nocwin = getattr(subprocess, "CREATE_NO_WINDOW", 0)  # Linux 上没有该常量
    assert kwargs["creationflags"] & nocwin


def test_hidden_window_kwargs_keeps_console(monkeypatch: pytest.MonkeyPatch) -> None:
    """有控制台（CLI 运行）时不改行为：子进程继承控制台，不丢交互与彩色输出。"""
    monkeypatch.setattr(proc, "console_attached", lambda: True)
    assert proc.hidden_window_kwargs() == {}


def test_hidden_window_kwargs_merges_existing_flags(monkeypatch: pytest.MonkeyPatch) -> None:
    """调用方已有标志位（如 ``CREATE_NEW_PROCESS_GROUP``）不会被丢掉。"""
    monkeypatch.setattr(proc, "console_attached", lambda: False)
    base = getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0)
    flags = proc.hidden_window_kwargs(base).get("creationflags", 0)
    if os.name != "nt":
        assert flags == 0
        return
    assert flags & base
    assert flags & getattr(subprocess, "CREATE_NO_WINDOW", 0)


def test_run_decoded_forwards_hidden_flags(monkeypatch: pytest.MonkeyPatch) -> None:
    """``run_decoded`` 把隐藏窗口标志透传给 ``subprocess.run``。"""
    recorded: dict[str, object] = {}

    def fake_run(cmd: Any, **kwargs: Any) -> subprocess.CompletedProcess[bytes]:
        recorded.update(kwargs)
        return subprocess.CompletedProcess(args=cmd, returncode=0, stdout=b"ok", stderr=b"")

    monkeypatch.setattr(proc, "hidden_window_kwargs", lambda flags=0: {"creationflags": 0x08000000})
    monkeypatch.setattr(proc.subprocess, "run", fake_run)
    assert run_decoded([sys.executable, "-c", "print('ok')"]).stdout == "ok"
    assert recorded["creationflags"] == 0x08000000
