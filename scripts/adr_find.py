"""按关键词检索 ADR，只回命中行，不整读 60+ 篇决策文档。

上下文成本控制：ADR 单篇动辄数百行，整读会把预算烧在无关内容上。先按关键词定位到
``文件:行号``，再只读那几行 / 只读「落地状态 / 交接」两节。

用法::

    make adr-find Q=快照
    uv run python scripts/adr_find.py --grep 快照
"""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ADR_DIR = ROOT / "docs" / "adr"
MAX_HITS = 80
MAX_LINE = 160


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="按关键词检索 ADR（只回命中行）")
    parser.add_argument("--grep", required=True, help="关键词（大小写不敏感）")
    args = parser.parse_args(argv)

    needle = args.grep.lower()
    files = [ADR_DIR / "README.md", *sorted(ADR_DIR.glob("[0-9][0-9][0-9][0-9]-*.md"))]
    hits = 0
    for path in files:
        if not path.is_file():
            continue
        for lineno, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            if needle not in line.lower():
                continue
            print(f"{path.relative_to(ROOT).as_posix()}:{lineno}: {line.strip()[:MAX_LINE]}")
            hits += 1
            if hits >= MAX_HITS:
                print(f"... 命中已达 {MAX_HITS} 条，请换更具体的关键词")
                return 0
    if hits == 0:
        print(f"adr-find: 未命中「{args.grep}」")
        return 0
    print(f"adr-find: {hits} 条命中；只读命中行或目标 ADR 的「落地状态 / 交接」两节")
    return 0


if __name__ == "__main__":
    sys.exit(main())
