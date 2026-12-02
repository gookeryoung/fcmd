"""惰性模块代理：首次属性访问时才导入目标模块（ADR 0060 D8）。

``wslman`` 连带 ``core.toolkit`` / ``core.dag``（约 40ms），``wslmanw`` 连带
``fcmd.gui.settings`` 与 ``infras.download``（约 14ms）。窗口构造只用到其中
十几个符号，导入推迟到真正调用时，首屏少付这两笔。测试用
``monkeypatch.setattr(_wslmanw_qt.cli, ...)`` 时同样触发导入，语义不变。

单独成模块是为了让 :mod:`fcmd.apps.wslman._wslmanw_qt` 与
:mod:`fcmd.apps.wslman.qt._compat` 共用同一份实现，而不引入导入环。
"""

from __future__ import annotations

from importlib import import_module
from typing import Any

__all__ = ["LazyModule"]


class LazyModule:
    """把模块导入推迟到第一次属性访问（读写都会先解析目标模块）。"""

    __slots__ = ("_module", "_name")

    def __init__(self, name: str) -> None:
        object.__setattr__(self, "_name", name)
        object.__setattr__(self, "_module", None)

    def _target(self) -> Any:
        module = object.__getattribute__(self, "_module")
        if module is None:
            module = import_module(object.__getattribute__(self, "_name"))
            object.__setattr__(self, "_module", module)
        return module

    def __getattr__(self, attribute: str) -> Any:
        return getattr(self._target(), attribute)

    def __setattr__(self, attribute: str, value: Any) -> None:
        setattr(self._target(), attribute, value)

    def __repr__(self) -> str:
        return f"<lazy {object.__getattribute__(self, '_name')}>"
