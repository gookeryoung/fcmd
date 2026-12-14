"""crab：Rust 实现、经 PyO3 暴露的命令行工具集。

用法（脚本里）::

    from crab import main
    raise SystemExit(main(["doctor", "--json"]))

命令行入口由 `crab` console script 提供，等价于 `python -m crab`。
"""

from ._crab import __version__, main

__all__ = ["__version__", "main"]