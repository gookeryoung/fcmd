"""console script 与 `python -m fcmd` 的共同入口。"""

import sys

from ._fcmd import main as _main


def console_main() -> int:
    """把 Python 侧的 argv 原样交给 Rust，返回来的退出码就是进程退出码。"""
    return int(_main(sys.argv[1:]))


if __name__ == "__main__":
    raise SystemExit(console_main())