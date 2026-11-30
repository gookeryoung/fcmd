"""fspack 入口类型守卫：GUI 入口必须在 ``[tool.fspack.entry-app-types]`` 显式声明。

fspack 按入口脚本自身的 import 推断 CLI/GUI/WEB，本项目的 GUI 入口只 import
``fcmd.gui``（PySide6 在包内惰性导入），静态扫描会判成 CLI，Windows 产物因此用
console 子系统打包并常驻控制台窗口。这里扫描 ``[project.scripts]`` 指向的入口
模块，把「入口直接依赖 GUI 层却没声明 gui」变成红灯。
"""

from __future__ import annotations

import ast
from pathlib import Path
from typing import Any

from fcmd.infras import _toml as tomllib

_ROOT = Path(__file__).resolve().parents[1]
_SRC = _ROOT / "src"
_PYPROJECT = _ROOT / "pyproject.toml"

# 与 fspack 的判定表保持同口径：入口直接 import 这些顶层模块即视为 GUI。
_GUI_TOP_LEVEL = frozenset(
    {
        "tkinter",
        "PySide2",
        "PySide6",
        "PyQt5",
        "PyQt6",
        "matplotlib",
        "wx",
        "win32gui",
        "pygame",
        "webview",
        "pywebview",
    }
)


def _project() -> dict[str, Any]:
    return tomllib.loads(_PYPROJECT.read_text(encoding="utf-8"))


def _entry_file(module: str) -> Path | None:
    """把 ``[project.scripts]`` 的模块路径解析为源文件（无则返回 None）。"""
    base = _SRC.joinpath(*module.split("."))
    for candidate in (base.with_suffix(".py"), base / "__init__.py"):
        if candidate.is_file():
            return candidate
    return None


def _direct_gui_imports(path: Path) -> list[str]:
    """入口模块内声明的 import 中命中 GUI 判据的项。"""
    tree = ast.parse(path.read_text(encoding="utf-8"))
    names: set[str] = set()
    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            names.update(alias.name for alias in node.names)
        elif isinstance(node, ast.ImportFrom) and node.module and node.level == 0:
            names.add(node.module)
    return sorted(
        name
        for name in names
        if name == "fcmd.gui" or name.startswith("fcmd.gui.") or name.split(".", 1)[0] in _GUI_TOP_LEVEL
    )


def test_gui_entries_declare_entry_app_types() -> None:
    """入口直接依赖 ``fcmd.gui`` / GUI 框架时必须声明 ``gui``，否则打包带控制台。"""
    scripts = _project()["project"]["scripts"]
    declared = _project().get("tool", {}).get("fspack", {}).get("entry-app-types", {})

    missing: dict[str, list[str]] = {}
    for name, spec in scripts.items():
        path = _entry_file(spec.split(":", 1)[0])
        if path is None:
            continue
        gui_imports = _direct_gui_imports(path)
        if gui_imports and declared.get(name) != "gui":
            missing[name] = gui_imports

    assert not missing, (
        f"这些入口直接依赖 GUI 层但未在 [tool.fspack.entry-app-types] 声明 gui，打包产物会带控制台窗口：{missing}"
    )


def test_entry_app_types_reference_declared_scripts() -> None:
    """``entry-app-types`` 的键必须是已声明的入口，值只能是 cli/gui/web。"""
    project = _project()
    scripts = project["project"]["scripts"]
    declared = project.get("tool", {}).get("fspack", {}).get("entry-app-types", {})

    unknown = sorted(set(declared) - set(scripts))
    assert not unknown, f"entry-app-types 指向未声明的入口：{unknown}"

    invalid = sorted(entry for entry, app_type in declared.items() if app_type not in {"cli", "gui", "web"})
    assert not invalid, f"entry-app-types 的值必须是 cli/gui/web：{invalid}"
