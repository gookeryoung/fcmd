"""``fcmd.shared.safeextract`` 的路径穿越防护测试。"""

from __future__ import annotations

import io
import tarfile
import zipfile
from pathlib import Path

import pytest

from fcmd.shared.safeextract import UnsafeArchiveError, safe_extract_tar, safe_extract_zip


def _zip_with(members: list[tuple[str, bytes]]) -> zipfile.ZipFile:
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w") as archive:
        for name, data in members:
            archive.writestr(name, data)
    buffer.seek(0)
    return zipfile.ZipFile(buffer)


def _tar_with(members: list[tuple[str, bytes]]) -> tarfile.TarFile:
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w") as archive:
        for name, data in members:
            info = tarfile.TarInfo(name)
            info.size = len(data)
            archive.addfile(info, io.BytesIO(data))
    buffer.seek(0)
    return tarfile.open(fileobj=buffer, mode="r")


class TestSafeExtractZip:
    def test_extracts_normal_members(self, tmp_path: Path) -> None:
        with _zip_with([("dir/a.txt", b"a"), ("b.txt", b"b")]) as archive:
            extracted = safe_extract_zip(archive, tmp_path)
        assert len(extracted) == 2
        assert (tmp_path / "dir" / "a.txt").read_bytes() == b"a"
        assert (tmp_path / "b.txt").read_bytes() == b"b"

    def test_rejects_parent_traversal(self, tmp_path: Path) -> None:
        with _zip_with([("../evil.txt", b"x")]) as archive, pytest.raises(UnsafeArchiveError, match="上跳片段"):
            safe_extract_zip(archive, tmp_path)
        assert not (tmp_path.parent / "evil.txt").exists()

    def test_rejects_absolute_path(self, tmp_path: Path) -> None:
        with _zip_with([("/tmp/evil.txt", b"x")]) as archive, pytest.raises(UnsafeArchiveError, match="绝对路径"):
            safe_extract_zip(archive, tmp_path)

    def test_rejects_symlink_member(self, tmp_path: Path) -> None:
        buffer = io.BytesIO()
        with zipfile.ZipFile(buffer, "w") as archive:
            info = zipfile.ZipInfo("link")
            info.external_attr = 0o120777 << 16
            archive.writestr(info, "/etc/passwd")
        buffer.seek(0)
        with zipfile.ZipFile(buffer) as archive, pytest.raises(UnsafeArchiveError, match="符号链接"):
            safe_extract_zip(archive, tmp_path)


class TestSafeExtractTar:
    def test_extracts_normal_members(self, tmp_path: Path) -> None:
        with _tar_with([("dir/a.txt", b"a"), ("b.txt", b"b")]) as archive:
            extracted = safe_extract_tar(archive, tmp_path)
        assert len(extracted) == 2
        assert (tmp_path / "dir" / "a.txt").read_bytes() == b"a"
        assert (tmp_path / "b.txt").read_bytes() == b"b"

    def test_rejects_parent_traversal(self, tmp_path: Path) -> None:
        with _tar_with([("../evil.txt", b"x")]) as archive, pytest.raises(UnsafeArchiveError, match="上跳片段"):
            safe_extract_tar(archive, tmp_path)
        assert not (tmp_path.parent / "evil.txt").exists()

    def test_rejects_symlink_member(self, tmp_path: Path) -> None:
        buffer = io.BytesIO()
        with tarfile.open(fileobj=buffer, mode="w") as archive:
            info = tarfile.TarInfo("link")
            info.type = tarfile.SYMTYPE
            info.linkname = "/etc/passwd"
            archive.addfile(info)
        buffer.seek(0)
        with tarfile.open(fileobj=buffer, mode="r") as archive, pytest.raises(UnsafeArchiveError, match="非普通文件"):
            safe_extract_tar(archive, tmp_path)
