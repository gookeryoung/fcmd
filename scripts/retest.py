"""只重跑上一轮失败的测试（``pytest --lf``），空缓存时显式回退全量。

为什么要有它
------------
``.pytest_cache/v/cache/lastfailed`` 为空时，``pytest --lf`` **不会报错，而是静默跑全量**：
调用方以为在跑 3 个用例，实际付了整轮全量的时间。本脚本先判空再决定，并打印真实动作：

- lastfailed 有条目 -> ``pytest --lf``（只跑失败项）；
- lastfailed 缺失 / 为空 -> 打印提示并显式跑 ``-m "not slow"`` 全量；
- ``--`` 之后的参数原样透传给 pytest（如 ``--tb=long`` / ``-x``）。

并发数取自 Makefile 导出的 ``PYTEST_JOBS``（缺省 8）。

用法::

    make retest
    make retest PYTEST_EXTRA="--tb=long -x"
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LASTFAILED = ROOT / ".pytest_cache" / "v" / "cache" / "lastfailed"
MAX_LIST = 20


def _failed_nodes() -> list[str]:
    """lastfailed 里的失败节点（缺失 / 损坏都算空）。"""
    try:
        data = json.loads(LASTFAILED.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return []
    if not isinstance(data, dict):
        return []
    return [str(node) for node, failed in data.items() if failed]


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="只重跑上一轮失败（空缓存时显式回退全量）")
    parser.add_argument("extra", nargs="*", help="透传给 pytest 的其余参数")
    args, extra = parser.parse_known_args(argv)
    extra = [*args.extra, *extra]

    jobs = os.environ.get("PYTEST_JOBS", "8")
    failed = _failed_nodes()

    if failed:
        print(f"[retest] lastfailed 有 {len(failed)} 个失败用例，只重跑这些:", flush=True)
        for node in failed[:MAX_LIST]:
            print(f"  - {node}", flush=True)
        if len(failed) > MAX_LIST:
            print(f"  ... 其余 {len(failed) - MAX_LIST} 个", flush=True)
        cmd = [sys.executable, "-m", "pytest", "--lf", "-n", jobs, *extra]
    else:
        print(
            "[retest] lastfailed 为空（没有失败记录或缓存已清）；`--lf` 在这里会静默跑全量，"
            "改为显式跑全量 -m 'not slow'。",
            flush=True,
        )
        cmd = [sys.executable, "-m", "pytest", "-m", "not slow", "-n", jobs, *extra]

    print(f"[retest] running: {' '.join(cmd)}", flush=True)
    return subprocess.call(cmd, cwd=ROOT)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
