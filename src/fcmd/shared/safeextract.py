"""归档解压的路径穿越防护。

``zipfile`` / ``tarfile`` 直接 ``extractall`` 会把成员名原样拼到目标目录：
带 ``..``、绝对路径或盘符的成员可写到目标目录之外（Zip Slip / Tar Slip），
tar 里的符号链接还会把后续写入引到任意位置。本模块提供统一的安全解压入口，
调用方只需传入已打开的归档对象。

约定
----
* 成员名中的绝对路径、盘符、``..`` 片段一律视为不安全，抛
  :class:`UnsafeArchiveError`，不静默跳过（避免「部分解压成功」的错觉）。
* tar 的符号链接 / 硬链接 / 设备节点 / FIFO 一律拒绝。
* 目标路径必须落在 ``destination`` 内（按 ``Path.resolve`` 比较，
  不依赖目标文件是否存在）。
"""

from __future__ import annotations

import re
import tarfile
import zipfile
from collections.abc import Iterable, Sequence
from pathlib import Path

__all__ = [
    "UnsafeArchiveError",
    "safe_extract_tar",
    "safe_extract_zip",
]


class UnsafeArchiveError(ValueError):
    """归档成员试图逃逸目标目录或类型不安全。"""


_WINDOWS_DRIVE = re.compile(r"^[A-Za-z]:")


def _normalized_parts(name: str) -> list[str]:
    return name.replace("\\", "/").split("/")


def _target_for(destination: Path, name: str) -> Path:
    """把成员名解析为目标路径；越界或绝对路径抛异常。"""
    cleaned = name.replace("\\", "/")
    if not cleaned.strip("/"):
        raise UnsafeArchiveError(f"归档成员名为空: {name!r}")
    if cleaned.startswith("/"):
        raise UnsafeArchiveError(f"归档成员使用绝对路径: {name!r}")
    if _WINDOWS_DRIVE.match(cleaned):
        raise UnsafeArchiveError(f"归档成员带盘符: {name!r}")
    if any(part == ".." for part in _normalized_parts(cleaned)):
        raise UnsafeArchiveError(f"归档成员包含上跳片段: {name!r}")

    base = destination.resolve()
    target = (base / cleaned).resolve()
    try:
        target.relative_to(base)
    except ValueError as exc:  # pragma: no cover - 由上面的 .. / 绝对路径检查兜底
        raise UnsafeArchiveError(f"归档成员逃逸目标目录: {name!r}") from exc
    return target


def _is_zip_symlink(info: zipfile.ZipInfo) -> bool:
    mode = (info.external_attr >> 16) & 0o170000
    return mode == 0o120000


def safe_extract_zip(
    archive: zipfile.ZipFile,
    destination: Path,
    members: Sequence[zipfile.ZipInfo] | None = None,
) -> list[zipfile.ZipInfo]:
    """把 zip 成员安全解压到 ``destination``，返回实际解压的成员列表。"""
    destination = Path(destination)
    selected = list(archive.infolist() if members is None else members)
    validated: list[zipfile.ZipInfo] = []
    for info in selected:
        if _is_zip_symlink(info):
            raise UnsafeArchiveError(f"拒绝解压 zip 符号链接: {info.filename!r}")
        _target_for(destination, info.filename)
        validated.append(info)
    destination.mkdir(parents=True, exist_ok=True)
    for info in validated:
        archive.extract(info, destination)
    return validated


def _tar_member_is_plain(member: tarfile.TarInfo) -> bool:
    return member.isdir() or member.isfile()


def safe_extract_tar(
    archive: tarfile.TarFile,
    destination: Path,
    members: Iterable[tarfile.TarInfo] | None = None,
) -> list[tarfile.TarInfo]:
    """把 tar 成员安全解压到 ``destination``，返回实际解压的成员列表。

    Python 3.12+ 的 ``filter="data"`` 会再做一层校验；低版本没有该参数，
    因此这里先自行校验成员，再按版本选择解压方式。
    """
    destination = Path(destination)
    selected = list(archive.getmembers() if members is None else members)
    validated: list[tarfile.TarInfo] = []
    for member in selected:
        if not _tar_member_is_plain(member):
            raise UnsafeArchiveError(f"拒绝解压非普通文件成员: {member.name!r}")
        _target_for(destination, member.name)
        validated.append(member)
    destination.mkdir(parents=True, exist_ok=True)
    try:
        archive.extractall(path=destination, members=validated, filter="data")
    except TypeError:  # Python < 3.12 不支持 filter 参数
        for member in validated:
            archive.extract(member, path=destination)
    return validated
