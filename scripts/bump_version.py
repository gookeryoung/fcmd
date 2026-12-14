#!/usr/bin/env python3
"""升级版本号：只改 [workspace.package] 里的 version（唯一源）。

不改发布说明、不改 README 链接——那些是 `docs/releasing.md` 的人工步骤，
自动化只做「机械且确定」的那一段。

用法：python3 scripts/bump_version.py X.Y.Z [--dry-run] [--force]
退出码：0 成功 / 1 拒绝（版本重复或降级且未 --force）
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CARGO = ROOT / "Cargo.toml"
SEMVER = re.compile(r"^\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?$")


def current_version() -> str:
    text = CARGO.read_text(encoding="utf-8")
    block = re.search(r"(?ms)^\[workspace\.package\]\s*$(.*?)(?=^\[|\Z)", text)
    if not block:
        raise SystemExit("Cargo.toml 缺少 [workspace.package]")
    match = re.search(r'(?m)^version\s*=\s*"([^"]+)"', block.group(1))
    if not match:
        raise SystemExit("Cargo.toml 的 [workspace.package] 缺少 version")
    return match.group(1)


def replace_in_block(text: str, new_version: str) -> str:
    block = re.search(r"(?ms)^\[workspace\.package\]\s*$(.*?)(?=^\[|\Z)", text)
    assert block is not None
    updated = re.sub(
        r'(?m)^version\s*=\s*"[^"]+"',
        f'version = "{new_version}"',
        block.group(1),
        count=1,
    )
    return text[: block.start(1)] + updated + text[block.end(1) :]


def main() -> int:
    args = [arg for arg in sys.argv[1:] if not arg.startswith("--")]
    flags = {arg for arg in sys.argv[1:] if arg.startswith("--")}
    if len(args) != 1:
        print("用法: bump_version.py X.Y.Z [--dry-run] [--force]", file=sys.stderr)
        return 2

    new_version = args[0]
    if not SEMVER.match(new_version):
        print(f"[fail] 版本号不合法：{new_version}（要 x.y.z）", file=sys.stderr)
        return 2

    old_version = current_version()
    if new_version == old_version and "--force" not in flags:
        print(f"[fail] 版本已经是 {old_version}；确需重写加 --force", file=sys.stderr)
        return 1

    old_parts = [int(part) for part in old_version.split("-")[0].split(".")]
    new_parts = [int(part) for part in new_version.split("-")[0].split(".")]
    if new_parts < old_parts and "--force" not in flags:
        print(f"[fail] 禁止降级：{old_version} -> {new_version}（确需降级加 --force）", file=sys.stderr)
        return 1

    dry_run = "--dry-run" in flags
    print(f"{'[dry-run] ' if dry_run else ''}bump {old_version} -> {new_version}")
    if dry_run:
        return 0

    CARGO.write_text(replace_in_block(CARGO.read_text(encoding="utf-8"), new_version), encoding="utf-8")

    print("完成。下一步：补 docs/releases/v" + new_version + ".md，再按 docs/releasing.md 发版。")
    return 0


if __name__ == "__main__":
    sys.exit(main())