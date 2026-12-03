"""ADR 编号 / 命名 / 索引一致性校验（决策见 CONSTRAINTS H7 / H8）。

从 Makefile 内联一行 Python 抽出：preflight 需要在「已被 uv 启动」的进程里直接
调用（嵌套 ``uv run`` 在 Windows 上会争用 uv 缓存锁），同时让校验逻辑可读、可复用。
"""

from __future__ import annotations

import pathlib
import re
import sys

ADR_DIR = pathlib.Path("docs/adr")
FILENAME_RE = re.compile(r"\d{4}-[\w-]+\.md")


def main() -> int:
    if not ADR_DIR.is_dir():
        print(f"adr-check: 缺少目录 {ADR_DIR.as_posix()}")
        return 1
    files = [path for path in sorted(ADR_DIR.glob("*.md")) if path.name != "README.md"]
    names = [path.name for path in files]
    index = (ADR_DIR / "README.md").read_text(encoding="utf-8") if (ADR_DIR / "README.md").is_file() else ""
    duplicates = sorted({name[:4] for name in names if sum(other[:4] == name[:4] for other in names) > 1})
    problems = [f"{name}: 文件名应为 NNNN-<topic>.md" for name in names if not FILENAME_RE.fullmatch(name)]
    problems += [f"编号 {dup} 重复" for dup in duplicates]
    if files and not (ADR_DIR / "README.md").is_file():
        problems.append("docs/adr/README.md 缺失")
    problems += [f"{name}: 未登记到 docs/adr/README.md 索引" for name in names if name not in index]
    for problem in problems:
        print(f"adr-check: {problem}")
    if problems:
        return 1
    print(f"adr-check: 通过 ({len(files)} ADR)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
