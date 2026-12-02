"""fcmd.tools / fcmd.apps 工具发现与注册表查询。

``fcmd.tools`` 与 ``fcmd.apps`` 两个包下每个非 ``main`` / 非 ``_`` 前缀的
模块即一个工具，模块名即工具名。模块内可选定义
``__tool_aliases__: list[str]`` 声明别名。

首次调用 :func:`ensure_tools_discovered` 时用 ``pkgutil.iter_modules``
扫描并导入所有工具模块，注册进 ``_TOOL_REGISTRY``。``import fcmd``
冷启动不受影响（本模块顶层不执行扫描）。

本模块是工具发现状态的唯一定义处；``main.py`` 与 ``_builtins/`` 下
各内建命令均从此处查询，测试应 patch 本命名空间。

``fcmd <tool>`` 的快路径 :func:`resolve_tool_fast` 也在本模块：按生成清单
（:mod:`fcmd.cli._manifest`）只加载目标工具；清单未命中 / 过期时返回
``None``，由调用方回退 :func:`ensure_tools_discovered`。
"""

from __future__ import annotations

import contextlib
import importlib
import importlib.util
import os
import sys
from collections.abc import Mapping
from types import ModuleType
from typing import TYPE_CHECKING

from fcmd._lazyload import timed_import
from fcmd._lazylog import LazyLogger
from fcmd.cli import _ospath

if TYPE_CHECKING:
    from fcmd.cli._manifest import ToolEntry
    from fcmd.core.toolkit import ToolSpec

logger = LazyLogger(__name__)

__all__ = [
    "aliases_for",
    "ensure_tools_discovered",
    "import_all_tool_modules",
    "import_tool_module",
    "install_fake_registry",
    "list_tool_rows",
    "load_tool_subs",
    "reset_discovery_state",
    "resolve_tool",
    "resolve_tool_fast",
    "tool_description",
    "tool_names",
]

# 工具别名 → 规范名（由 ensure_tools_discovered 懒填充）
_TOOL_ALIASES: dict[str, str] = {}

# 规范工具名 → 模块路径（由 ensure_tools_discovered 懒填充）
_TOOL_MODULES: dict[str, str] = {}

# 发现标志：True 表示已扫描过工具根包（fcmd.tools / fcmd.apps）
_TOOLS_DISCOVERED = False


def install_fake_registry(
    modules: Mapping[str, str],
    *,
    aliases: Mapping[str, str] | None = None,
    tools: Mapping[str, Mapping[str | None, ToolSpec]] | None = None,
) -> None:
    """测试接缝：整体替换工具发现状态（模块映射 / 别名 / 可选注册表）。

    发现实现是 CLI 的内部细节；测试若直接 patch ``_TOOL_MODULES`` /
    ``_TOOL_ALIASES`` / ``_TOOL_REGISTRY``，重构时会成片失败。本函数把
    「安装一份假发现结果」收敛成一个公共入口，后续测试通过它注入。

    Parameters
    ----------
    modules:
        规范工具名 → 模块路径。
    aliases:
        别名 → 规范名；省略时每个工具名映射到自身。
    tools:
        可选的 ``_TOOL_REGISTRY`` 替换内容（``{tool: {subcommand: ToolSpec}}``）；
        省略时只替换模块/别名，保留已注册的工具。
    """
    global _TOOLS_DISCOVERED  # noqa: PLW0603 - 测试接缝需要写发现标志
    _TOOL_MODULES.clear()
    _TOOL_MODULES.update(modules)
    _TOOL_ALIASES.clear()
    _TOOL_ALIASES.update(aliases or {name: name for name in modules})
    if tools is not None:
        from fcmd.core.toolkit import _TOOL_REGISTRY

        _TOOL_REGISTRY.clear()
        _TOOL_REGISTRY.update({name: dict(subs) for name, subs in tools.items()})
    _TOOLS_DISCOVERED = True


def reset_discovery_state() -> None:
    """清空发现状态（测试用；生产路径不应调用）。"""
    global _TOOLS_DISCOVERED  # noqa: PLW0603 - 测试接缝需要写发现标志
    _TOOL_MODULES.clear()
    _TOOL_ALIASES.clear()
    _TOOLS_DISCOVERED = False


def _alias_running_main_module() -> None:
    """把 fspack / ``python -m`` 以 ``__main__`` 执行的工具模块别名回真实模块名。

    发现阶段会导入同包的其他模块，它们可能 ``from fcmd.apps.llm import llmenv``
    等反向导入当前入口；如果不先把 ``__main__`` 映射到真实模块名，入口会被重新
    执行并重复注册（llmenv / llmmodel / llmserve 的 fspack exe 即因此崩溃）。
    """
    main_mod = sys.modules.get("__main__")
    main_file = getattr(main_mod, "__file__", None)
    if main_mod is None or not main_file:
        return
    root = _ospath.dirname(_ospath.dirname(_ospath.abspath(__file__)))
    try:
        relative = os.path.relpath(_ospath.abspath(main_file), root)
    except (OSError, ValueError):
        return
    if relative.startswith(".."):
        return
    stem, _suffix = _ospath.splitext(relative)
    parts = stem.replace(os.sep, "/").split("/")
    if parts and parts[-1] == "__init__":
        parts.pop()
    if not parts:
        return
    module_path = ".".join(["fcmd", *parts])
    if module_path in sys.modules:
        return
    try:
        spec = importlib.util.find_spec(module_path)
    except (ImportError, AttributeError, ValueError):
        return
    if spec is not None and spec.origin and _same_file(main_file, spec.origin):
        sys.modules[module_path] = main_mod


def ensure_tools_discovered() -> None:
    """首次调用时扫描工具根包，发现工具模块并填充注册表。

    根包为 ``fcmd.tools``（业务工具）与 ``fcmd.apps``（独立桌面应用）。
    ``fcmd.tools`` 扫描顶层模块与领域子包（``fcmd.tools.<域>.<工具>``，
    如 ``fcmd.tools.media.screenshot``）；``fcmd.apps`` 下每个子包即一个
    独立应用（如 ``fcmd.apps.cmder``）。应用包默认逐公开模块注册（模块名即
    工具名，如 ``fcmd.apps.reshack`` 暴露 ``reshack`` / ``reshackw``）；
    声明 ``__tool_name__`` 时整包注册为单个工具（如 ``cmder`` 包对外命令
    ``cmderw``）。调用方式 ``fcmd <工具名>`` 不受分组影响。
    领域子包内部不再嵌套子包。

    幂等：后续调用直接返回。用 ``setdefault`` 填充，不覆盖测试通过
    ``monkeypatch.setitem`` 注入的键。扫描时导入模块以读取
    ``__tool_aliases__`` 并触发 ``@fx.tool`` 注册。
    """
    global _TOOLS_DISCOVERED  # noqa: PLW0603
    if _TOOLS_DISCOVERED:
        return
    _TOOLS_DISCOVERED = True
    _alias_running_main_module()

    _scan_root("fcmd.tools")
    _scan_root("fcmd.apps")


def _scan_root(root: str) -> None:
    """扫描一个工具根包（``fcmd.tools`` / ``fcmd.apps``）的顶层模块与子包。

    ``fcmd.apps`` 下的子包按「一包一应用」处理：包声明 ``__tool_name__`` 时
    整包注册为单个工具（导入包门面触发 ``@fcmd.tool`` 注册）；未声明时逐个
    注册包内公开模块，模块名即工具名。``fcmd.tools`` 下的子包仍按领域子包
    逐个模块注册。
    """
    try:
        root_pkg = importlib.import_module(root)
    except ImportError as exc:
        logger.warning("工具根包 %s 不可用，已跳过: %s", root, exc)
        return
    for name, ispkg in _iter_modules(root_pkg):
        # 排除入口模块、私有模块/包（_builtins 等）
        if name.startswith("_") or name == "main":
            continue
        if ispkg:
            if root == "fcmd.apps":
                # 应用包：按 __tool_name__ 整包注册，或逐公开模块注册
                _register_app(f"{root}.{name}")
            else:
                # 领域子包：工具名取子包内模块名，模块路径带域前缀
                _discover_domain(root, name)
        else:
            _register_tool(f"{root}.{name}", name)


def _iter_modules(pkg: ModuleType) -> list[tuple[str, bool]]:
    """列出包内模块：``(名字, 是否子包)``。

    ``pkgutil`` 的导入链（``importlib.machinery`` / ``inspect`` / ``tokenize``
    等）在暖进程下约 2ms，而全量发现本身就要导入几十个工具模块；把它下沉到
    发现函数内部，让不触发发现的快路径（列表 / 单工具路由）完全不付这份成本。
    """
    import pkgutil

    path: list[str] = pkg.__path__  # type: ignore[attr-defined]
    return [(name, ispkg) for _finder, name, ispkg in pkgutil.iter_modules(path)]


def _register_app(module_path: str) -> None:
    """注册一个应用包。

    包级 ``__tool_name__`` 存在时整包视为单个工具（如 ``cmder`` → ``cmderw``）；
    否则逐公开模块注册，模块名即工具名（如 ``reshack`` 包暴露 ``reshack`` /
    ``reshackw``）。
    """
    try:
        pkg = importlib.import_module(module_path)
    except (ImportError, OSError) as exc:
        logger.warning("应用包 %s 导入失败，已跳过: %s", module_path, exc)
        return
    tool_name = getattr(pkg, "__tool_name__", None)
    if tool_name is not None:
        # 一包一应用的入口约定是 ``<包>.app``。显式导入它触发 ``@fcmd.tool``；
        # 包门面刻意保持惰性，否则 fspack 的 runpy 入口会把同一模块注册两次。
        entry = f"{module_path}.app"
        _seed_main_module_alias(entry)
        try:
            importlib.import_module(entry)
        except (ImportError, OSError):
            _register_tool(module_path, tool_name)
        else:
            _register_tool(entry, tool_name)
        return
    for name, ispkg in _iter_modules(pkg):
        if ispkg or name.startswith("_") or name == "main":
            continue
        _register_tool(f"{module_path}.{name}", name)


def _discover_domain(root: str, domain: str) -> None:
    """扫描根包下的单个领域子包，注册其中全部工具模块。

    子包导入失败（可选依赖缺失等）时静默跳过整个域，不影响其他工具。
    """
    try:
        domain_pkg = importlib.import_module(f"{root}.{domain}")
    except ImportError:
        return
    for name, ispkg in _iter_modules(domain_pkg):
        # 域内不允许嵌套子包，私有模块不算工具
        if ispkg or name.startswith("_"):
            continue
        _register_tool(f"{root}.{domain}.{name}", name)


def _register_tool(module_path: str, tool_name: str) -> None:
    """注册单个工具：填充模块映射并导入模块读取别名。

    导入失败时**保留**条目：``ImportError`` 表示可选 Python 包缺失，
    ``OSError`` 表示原生动态库缺失（如扩展模块加载失败），两类失败均不影响
    其余工具的发现，且保留条目以维持 ``tool_description`` /
    ``load_tool_subs`` 的友好报错。

    导入成功但未注册任何子命令的模块（如 ``envdev_core`` 等内部辅助模块）
    不算工具，从模块映射与别名表中移除，避免泄漏到工具列表。
    """
    _TOOL_MODULES.setdefault(tool_name, module_path)
    _TOOL_ALIASES.setdefault(tool_name, tool_name)
    _seed_main_module_alias(module_path)
    try:
        mod = importlib.import_module(module_path)
    except (ImportError, OSError) as exc:
        logger.warning("工具模块 %s 导入失败，已跳过: %s", module_path, exc)
        return
    # 懒导入避免 cli ↔ core 包级循环
    from fcmd.core.toolkit import _TOOL_REGISTRY

    if tool_name not in _TOOL_REGISTRY:
        # 模块已导入但无任何子命令：内部辅助模块，不算工具
        _TOOL_MODULES.pop(tool_name, None)
        if _TOOL_ALIASES.get(tool_name) == tool_name:
            _TOOL_ALIASES.pop(tool_name)
        return
    # 读取模块声明的别名
    aliases = getattr(mod, "__tool_aliases__", ())
    for alias in aliases:
        _TOOL_ALIASES.setdefault(alias, tool_name)


def _seed_main_module_alias(module_path: str) -> None:
    """独立入口场景下把 ``__main__`` 别名到真实模块名，防止二次导入。

    独立入口（fspack 包装器 ``runpy.run_module`` / ``python -m`` / 直接执行
    模块文件）以 ``__main__`` 身份执行工具模块：``@fx.tool`` 装饰器已在模块
    顶层执行并注册过子命令，但真实模块名不在 ``sys.modules`` 中。若发现阶段
    直接 ``import_module``，模块会被重新执行，装饰器再次注册同一子命令并抛出
    ``ValueError``。此处按 ``__file__`` 匹配后预置 ``sys.modules``，使后续
    导入命中缓存，注册表保持单一实例。
    """
    if module_path in sys.modules:
        return
    main_mod = sys.modules.get("__main__")
    if main_mod is None:
        return
    main_file = getattr(main_mod, "__file__", None)
    if not main_file:
        return
    try:
        spec = importlib.util.find_spec(module_path)
    except (ImportError, AttributeError, ValueError):
        return
    if spec is None or not spec.origin:
        return
    if _same_file(main_file, spec.origin):
        sys.modules[module_path] = main_mod


def _same_file(left: str, right: str) -> bool:
    """比较两个源码路径（``samefile`` 失败时回退规范化字符串）。"""
    try:
        return _ospath.samefile(left, right)
    except OSError:
        return os.path.normcase(_ospath.abspath(left)) == os.path.normcase(_ospath.abspath(right))


def resolve_tool(name: str) -> str | None:
    """解析工具名，返回规范名或 None。

    只做别名表精确匹配（``_TOOL_ALIASES`` 直接 lookup)：规范名与别名
    都在发现阶段显式登记，不做 ``tool`` / ``cmd`` 后缀推断，避免隐式
    补全把用户拼错的命令静默路由到别处。
    """
    return _TOOL_ALIASES.get(name)


def resolve_tool_fast(name: str) -> str | None:
    """按静态清单快速解析单个工具，命中时只加载该工具（返回规范名）。

    与 :func:`resolve_tool` 的区别：不触发 :func:`ensure_tools_discovered`
    的全量扫描与导入，而是读生成清单（:mod:`fcmd.cli._manifest`）后仅
    导入目标模块。

    以下情形返回 ``None``，由调用方回退 ``ensure_tools_discovered`` +
    :func:`resolve_tool`：

    - 清单缺失 / 版本或布局校验失败 / 名字未登记（含新工具未重新生成清单）
    - 目标模块导入失败或导入后未注册任何子命令
    """
    from fcmd.cli import _manifest

    entry = _manifest.lookup(name)
    if entry is None:
        return None
    resolved = _load_python_tool(entry)
    if resolved is None:
        return None
    for alias in _manifest.aliases_for(entry.name):
        _TOOL_ALIASES.setdefault(alias, entry.name)
    return resolved


def _load_python_tool(entry: ToolEntry) -> str | None:
    """清单快路径：只导入单个 Python 工具模块并校验注册结果。"""
    from fcmd.core.toolkit import _TOOL_REGISTRY

    _seed_main_module_alias(entry.target)
    try:
        importlib.import_module(entry.target)
    except (ImportError, OSError) as exc:
        logger.debug("清单快路径导入 %s 失败，回退全量发现: %s", entry.target, exc)
        _drop_module_specs(entry.target)
        return None
    if entry.name not in _TOOL_REGISTRY:
        # 模块已导入但未注册任何子命令（内部辅助模块），清单条目失效
        return None
    _TOOL_MODULES.setdefault(entry.name, entry.target)
    _TOOL_ALIASES.setdefault(entry.name, entry.name)
    return entry.name


def _drop_module_specs(module_path: str) -> None:
    """移除某模块已注册的子命令（清单快路径导入半途失败时清理状态）。

    模块导入在注册若干子命令后抛错时不会进入 ``sys.modules``，回退全量
    发现会重新执行模块并再次注册同一子命令；先清理可避免 ``ValueError``。
    """
    from fcmd.core.toolkit import _TOOL_REGISTRY

    for tool_name, subs in list(_TOOL_REGISTRY.items()):
        for subcommand, spec in list(subs.items()):
            if getattr(spec.func, "__module__", "") == module_path:
                del subs[subcommand]
        if not subs:
            _TOOL_REGISTRY.pop(tool_name, None)


def tool_names() -> list[str]:
    """返回全部规范工具名（排序去重）。"""
    return sorted(set(_TOOL_ALIASES.values()))


def list_tool_rows() -> list[tuple[str, list[str], str]] | None:
    """工具列表快路径：清单严格校验通过时返回 ``(规范名, 别名, 描述)``。

    列表只需要名字 / 别名 / 描述这三样静态元数据，生成清单时已固化，因此
    无需全量发现（省去导入全部工具模块及其第三方依赖）。清单缺失 / 版本
    不符 / 布局或内容指纹不一致时返回 ``None``，由调用方回退
    :func:`ensure_tools_discovered` + 全量发现。
    """
    from fcmd.cli import _manifest

    return _manifest.list_rows()


def aliases_for(canonical: str) -> list[str]:
    """获取工具的别名（不含规范名本身）。"""
    return sorted(a for a, t in _TOOL_ALIASES.items() if t == canonical and a != canonical)


def import_all_tool_modules() -> None:
    """触发全部工具模块导入（用于统计 / 补全数据收集）。

    单个模块导入失败（可选依赖缺失）时静默跳过，不影响其余模块。
    """
    for _tool_name, module_path in list(_TOOL_MODULES.items()):
        with contextlib.suppress(ImportError, OSError):
            importlib.import_module(module_path)


def import_tool_module(tool_name: str) -> Exception | None:
    """导入工具对应的模块，返回导入异常（未登记或成功时返回 None）。

    统一 ``tool_description`` / ``load_tool_subs`` / ``main._run_tool`` 的
    惰性导入逻辑：模块未登记时返回 None（无需导入），``ImportError``
    表示可选 Python 包缺失，``OSError`` 表示原生库加载失败。
    """
    module_path = _TOOL_MODULES.get(tool_name)
    if module_path is None:
        return None
    try:
        timed_import(module_path, f"tool:{tool_name}")
    except (ImportError, OSError) as exc:
        return exc
    return None


def tool_description(tool_name: str) -> str:
    """获取工具描述（从 _TOOL_REGISTRY 中已注册 ToolSpec 的 description/help）。"""
    from fcmd.core.toolkit import _TOOL_REGISTRY

    # 触发模块导入以注册工具
    if import_tool_module(tool_name) is not None:
        return ""

    if tool_name not in _TOOL_REGISTRY:
        return ""

    subs = _TOOL_REGISTRY[tool_name]
    for spec in subs.values():
        if spec.description:
            return spec.description
    for spec in subs.values():
        if not spec.hidden and spec.help:
            return spec.help
    return ""


def load_tool_subs(tool_name: str) -> dict[str | None, ToolSpec] | None:
    """加载工具模块并返回子命令字典，失败时打印错误并返回 None。"""
    from fcmd.console import print_error
    from fcmd.core.toolkit import _TOOL_REGISTRY

    error = import_tool_module(tool_name)
    if error is not None:
        print_error(
            f"加载工具 {tool_name!r} 失败: {error}",
            code="RUNTIME_ERROR",
            hint="检查该工具的依赖是否安装后重试",
        )
        return None

    if tool_name not in _TOOL_REGISTRY:
        print_error(
            f"工具 {tool_name!r} 未注册",
            code="UNKNOWN_TOOL",
            hint="运行 fcmd 查看可用工具列表",
        )
        return None
    return _TOOL_REGISTRY[tool_name]
