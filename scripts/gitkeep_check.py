"""占位目录校验：空目录必须有 ``.gitkeep``（否则打包 / 克隆后会丢目录）。

从 Makefile 内联一行 Python 抽出：preflight 需要在「已被 uv 启动」的进程里直接
调用（嵌套 ``uv run`` 在 Windows 上会争用 uv 缓存锁），同时让校验逻辑可读、可复用。
"""

from __future__ import annotations

import pathlib
import sys

WATCH_DIRS = ("docs/adr", "docs/requirements", "docs/_static")


def main() -> int:
    missing = [path for path in WATCH_DIRS if pathlib.Path(path).is_dir() and not any(pathlib.Path(path).iterdir())]
    for path in missing:
        print(f"gitkeep-check: 空目录缺少 .gitkeep -> {path}")
    if missing:
        return 1
    print("gitkeep-check: 通过")
    return 0


if __name__ == "__main__":
    sys.exit(main())
