"""``os.path`` 的薄封装：CLI 快路径避开 ``pathlib`` 导入（ADR 0060 D6）。

Windows + Python 3.14 上 ``import pathlib`` 约 14ms（连带 ``fnmatch`` / ``glob`` /
``re`` / ``shutil``），而工具清单读取与工具发现只用得到字符串路径拼接、
``os.scandir`` 与 ``samefile``。本模块把用到的 ``os.path`` 函数集中成别名，
``PTH`` 规则只在定义处按行忽略，业务模块里不再散落 ``noqa``。
"""

from __future__ import annotations

import os

#: 目录名（``os.path.dirname``）。
dirname = os.path.dirname
#: 绝对路径（``os.path.abspath``）。
abspath = os.path.abspath
#: 路径拼接（``os.path.join``）。
join = os.path.join
#: 是否目录（``os.path.isdir``）。
isdir = os.path.isdir
#: 拆分扩展名（``os.path.splitext``）。
splitext = os.path.splitext
#: 是否同一文件（``os.path.samefile``）。
samefile = os.path.samefile


def read_bytes(path: str) -> bytes:
    """读整个文件为字节（``Path.read_bytes`` 的字符串路径版）。"""
    with open(path, "rb") as stream:  # noqa: PTH123
        return stream.read()


def write_text(path: str, text: str) -> None:
    """以 UTF-8 + ``\\n`` 换行写文本（生成文件的固定口径）。"""
    with open(path, "w", encoding="utf-8", newline="\n") as stream:  # noqa: PTH123
        stream.write(text)


__all__ = [
    "abspath",
    "dirname",
    "isdir",
    "join",
    "read_bytes",
    "samefile",
    "splitext",
    "write_text",
]
