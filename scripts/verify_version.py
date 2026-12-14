#!/usr/bin/env python3
"""版本一致性校验：版本号只有一个源，落在 Cargo.toml 的 [workspace.package]。

这一条最容易悄悄漂：某个 crate 手写了 `version = "0.1.0"`，或者 pyproject 里
写死了版本，maturin 打出来的 wheel 就和二进制对不上。门禁只做一件事：
证明「所有落点都继承同一个源」。

用法：python3 scripts/verify_version.py
退出码：0 一致 / 1 不一致
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CRATES = ("crab-core", "crab-cli", "crab-py")

problems: list[str] = []


def workspace_version() -> str:
    text = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    block = re.search(r"(?ms)^\[workspace\.package\]\s*$(.*?)(?=^\[|\Z)", text)
    if not block:
        problems.append("Cargo.toml 缺少 [workspace.package]")
        return "unknown"
    match = re.search(r'(?m)^version\s*=\s*"([^"]+)"', block.group(1))
    if not match:
        problems.append("Cargo.toml 的 [workspace.package] 缺少 version")
        return "unknown"
    return match.group(1)


def main() -> int:
    version = workspace_version()
    print(f"ok   cargo workspace = {version}")

    for crate in CRATES:
        manifest = ROOT / "crates" / crate / "Cargo.toml"
        if not manifest.exists():
            problems.append(f"缺少 {manifest.relative_to(ROOT)}")
            continue
        text = manifest.read_text(encoding="utf-8")
        if not re.search(r"(?m)^version\.workspace\s*=\s*true$", text):
            problems.append(f"crates/{crate}/Cargo.toml 没有继承 version.workspace（禁止手写版本号）")
        else:
            print(f"ok   crates/{crate} 继承 workspace 版本")

    pyproject = (ROOT / "pyproject.toml").read_text(encoding="utf-8")
    if 'dynamic = ["version"]' not in pyproject:
        problems.append('pyproject.toml 的 [project] 必须写 dynamic = ["version"]')
    else:
        print("ok   pyproject 版本由 maturin 从 Cargo 读取")
    project = re.search(r"(?ms)^\[project\]\s*$(.*?)(?=^\[|\Z)", pyproject)
    if project and re.search(r"(?m)^version\s*=", project.group(1)):
        problems.append("pyproject.toml 的 [project] 写了静态 version，会和 Cargo 版本漂开")

    if problems:
        for problem in problems:
            print(f"[fail] {problem}")
        return 1

    print("版本一致。")
    return 0


if __name__ == "__main__":
    sys.exit(main())