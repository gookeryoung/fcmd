"""fcmd 的 Python SDK：只消费稳定的 ``--json`` 契约，不复制任何工具逻辑。

设计边界（ADR 0014 P2 / I5）：

- 同一 wheel 内提供，不新增发行包；
- 每个调用都是一次 ``python -m fcmd <工具> --json``，与命令行、uvx 走同一份 Rust 实现；
- 只做「拼参数 → 解析信封 → 返回结构」，不在 Python 里实现 hash / json / wc 的业务；
- 错误不定义第二套分类：``Result.error.kind`` 与退出码就是信封里的值。

工具失败（退出码非零但仍有 JSON 信封）返回 ``Result(ok=False)``，不抛异常；
只有「连信封都拿不到」（用法错误、解释器缺失）才抛 ``RuntimeError``。
"""

from __future__ import annotations

import json as _json
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path
from typing import Any


@dataclass(frozen=True)
class Error:
    """信封里的 ``error``：``kind`` 稳定，``message`` 允许改文案。"""

    kind: str
    message: str


@dataclass(frozen=True)
class Result:
    """一次工具调用的结构化结果。``ok`` 是唯一该用来判断成败的字段。"""

    ok: bool
    tool: str
    version: str
    exit_code: int
    data: dict[str, Any] | None = None
    error: Error | None = None

    def __bool__(self) -> bool:
        return self.ok


def call(*args: str | Path, stdin: str | bytes | None = None) -> Result:
    """调用任意工具并返回信封。``--json`` 会自动补上。

    ``stdin`` 给定时通过管道喂给子进程（``hash`` / ``json`` / ``wc`` 的 `-` 输入）。
    拿不到 JSON 信封时抛 ``RuntimeError``——那是调用方式错了，不是工具的业务错误。
    """
    argv = [str(item) for item in args]
    if "--json" not in argv:
        argv.append("--json")

    if not sys.executable:
        raise RuntimeError("当前解释器没有 sys.executable，无法启动 fcmd 子进程")

    payload = stdin
    if isinstance(payload, str):
        payload = payload.encode("utf-8")

    proc = subprocess.run(
        [sys.executable, "-m", "fcmd", *argv],
        input=payload,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )

    stdout = proc.stdout.decode("utf-8", errors="replace")
    if not stdout.strip():
        stderr = proc.stderr.decode("utf-8", errors="replace").strip()
        raise RuntimeError(f"fcmd 没有返回 JSON 信封（退出码 {proc.returncode}）：{stderr}")

    try:
        envelope = _json.loads(stdout)
    except _json.JSONDecodeError as exc:
        raise RuntimeError(
            f"fcmd 输出不是合法 JSON（退出码 {proc.returncode}）：{stdout[:400]!r}"
        ) from exc

    if not isinstance(envelope, dict) or "ok" not in envelope:
        raise RuntimeError(f"fcmd 输出不是 JSON 信封：{stdout[:400]!r}")

    if envelope.get("ok"):
        return Result(
            ok=True,
            tool=str(envelope.get("tool", "")),
            version=str(envelope.get("version", "")),
            exit_code=proc.returncode,
            data=envelope.get("data") or {},
        )

    raw_error = envelope.get("error") or {}
    return Result(
        ok=False,
        tool=str(envelope.get("tool", "")),
        version=str(envelope.get("version", "")),
        exit_code=proc.returncode,
        error=Error(
            kind=str(raw_error.get("kind", "")),
            message=str(raw_error.get("message", "")),
        ),
    )


def hash(
    *paths: str | Path,
    algorithm: str = "sha256",
    stdin: str | bytes | None = None,
) -> Result:
    """``fcmd hash``：返回 ``data.items[].digest``，文件路径原样回传。"""
    argv: list[str | Path] = ["hash", *paths, "--algorithm", algorithm]
    return call(*argv, stdin=stdin)


def json_document(
    source: str | Path | None = None,
    *,
    compact: bool = False,
    check: bool = False,
    text: str | bytes | None = None,
) -> Result:
    """``fcmd json``：格式化 / 压缩 / 只校验；``text`` 走标准输入。"""
    argv: list[str | Path] = ["json"]
    if text is not None:
        argv.append("-")
    elif source is not None:
        argv.append(source)
    if compact:
        argv.append("--compact")
    if check:
        argv.append("--check")
    return call(*argv, stdin=text)


def wc(
    *paths: str | Path,
    lines: bool = False,
    words: bool = False,
    count_bytes: bool = False,
    stdin: str | bytes | None = None,
) -> Result:
    """``fcmd wc``：返回 ``data.items`` 与 ``data.total``。"""
    argv: list[str | Path] = ["wc", *paths]
    if lines:
        argv.append("--lines")
    if words:
        argv.append("--words")
    if count_bytes:
        argv.append("--bytes")
    return call(*argv, stdin=stdin)