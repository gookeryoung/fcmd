"""子进程输出解码：先按 UTF-8、再按 GB18030 解码，永不因编码失败丢输出。

``subprocess.run(..., text=True)`` 用**进程本地编码**（简体中文 Windows 上是
``cp936``）解码子进程输出。很多工具（``git``、``pip`` 等）在管道里输出 UTF-8，
字节序列一旦被 ``cp936`` 判为非法，异常会在 Windows 的读取线程里抛出——该线程
直接结束，``subprocess.run`` 只拿到 ``stdout=None``，调用方再 ``None.strip()``
就变成 ``AttributeError``。用户侧看到的是「编码错误 + threading 报错 +
NoneType 没有 strip」三条混在一起。

本模块改为「捕获字节，再统一解码」：

- 先看 BOM：UTF-16 / UTF-32 输出（PowerShell、``wsl.exe`` 等）按 BOM 解码；
- 再按 UTF-8 解（``git`` 等工具的默认输出）；
- 失败再按 GB18030 解（简体中文 Windows 原生工具）；
- 都不匹配时按 ``errors="replace"`` 收敛，宁可显示 ``�`` 也不丢整段输出。

放在 ``shared`` 层（ADR 0001）：``core`` 的 cmd 任务执行器、``infras`` 的命令
封装与 ``tools`` 的 git 子进程都要用同一套解码口径。
"""

from __future__ import annotations

import codecs
import os
import subprocess
from collections.abc import Sequence
from typing import Any, cast

__all__ = ["console_attached", "decode_output", "hidden_window_kwargs", "run_decoded"]

_CREATE_NO_WINDOW = getattr(subprocess, "CREATE_NO_WINDOW", 0)
"""Windows ``CREATE_NO_WINDOW``；其它平台为 ``0``（视为不支持）。"""

_OUTPUT_ENCODINGS: tuple[str, ...] = ("utf-8", "gb18030")
"""候选解码顺序：管道输出多为 UTF-8，其次才是简体中文 Windows 本地编码的父集。"""

_BOMS: tuple[tuple[bytes, str], ...] = (
    (codecs.BOM_UTF32_LE, "utf-32"),
    (codecs.BOM_UTF32_BE, "utf-32"),
    (codecs.BOM_UTF8, "utf-8-sig"),
    (codecs.BOM_UTF16_LE, "utf-16"),
    (codecs.BOM_UTF16_BE, "utf-16"),
)
"""带 BOM 的输出按 BOM 解码；UTF-32 LE 必须排在 UTF-16 LE 之前（``FF FE 00 00``）。"""


def decode_output(data: bytes | bytearray | str | None) -> str:
    """把子进程输出解码为文本；``None``（未捕获）归一为空串。

    已经是文本时原样返回，方便测试替身（mock）继续返回 ``str``。
    """
    if data is None:
        return ""
    if isinstance(data, str):
        return data
    for bom, encoding in _BOMS:
        if data.startswith(bom):
            return data.decode(encoding, errors="replace")
    for encoding in _OUTPUT_ENCODINGS:
        try:
            return data.decode(encoding)
        except (UnicodeDecodeError, LookupError):
            continue
    return data.decode("utf-8", errors="replace")


def console_attached() -> bool:
    """当前进程是否连着控制台；打包成 GUI 可执行文件后返回 ``False``。

    只用 Windows API 判断（:func:`ctypes.windll.kernel32.GetConsoleWindow`）；
    非 Windows 或查询失败时按「有控制台」处理，保持原有行为。
    """
    if os.name != "nt":
        return True
    try:
        import ctypes

        # ctypes.windll 只在 Windows 的 typeshed 中存在；Linux 平台类型检查（pyrefly
        # --python-platform linux）下会被推断成 None，这里 cast 成 Any 避免跨平台误报。
        windll = cast("Any", getattr(ctypes, "windll", None))
        if windll is None:  # pragma: no cover - 仅非 Windows 解释器走到
            return True
        return bool(windll.kernel32.GetConsoleWindow())
    except Exception:  # pragma: no cover - 受限环境 / ctypes 不可用
        return True


def hidden_window_kwargs(creationflags: int = 0) -> dict[str, Any]:
    """子进程创建参数：父进程没有控制台时隐藏子进程的控制台窗口。

    打包成 GUI 可执行文件后进程不带控制台，Windows 会给每个控制台子进程
    （``nvidia-smi`` / ``powershell`` / 转换脚本…）新建一个控制台窗口：llmw
    概览页每秒采样一次 GPU，就会每秒闪一个黑框。父进程有控制台（CLI 运行 /
    ``python -m``）时返回空字典——子进程继承控制台，既不会闪窗也不丢交互与
    彩色输出。

    ``creationflags`` 是调用方已有的标志（如 ``CREATE_NEW_PROCESS_GROUP``），
    按位或合并后返回；调用方原有的标志不会因为「有控制台」而丢失。
    """
    if _CREATE_NO_WINDOW and not console_attached():
        creationflags |= _CREATE_NO_WINDOW
    if not creationflags:
        return {}
    return {"creationflags": creationflags}


def run_decoded(
    cmd: str | Sequence[str],
    *,
    capture: bool = True,
    **kwargs: Any,
) -> subprocess.CompletedProcess[str]:
    """执行子进程并用 :func:`decode_output` 解码 stdout / stderr。

    ``capture=False``（透传终端）时与 ``subprocess.run`` 一致，stdout / stderr
    为 ``None``，调用方需按缺失处理。其余 ``kwargs``（``shell`` / ``cwd`` /
    ``env`` / ``timeout`` / ``check``）原样透传；GUI 打包后（无控制台）自动
    补上隐藏窗口标志（见 :func:`hidden_window_kwargs`）。
    """
    kwargs.update(hidden_window_kwargs(int(kwargs.get("creationflags", 0))))
    result = subprocess.run(cmd, capture_output=capture, **kwargs)  # noqa: PLW1510 - check 由调用方决定
    if not capture:
        return result
    return subprocess.CompletedProcess(
        args=getattr(result, "args", cmd),
        returncode=result.returncode,
        stdout=decode_output(result.stdout),
        stderr=decode_output(result.stderr),
    )
