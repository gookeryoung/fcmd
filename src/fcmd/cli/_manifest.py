"""静态工具清单读取（快路径的清单校验与查询）。

``fcmd <tool>`` 的默认路径需要全量发现（扫描 + 导入 ``fcmd.tools`` 下全部
工具模块），单个工具调用为此付出约 150ms 固定成本。本模块读取生成文件
:mod:`fcmd.cli._manifest_data`（工具名 → 模块路径；帮助文本另存
:mod:`fcmd.cli._manifest_help`，列表页快照另存 ``_manifest_list.txt``），配合
:func:`fcmd.cli._discovery.resolve_tool_fast` 只导入目标工具，把
``fcmd <tool>`` 的启动成本压到「解释器 + 单个模块」。

清单是生成文件，新增 / 删除 / 改名工具后须重新生成:：

    uv run python -m fcmd.cli._manifest_data

任何异常（清单缺失、``SCHEMA`` 不匹配、目录布局与清单不一致、内容指纹
不符）都返回 ``None``，由调用方回退全量发现——清单只影响速度，不影响语义。
:func:`tool_layout` 用「``fcmd/tools`` 与 ``fcmd/apps`` 下的候选模块文件集合」
做布局指纹：布局一致说明没有新增 / 删除工具模块，清单条目仍指向有效模块。

列表路径额外要求 :func:`tool_digest`（工具源码内容指纹）与生成期一致：
描述与别名都写在这些文件里，只校验布局会列出过期文案。

``fcmd <tool> --help`` 同理：生成期把每个工具的顶层帮助文本按「非终端、
80 列宽」渲染后固化进清单，运行期 :func:`help_text` 命中即原样输出，省去
导入工具模块、argparse 与 rich 的固定成本；终端交互（需要颜色）、宽度或
解释器/平台与生成期不一致时一律回退真实渲染路径。
"""

from __future__ import annotations

import os
import sys
from collections.abc import Sequence
from typing import Any, NamedTuple

from fcmd._lazylog import LazyLogger
from fcmd.cli import _ospath

__all__ = [
    "HELP_WIDTH",
    "SCHEMA",
    "ToolEntry",
    "aliases_for",
    "clear_cache",
    "help_text",
    "list_rows",
    "load",
    "load_strict",
    "lookup",
    "tool_digest",
    "tool_layout",
]

logger = LazyLogger(__name__)

# fcmd 包目录（``src/fcmd``）：清单新鲜度校验直接扫描真实文件系统，
# 不走 importlib.resources（其导入链约 11ms，快路径不应承担）。
# 用 ``os.path`` 而非 ``pathlib``：``pathlib`` 的导入链（``fnmatch`` / ``re`` /
# ``io`` 等）在暖进程下约 14ms，而快路径只需要一个绝对路径字符串。
_PACKAGE_ROOT = _ospath.dirname(_ospath.dirname(_ospath.abspath(__file__)))

# 清单格式版本：与 ``_manifest_data.SCHEMA`` 不一致时视为过期。
# 3：工具清单只覆盖 Python 模块，移除重名集合与 TOML 文件指纹。
# 4：新增工具数与子命令总数（``fcmd env`` 据此免去全量发现）。
# 5：新增工具级 ``--help`` 固化文本及其生成环境（解释器 / 平台 / 宽度）。
SCHEMA = 5

#: 固化帮助文本的渲染宽度（rich 在非终端下的默认宽度）
HELP_WIDTH = 80

#: 列表快照文件名（与 ``_manifest_data.py`` 同目录，由 ``regenerate`` 写盘）
LIST_SNAPSHOT_NAME = "_manifest_list.txt"

#: 工具级帮助快照模块名（与列表数据分开，避免列表路径导入 50KB 帮助文本）
HELP_DATA_NAME = "_manifest_help.py"

_list_loaded = False
_list_cache: str | None = None

#: 生成快照期间置位：此时 ``list_snapshot`` 必须返回 ``None``，否则
#: :func:`regenerate` 会把旧快照原样抄回去，永远不更新。
_list_rendering = False


class ToolEntry(NamedTuple):
    """清单中的单条工具记录（``target`` 为工具模块路径）。"""

    name: str
    kind: str
    target: str


class _Manifest(NamedTuple):
    """校验通过的清单快照。"""

    tools: dict[str, ToolEntry]
    aliases: dict[str, str]
    descriptions: dict[str, str]
    digest: str
    tool_count: int
    subcommand_total: int


_loaded = False
_cache: _Manifest | None = None

_strict_loaded = False
_strict_cache: _Manifest | None = None


class _HelpPayload(NamedTuple):
    """固化帮助文本及其生成环境（``_manifest_help`` 中 HELP/PY_VERSION/... 的快照）。"""

    width: int
    python: tuple[int, int]
    platform: str
    texts: dict[str, str]


_help_loaded = False
_help_cache: _HelpPayload | None = None

# 目录扫描结果缓存（包根 → 文件列表）。严格校验的布局与内容指纹需要同一份
# 列表，扫描一次即可；``clear_cache`` 或包根变化（测试替换 ``_PACKAGE_ROOT``）
# 时失效。Windows 上 123 个候选文件的 ``iterdir`` + ``is_dir`` 约 6.8ms，
# 这份缓存让严格校验不必走两遍。
_scan_cache: tuple[str, list[tuple[str, str]]] | None = None


def _collect_candidates(root_name: str, scan_root: str) -> list[tuple[str, str]]:
    """收集单个工具根包下的候选模块（顶层 + 一层子包，跳过私有与 ``main``）。

    用 ``os.scandir`` 直接消费目录项：``DirEntry.is_dir`` 复用目录遍历时已拿到
    的类型信息，避免 ``Path.is_dir`` 再发一次 ``stat``。
    """
    files: list[tuple[str, str]] = []
    with os.scandir(scan_root) as scanner:
        entries = sorted(scanner, key=lambda item: item.name)
    for entry in entries:
        name = entry.name
        if name.startswith("_"):
            continue
        if name.endswith(".py"):
            if name != "main.py":
                files.append((f"{root_name}/{name}", entry.path))
            continue
        if not entry.is_dir():
            continue
        with os.scandir(entry.path) as scanner:
            subs = sorted(scanner, key=lambda item: item.name)
        for sub in subs:
            if sub.name.startswith("_") or not sub.name.endswith(".py"):
                continue
            files.append((f"{root_name}/{name}/{sub.name}", sub.path))
    return files


def _source_files() -> list[tuple[str, str]] | None:
    """返回影响工具元数据的文件（相对 fcmd 包的路径 + 绝对路径）。

    覆盖范围与 :func:`tool_layout` 的扫描规则一致（``tools`` / ``apps`` 两个
    工具根下的候选模块）。``tools`` 目录读取失败返回 ``None``（按清单不可用
    处理）；``apps`` 目录缺失时跳过。

    结果按包根缓存：严格校验要拿同一份列表做布局与内容指纹两件事。缓存只在
    :func:`clear_cache` 或 ``_PACKAGE_ROOT`` 变化时失效（进程内清单本就只校验
    一次，语义不变）。
    """
    global _scan_cache  # noqa: PLW0603 - 扫描缓存为模块级单例
    root = _PACKAGE_ROOT
    cached = _scan_cache
    if cached is not None and cached[0] == root:
        return cached[1]
    tools_root = _ospath.join(root, "tools")
    files: list[tuple[str, str]] = []
    try:
        if not _ospath.isdir(tools_root):
            return None
        for root_name in ("tools", "apps"):
            scan_root = _ospath.join(root, root_name)
            if _ospath.isdir(scan_root):
                files.extend(_collect_candidates(root_name, scan_root))
    except OSError as exc:
        logger.debug("工具源码目录读取失败，清单不可用: %s", exc)
        return None
    _scan_cache = (root, files)
    return files


def tool_layout() -> frozenset[str] | None:
    """返回工具根包下候选工具模块的相对路径集合（清单布局指纹）。

    规则与 :func:`fcmd.cli._discovery.ensure_tools_discovered` 的扫描一致：
    ``tools`` / ``apps`` 顶层 ``*.py``（排除 ``_`` 前缀与 ``main.py``）；
    子包再列一层 ``*.py``（排除 ``_`` 前缀）。目录读取失败返回 ``None``
    （按清单不可用处理）。
    """
    files = _source_files()
    if files is None:
        return None
    return frozenset(rel for rel, _ in files if rel.startswith(("tools/", "apps/")))


def tool_digest() -> str | None:
    """返回工具源码与内置声明的内容指纹（列表快路径的新鲜度校验）。

    逐文件读入 ``blake2b``，任一工具模块的内容变化都会改变指纹。读取失败
    返回 ``None``（按清单不可用处理）。
    """
    files = _source_files()
    if files is None:
        return None
    import hashlib

    digest = hashlib.blake2b(digest_size=16)
    try:
        for rel, path in files:
            # 行尾差异不参与指纹：Windows 工作区里被工具写成 CRLF 的文件与仓库中的
            # LF 内容应得到同一 digest，否则清单在不同平台上会互相判为过期。
            # 仓库里绝大多数文件是 LF，先 in 探测再替换，省掉全量拷贝。
            data = _ospath.read_bytes(path)
            if b"\r\n" in data:
                data = data.replace(b"\r\n", b"\n")
            digest.update(rel.encode("utf-8"))
            digest.update(b"\0")
            digest.update(len(data).to_bytes(8, "big"))
            digest.update(data)
    except OSError as exc:
        logger.debug("工具源码读取失败，清单严格校验不可用: %s", exc)
        return None
    return digest.hexdigest()


def load() -> _Manifest | None:
    """加载并校验清单；不可用时返回 ``None``（调用方回退全量发现）。

    只校验版本与目录布局（``fcmd <tool>`` 快路径只需模块路径，代价最低）。
    结果进程内缓存（含 ``None``，避免反复尝试损坏的清单）。
    """
    global _loaded, _cache  # noqa: PLW0603 - 清单缓存为模块级单例
    if not _loaded:
        _loaded = True
        _cache = _build()
    return _cache


def load_strict() -> _Manifest | None:
    """在 :func:`load` 基础上追加内容指纹校验（列表快路径用）。

    工具描述来自模块源码，布局不变而内容变化（改文案、改别名）时清单会
    过期，必须回退全量发现。结果同样进程内缓存。
    """
    global _strict_loaded, _strict_cache  # noqa: PLW0603 - 严格缓存为模块级单例
    if not _strict_loaded:
        _strict_loaded = True
        manifest = load()
        if manifest is not None:
            digest = tool_digest()
            if digest is None or digest != manifest.digest:
                logger.debug("工具清单内容指纹不一致（已过期），回退全量发现")
            else:
                _strict_cache = manifest
    return _strict_cache


def help_text(name: str, argv: Sequence[str]) -> str | None:
    """返回 ``fcmd <tool> --help`` 的固化输出；不可用时返回 ``None``。

    只覆盖「参数恰为 ``-h`` / ``--help``、输出重定向到非终端、宽度 80、
    解释器与平台均与生成期一致、清单严格校验通过」的情形：此时 rich 会
    剥离样式并使用固定宽度，渲染结果与生成期逐字相同。终端交互（需要
    颜色）、子命令帮助、宽度 / 版本 / 平台不一致时返回 ``None``，调用方
    回退真实渲染路径，保证输出始终与实跑一致。

    清单的内容指纹校验（:func:`load_strict`）同样适用：工具源码改动后
    帮助文案可能过期，必须回退。
    """
    if list(argv) not in (["-h"], ["--help"]):
        return None
    if sys.stdout.isatty():
        return None
    payload = _help_data()
    if payload is None or not _help_available(payload):
        return None
    manifest = load_strict()
    if manifest is None:
        return None
    entry = manifest.tools.get(manifest.aliases.get(name, name))
    if entry is None or entry.kind != "python":
        return None
    return payload.texts.get(entry.name)


def _help_available(payload: _HelpPayload | None) -> bool:
    """固化帮助是否适用于当前输出环境（宽度 / 解释器 / 平台均与生成期一致）。"""
    if payload is None:
        return False
    if payload.width != _console_width():
        return False
    if payload.platform != sys.platform:
        return False
    # 生成期解释器版本 <= 当前版本即可：argparse 的帮助排版在 3.10–3.14 间一致，
    # 而「必须相等」会让升级解释器后所有快路径静默失效（见 ADR 0060 D4）。
    return payload.python <= sys.version_info[:2]


def _help_data() -> _HelpPayload | None:
    """导入固化的帮助文本快照（进程内缓存，缺失 / 损坏返回 ``None``）。"""
    global _help_loaded, _help_cache  # noqa: PLW0603 - 帮助快照为模块级单例
    if not _help_loaded:
        _help_loaded = True
        _help_cache = _build_help()
    return _help_cache


def _build_help() -> _HelpPayload | None:
    """从生成文件读取 HELP / PY_VERSION / PLATFORM / HELP_WIDTH。

    帮助文本单独成模块（``_manifest_help``）：它占清单数据的七成，列表与
    单工具路由都用不到，拆开后只有 ``--help`` 快路径付这份导入成本。
    """
    import importlib

    try:
        data = importlib.import_module("fcmd.cli._manifest_help")
        return _HelpPayload(
            int(data.HELP_WIDTH),
            (int(data.PY_VERSION[0]), int(data.PY_VERSION[1])),
            str(data.PLATFORM),
            dict(data.HELP),
        )
    except Exception as exc:  # 快照缺失 / 结构不符只影响速度：回退真实渲染
        logger.debug("工具帮助固化数据不可用，回退真实渲染: %s", exc)
        return None


def _console_width() -> int:
    """计算现场渲染时的终端宽度（``COLUMNS`` 或 80）。

    快照必须在「``COLUMNS`` / 终端宽度为 80」这一口径下生成；具体排版宽度
    另由 :func:`_render_width` 换算（rich 在 Windows 上会再减 1，见该函数）。
    """
    width = 0
    streams = (1, 2) if sys.platform == "win32" else (0, 1, 2)
    for fd in streams:
        try:
            width, _ = os.get_terminal_size(fd)
        except (AttributeError, ValueError, OSError):
            continue
        break
    columns = os.environ.get("COLUMNS")
    if columns is not None and columns.isdigit():
        width = int(columns)
    return width or HELP_WIDTH


def _render_width() -> int:
    """非终端输出时列表页统一使用的排版宽度（``_console_width() - 1``）。

    rich 在 Windows legacy 控制台下会把宽度再减 1（非终端场景下 legacy 几乎
    总为真），Linux 不减；两边分别按「终端宽度」与「终端宽度 - 1」排版，同
    一份快照无法逐字一致。所以列表页统一钉在 ``_console_width() - 1``，
    与 :func:`_list_render_console` 同口径。
    """
    return _console_width() - 1


def _build() -> _Manifest | None:
    """导入生成文件并校验版本与新鲜度。"""
    import importlib

    try:
        data = importlib.import_module("fcmd.cli._manifest_data")
    except Exception as exc:  # 清单缺失/损坏只影响速度：一律回退全量发现
        logger.debug("工具清单不可用，回退全量发现: %s", exc)
        return None

    if data.SCHEMA != SCHEMA:
        logger.debug("工具清单版本不匹配（%r != %r），回退全量发现", data.SCHEMA, SCHEMA)
        return None
    layout = tool_layout()
    if layout is None or layout != frozenset(data.LAYOUT):
        logger.debug("工具清单与当前目录布局不一致（已过期），回退全量发现")
        return None
    return _Manifest(
        dict(data.TOOLS),
        dict(data.ALIASES),
        dict(data.DESCRIPTIONS),
        data.DIGEST,
        data.TOOL_COUNT,
        data.SUBCOMMAND_TOTAL,
    )


def clear_cache() -> None:
    """清空清单缓存（供测试在替换清单 / 目录布局后重新加载）。"""
    global _loaded, _cache, _strict_loaded, _strict_cache, _scan_cache  # noqa: PLW0603 - 模块级单例
    global _help_loaded, _help_cache  # noqa: PLW0603 - 模块级单例
    global _list_loaded, _list_cache  # noqa: PLW0603 - 列表快照为模块级单例
    _loaded = False
    _cache = None
    _strict_loaded = False
    _strict_cache = None
    _scan_cache = None
    _help_loaded = False
    _help_cache = None
    _list_loaded = False
    _list_cache = None


def list_rows() -> list[tuple[str, list[str], str]] | None:
    """列表快路径数据：``(规范名, 别名列表, 描述)``，按规范名排序。

    严格校验不通过（清单缺失 / 版本不符 / 布局或内容指纹不一致）时返回
    ``None``，调用方回退 :func:`fcmd.cli._discovery.ensure_tools_discovered`。
    """
    manifest = load_strict()
    if manifest is None:
        return None
    return [
        (
            name,
            sorted(alias for alias, target in manifest.aliases.items() if target == name),
            manifest.descriptions.get(name, ""),
        )
        for name in sorted(manifest.tools)
    ]


def list_snapshot() -> str | None:
    """返回 ``fcmd`` 列表的固化输出；不可用时返回 ``None``。

    快照由 :func:`regenerate` 用与运行时完全相同的 rich 渲染路径（非终端、
    宽度固定为 ``HELP_WIDTH - 1``）生成，因此命中时逐字等同现场渲染。只在
    「输出重定向到非终端、宽度 80、清单严格校验通过」时可用；终端交互（需要
    颜色与宽度自适应）或快照缺失 / 损坏时返回 ``None``，调用方回退 rich 渲染。

    快照文件不存首行版本号（``fcmd v<version>``）：版本随 bumpversion 变化，
    写死会让升级后继续直出旧版本号；这里用当前 ``__version__`` 现拼首行。
    """
    if _list_rendering or sys.stdout.isatty() or _render_width() != HELP_WIDTH - 1:
        return None
    if load_strict() is None:
        return None
    global _list_loaded, _list_cache  # noqa: PLW0603 - 列表快照为模块级单例
    if not _list_loaded:
        _list_loaded = True
        path = _ospath.join(_ospath.dirname(_ospath.abspath(__file__)), LIST_SNAPSHOT_NAME)
        try:
            with open(path, encoding="utf-8", newline="") as stream:  # noqa: PTH123
                _list_cache = stream.read()
        except OSError as exc:
            logger.debug("列表快照不可用，回退现场渲染: %s", exc)
            _list_cache = None
    if _list_cache is None:
        return None
    from fcmd import __version__

    return f"fcmd v{__version__}\n{_list_cache}"


def lookup(name: str) -> ToolEntry | None:
    """按规范名或别名查清单条目；清单不可用或未命中返回 ``None``。"""
    manifest = load()
    if manifest is None:
        return None
    return manifest.tools.get(manifest.aliases.get(name, name))


def aliases_for(canonical: str) -> list[str]:
    """返回清单中登记的别名（不含规范名本身）；清单不可用时返回空。"""
    manifest = load()
    if manifest is None:
        return []
    return sorted(alias for alias, target in manifest.aliases.items() if target == canonical)


def _literal(value: str) -> str:
    """生成双引号 Python 字符串字面量（与 ``ruff format`` 风格一致）。"""
    import json

    return json.dumps(value, ensure_ascii=False)


def _render_help_texts(tools: dict[str, ToolEntry]) -> dict[str, str]:
    """按运行时同一条路径渲染各工具的顶层 ``--help``（非终端、固定宽度）。

    走真实实现（:func:`fcmd.core.toolkit.run_tool`）而不是另写渲染逻辑，
    保证固化文本与实跑输出逐字一致；``redirect_stdout`` 让 rich 按非终端
    处理（剥离样式），``COLUMNS`` 固定为 :data:`HELP_WIDTH`。
    """
    import contextlib
    import io

    from fcmd.core.toolkit import run_tool

    saved = os.environ.get("COLUMNS")
    os.environ["COLUMNS"] = str(HELP_WIDTH)
    texts: dict[str, str] = {}
    try:
        for name, entry in sorted(tools.items()):
            if entry.kind != "python":
                continue
            buffer = io.StringIO()
            with contextlib.redirect_stdout(buffer):
                run_tool(name, ["--help"])
            texts[name] = buffer.getvalue()
    finally:
        if saved is None:
            os.environ.pop("COLUMNS", None)
        else:
            os.environ["COLUMNS"] = saved
    return texts


def _help_lines(help_texts: dict[str, str]) -> list[str]:
    """生成 :data:`HELP_DATA_NAME` 模块的源码行。"""
    return [
        '"""工具级 ``--help`` 固化文本（生成文件，勿手改）。',
        "",
        "由 ``python -m fcmd.cli._manifest_data`` 生成，与工具清单同批写盘。",
        "单独成模块是为了让列表与单工具路由不付这 50KB 的导入成本：只有",
        "``fcmd <tool> --help`` 快路径会 import 它（见 ADR 0060 D3）。",
        '"""',
        "",
        "from __future__ import annotations",
        "",
        "__all__ = [",
        '    "HELP",',
        '    "HELP_WIDTH",',
        '    "PLATFORM",',
        '    "PY_VERSION",',
        "]",
        "",
        "# 固化帮助的生成环境：解释器版本 / 平台 / 渲染宽度（不匹配时回退真实渲染）",
        f"PY_VERSION = ({sys.version_info[0]}, {sys.version_info[1]})",
        f"PLATFORM = {_literal(sys.platform)}",
        f"HELP_WIDTH = {HELP_WIDTH}",
        "",
        "# 各工具顶层 --help 的固化输出（非终端、固定宽度渲染，命中即原样写出）",
        "HELP: dict[str, str] = {",
        *(f"    {_literal(name)}: {_literal(text)}," for name, text in sorted(help_texts.items())),
        "}",
        "",
        "",
        'if __name__ == "__main__":  # pragma: no cover',
        "    from fcmd.cli._manifest import regenerate",
        "",
        "    regenerate()",
        "",
    ]


def _list_render_console() -> Any:
    """列表页排版上下文：非终端时把 rich 宽度钉在 :func:`_render_width`。

    rich 非终端下的宽度是「``COLUMNS`` / 终端宽度 - ``legacy_windows``」，而
    ``legacy_windows`` 只在 Windows 上为真：不钉宽度时同一份列表在 Windows
    与 Linux 上表格宽度差 1 列，快照无法跨平台逐字一致。终端交互（tty）保留
    宽度自适应与颜色，不钉宽度。
    """
    import contextlib

    from fcmd.console import get_console

    @contextlib.contextmanager
    def _pinned() -> Any:
        console = get_console().rich
        file = console.file
        if file is not None and file.isatty():
            yield console
            return
        # setter 的值会再减 legacy_windows，加回去才能让最终宽度稳定为 _render_width()
        saved = console.size
        try:
            console.size = (_render_width() + console.legacy_windows, saved.height)
            yield console
        finally:
            console.size = (saved.width + console.legacy_windows, saved.height)

    return _pinned()


def _render_list_text() -> str:
    """用运行时同一条 rich 渲染路径生成列表页文本（非终端、固定宽度）。

    直接调用 :meth:`fcmd.cli.main.FcmdApp._list_tools`，保证快照与现场渲染
    逐字一致；``redirect_stdout`` 让 rich 按非终端处理（剥离样式），
    :func:`_list_render_console` 把排版宽度钉成与快照同一口径。
    """
    import contextlib
    import io

    from fcmd.cli.main import FcmdApp

    global _list_rendering  # noqa: PLW0603 - 渲染期守卫
    buffer = io.StringIO()
    _list_rendering = True
    try:
        with contextlib.redirect_stdout(buffer), _list_render_console():
            FcmdApp([])._list_tools()  # 与运行时同一条渲染路径
    finally:
        _list_rendering = False
    return buffer.getvalue()


def _write_list_snapshot(path: str) -> None:
    """把列表页渲染结果写成文本快照（失败只影响速度，不阻断清单生成）。"""
    saved = os.environ.get("COLUMNS")
    os.environ["COLUMNS"] = str(HELP_WIDTH)
    try:
        text = _render_list_text()
    except Exception as exc:  # pragma: no cover - 渲染失败时保留旧快照
        logger.warning("列表快照生成失败，保留现有快照: %s", exc)
        return
    finally:
        if saved is None:
            os.environ.pop("COLUMNS", None)
        else:
            os.environ["COLUMNS"] = saved
    # 首行是 fcmd v<version>，版本随 bumpversion 变化，不入快照
    _header, newline, body = text.partition("\n")
    if not newline:  # pragma: no cover - 渲染异常兜底
        logger.warning("列表快照缺少首行版本号，保留旧快照")
        return
    try:
        with open(path, "w", encoding="utf-8", newline="") as stream:  # noqa: PTH123
            stream.write(body)
    except OSError as exc:  # pragma: no cover - 磁盘不可写
        logger.warning("列表快照写入失败: %s", exc)


def regenerate() -> None:  # pragma: no cover - 仅开发者显式执行
    """按当前全量发现结果重写 :mod:`fcmd.cli._manifest_data`。

    新增 / 删除 / 改名工具或调整别名后运行::

        uv run python -m fcmd.cli._manifest_data

    ``tests/cli/test_tools_manifest.py`` 会断言清单与实跑发现一致。
    """
    from fcmd.cli import _discovery
    from fcmd.core.toolkit import _TOOL_REGISTRY

    _discovery._TOOLS_DISCOVERED = False
    _discovery._TOOL_ALIASES.clear()
    _discovery._TOOL_MODULES.clear()
    _discovery.ensure_tools_discovered()

    # 计数口径与 fcmd env 的运行时统计一致：工具数 = 规范名去重，子命令数 = 注册表条目总和
    tool_count = len(set(_discovery._TOOL_ALIASES.values()))
    subcommand_total = sum(len(subs) for subs in _TOOL_REGISTRY.values())

    registered = set(_TOOL_REGISTRY)
    python_tools = {name: path for name, path in _discovery._TOOL_MODULES.items() if name in registered}
    tools = {name: ToolEntry(name, "python", path) for name, path in python_tools.items()}
    # 导入失败的工具仍出现在列表里（描述为空），清单必须同样收录，
    # 否则列表快路径会少一行；kind="unknown" 让单工具快路径继续回退。
    for name in sorted(set(_discovery._TOOL_ALIASES.values())):
        tools.setdefault(name, ToolEntry(name, "unknown", ""))
    aliases = {
        alias: target for alias, target in _discovery._TOOL_ALIASES.items() if alias != target and target in tools
    }
    layout = sorted(tool_layout() or ())
    # 描述口径与运行期完全一致：直接复用 tool_description
    descriptions = {name: _discovery.tool_description(name) for name in sorted(tools)}

    digest = tool_digest()
    if digest is None:  # pragma: no cover - 仅源码目录不可读时触发
        raise RuntimeError("无法计算工具源码指纹，清单未生成")

    help_texts = _render_help_texts(tools)

    lines = [
        '"""静态工具清单（生成文件，勿手改）。',
        "",
        "由 ``python -m fcmd.cli._manifest_data`` 按当前全量发现结果生成：",
        "工具规范名 → ``ToolEntry``（模块路径）、别名表、工具描述，以及候选",
        "工具模块布局与源码内容指纹（新鲜度校验用）。``fcmd <tool>`` 快路径",
        "据此只加载目标工具，``fcmd`` 列表快路径据此直接取名字 / 别名 / 描述、",
        "``fcmd <tool> --help`` 据此直接写出固化帮助，均不导入工具模块；清单",
        "缺失 / 过期 / 与布局或内容指纹不一致时一律回退全量发现（见",
        ":mod:`fcmd.cli._manifest`）。",
        '"""',
        "",
        "from __future__ import annotations",
        "",
        "from fcmd.cli._manifest import ToolEntry",
        "",
        "__all__ = [",
        '    "ALIASES",',
        '    "DESCRIPTIONS",',
        '    "DIGEST",',
        '    "LAYOUT",',
        '    "SCHEMA",',
        '    "SUBCOMMAND_TOTAL",',
        '    "TOOLS",',
        '    "TOOL_COUNT",',
        "]",
        "",
        "# 清单格式版本（与 fcmd.cli._manifest.SCHEMA 比对，不一致即视为过期）",
        f"SCHEMA = {SCHEMA}",
        "",
        "TOOLS: dict[str, ToolEntry] = {",
    ]
    lines.extend(
        f'    "{name}": ToolEntry("{name}", "{entry.kind}", "{entry.target}"),' for name, entry in sorted(tools.items())
    )
    lines += [
        "}",
        "",
        "ALIASES: dict[str, str] = {",
    ]
    lines.extend(f'    "{alias}": "{target}",' for alias, target in sorted(aliases.items()))
    lines += [
        "}",
        "",
        "# 列表页描述（与 _discovery.tool_description 同口径，供列表快路径直接使用）",
        "DESCRIPTIONS: dict[str, str] = {",
    ]
    lines.extend(f"    {_literal(name)}: {_literal(text)}," for name, text in sorted(descriptions.items()))
    lines += [
        "}",
        "",
        "# 生成时的 fcmd/tools 候选模块布局（相对 fcmd 包，用于检测清单过期）",
        "LAYOUT: tuple[str, ...] = (",
    ]
    lines.extend(f'    "{path}",' for path in layout)
    lines += [
        ")",
        "",
        "# 工具源码内容指纹（列表快路径的严格校验）",
        f"DIGEST = {_literal(digest)}",
        "",
        "# 工具数与子命令总数（fcmd env 直接取用，免去导入全部工具模块）",
        f"TOOL_COUNT = {tool_count}",
        f"SUBCOMMAND_TOTAL = {subcommand_total}",
        "",
        "",
        'if __name__ == "__main__":  # pragma: no cover',
        "    from fcmd.cli._manifest import regenerate",
        "",
        "    regenerate()",
        "",
    ]

    here = _ospath.dirname(_ospath.abspath(__file__))
    target = _ospath.join(here, "_manifest_data.py")
    with open(target, "w", encoding="utf-8", newline="\n") as stream:  # noqa: PTH123
        stream.write("\n".join(lines))
    with open(_ospath.join(here, HELP_DATA_NAME), "w", encoding="utf-8", newline="\n") as stream:  # noqa: PTH123
        stream.write("\n".join(_help_lines(help_texts)))
    _write_list_snapshot(_ospath.join(here, LIST_SNAPSHOT_NAME))
    clear_cache()
