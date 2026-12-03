"""fcmd CLI 主入口：FcmdApp 路由。

通过 ``fcmd <tool> [command] [options]`` 调用所有工具，
工具定义在 ``fcmd.tools`` 包的领域子包中，每个模块用 ``@fx.tool`` 装饰器注册。

职责划分
--------
- 工具发现与注册表查询：:mod:`fcmd.cli._discovery`
- 内建命令（graph/info/completion/yaml/env/doctor/profiler）实现：
  :mod:`fcmd.cli._builtins` 子包
- 本模块：命令行路由（``FcmdApp.run``）、工具列表展示与入口 ``main``

工具发现
--------
``fcmd.tools`` 包下每个非 ``main`` / 非 ``_`` 前缀的模块即一个工具，
领域子包（如 ``fcmd.tools.media``）内的工具取模块名为工具名。
模块内可选定义 ``__tool_aliases__: list[str]`` 声明别名。

``fcmd <tool>`` 先按生成清单 :mod:`fcmd.cli._manifest` 只加载目标工具；
清单未命中 / 过期时回退 :func:`fcmd.cli._discovery.ensure_tools_discovered`
全量扫描。工具级 ``--help`` 同样优先输出清单固化的帮助文本（非终端 80 列
时命中，见 :func:`fcmd.cli._manifest.help_text`），不导入工具模块。
工具列表（无参 / ``--help``）同样优先走清单快路径，清单不可用 /
过期时回退全量发现。内建命令不再统一做全量发现：需要全量注册表的命令
（``info`` / ``completion`` / ``env`` / ``doctor``）在各自入口自行触发，
``graph`` 只按清单解析目标工具，``yaml`` / ``profiler`` 完全不触发发现。
``import fcmd`` 冷启动不受影响。

用法
----
    fcmd                  # 列出所有可用工具
    fcmd pymake           # 查看 pymake 工具的子命令
    fcmd pymake b         # 调用 pymake 的 b 子命令
    fcmd --version        # 输出版本号
"""

from __future__ import annotations

import sys
from collections.abc import Sequence

from fcmd import __version__
from fcmd.cli._common import _BUILTIN_COMMANDS, print_unknown_tool

TYPE_CHECKING = False
if TYPE_CHECKING:  # pragma: no cover - 仅供类型检查，运行期不导入 argparse
    import argparse

__all__ = ["FcmdApp", "main"]


def _unknown_tool_exit(first: str, rest: Sequence[str]) -> int:
    """未知工具：机读模式输出错误信封，否则打印候选提示；返回用法错误码。"""
    from fcmd.core.exit_codes import ExitCode
    from fcmd.core.toolkit.exec import _json_requested

    if _json_requested(rest):
        from fcmd.core.result import emit_error

        emit_error(
            first,
            None,
            code="UNKNOWN_TOOL",
            message=f"未知工具: {first}",
            hint="运行 fcmd --help 查看可用工具列表",
        )
    else:
        print_unknown_tool(first)
    return int(ExitCode.USAGE)


def _build_parser() -> argparse.ArgumentParser:
    """构建参数解析器（保留 P0 兼容）。

    ``argparse`` 改为函数内导入：``--version`` / 工具路由等常见路径不构建
    解析器，避免为一次导入付出约 5ms 的固定成本。
    """
    import argparse

    parser = argparse.ArgumentParser(
        prog="fcmd",
        description="极速 Python 工具集应用：DAG 任务调度 + 组合 CLI。",
    )
    parser.add_argument("-V", "--version", action="version", version=f"%(prog)s {__version__}")
    return parser


class FcmdApp:
    """fcmd 统一入口应用。

    路由 ``fcmd <tool> [command]`` 到 ``@fx.tool`` 注册的工具，
    内建命令分发到 :mod:`fcmd.cli._builtins`。
    """

    def __init__(self, argv: Sequence[str] | None = None) -> None:
        self._argv: list[str] = list(argv) if argv is not None else sys.argv[1:]

    def run(self) -> int:
        """主入口，返回退出码。

        顺序：``--version`` 在工具发现之前直接返回（避免为打印版本号触发
        全量工具导入）；工具名先走静态清单快路径，未命中再回退全量发现。
        """
        first = self._argv[0] if self._argv else None
        if first in ("--version", "-V"):
            print(f"fcmd {__version__}")
            return 0

        from fcmd.cli._discovery import ensure_tools_discovered, resolve_tool, resolve_tool_fast

        if first is None or first in ("--help", "-h"):
            self._list_tools()
            return 0

        # 内建命令（graph/info/...）优先于工具路由；是否全量发现由命令自身决定
        if first in _BUILTIN_COMMANDS:
            from fcmd.cli._builtins import run_builtin

            return run_builtin(first, self._argv[1:])

        rest = self._argv[1:]
        if rest and rest[0] in ("-h", "--help"):
            # 工具级帮助优先走固化文本（清单严格校验 + 非终端 80 列时命中），
            # 免去导入工具模块 / argparse / rich 的固定成本；未命中照常回退。
            from fcmd.cli._manifest import help_text

            text = help_text(first, rest)
            if text is not None:
                sys.stdout.write(text)
                sys.stdout.flush()
                return 0

        resolved = resolve_tool_fast(first)
        if resolved is None:
            ensure_tools_discovered()
            resolved = resolve_tool(first)
        if resolved is None:
            return _unknown_tool_exit(first, rest)

        return self._run_tool(resolved, rest)

    def _list_tools(self) -> None:
        """列出所有可用工具。

        优先走快照直出（:func:`fcmd.cli._manifest.list_snapshot`）：清单生成期
        已用同一条 rich 路径渲染好整页文本，命中时直接写出，既不导入 rich 也
        不导入工具模块。快照缺失 / 清单过期 / 终端交互时回退现场渲染。

        现场渲染优先走清单快路径（:func:`fcmd.cli._discovery.list_tool_rows`）：
        名字 / 别名 / 描述都是生成期固化的静态元数据，不需要导入工具模块。
        清单不可用 / 过期时回退全量发现。
        """
        from fcmd.cli._manifest import list_snapshot

        snapshot = list_snapshot()
        if snapshot is not None:
            sys.stdout.write(snapshot)
            sys.stdout.flush()
            return

        from fcmd.cli._discovery import list_tool_rows
        from fcmd.cli._manifest import _list_render_console
        from fcmd.console import Table, get_console

        rows = list_tool_rows()
        if rows is None:
            from fcmd.cli._discovery import _TOOL_ALIASES, aliases_for, ensure_tools_discovered, tool_description

            ensure_tools_discovered()
            rows = [
                (tool_name, aliases_for(tool_name), tool_description(tool_name))
                for tool_name in sorted(set(_TOOL_ALIASES.values()))
            ]

        console = get_console()
        # 非终端时钉死排版宽度，确保与快照、与其它平台逐字一致（见 _list_render_console）
        with _list_render_console():
            console.print(f"[bold cyan]fcmd v{__version__}[/bold cyan]")
            console.print("[dim]fcmd <tool> [command] [options][/dim]\n")

            table = Table(title="可用工具", show_header=True, header_style="bold", show_lines=False)
            table.add_column("命令", style="cyan", no_wrap=True)
            table.add_column("别名", style="dim", no_wrap=True)
            table.add_column("说明")

            for tool_name, aliases, description in rows:
                table.add_row(f"fcmd {tool_name}", ", ".join(aliases), description)

            console.print(table)

            console.print("\n[bold]示例:[/bold]")
            console.print("  [cyan]fcmd pymake[/cyan]              # 查看 pymake 子命令")
            console.print("  [cyan]fcmd pymake b[/cyan]            # 构建项目")
            console.print("  [cyan]fcmd pymake tc[/cyan]           # 类型检查（聚合）")
            console.print("  [cyan]fcmd info pymake[/cyan]         # 查看 pymake 元信息")
            console.print("  [cyan]fcmd graph pymake tc[/cyan]     # 可视化 DAG（Mermaid）")
            console.print("  [cyan]fcmd env[/cyan]                 # 查看环境信息")
            console.print("  [cyan]fcmd doctor[/cyan]              # 环境健康诊断")
            console.print("  [cyan]fcmd --version[/cyan]           # 查看版本")

    def _run_tool(self, tool_name: str, argv: list[str]) -> int:
        """运行工具：导入模块触发 @tool 注册，再调 run_tool。"""
        from fcmd.cli._discovery import _TOOL_MODULES, import_tool_module
        from fcmd.core.toolkit import _TOOL_REGISTRY, run_tool

        error = import_tool_module(tool_name)
        if error is not None:
            # OSError：原生动态库缺失，与 ImportError 同样友好报错
            from fcmd.core.exit_codes import ExitCode
            from fcmd.core.toolkit.exec import _json_requested

            message = f"加载工具 {tool_name!r} 失败: {error}"
            hint = "检查该工具的依赖是否安装（pip install fcmd[<extra>]）后重试"
            if _json_requested(argv):
                from fcmd.core.result import emit_error

                emit_error(tool_name, None, code="RUNTIME_ERROR", message=message, hint=hint)
            else:
                from fcmd.console import print_error

                print_error(message, code="RUNTIME_ERROR", hint=hint)
            return int(ExitCode.FAILURE)
        if tool_name not in _TOOL_MODULES and tool_name not in _TOOL_REGISTRY:
            from fcmd.core.exit_codes import ExitCode
            from fcmd.core.toolkit.exec import _json_requested

            message = f"工具 {tool_name!r} 无模块映射"
            hint = "这是 fcmd 安装不完整；重装 fcmd 后重试"
            if _json_requested(argv):
                from fcmd.core.result import emit_error

                emit_error(tool_name, None, code="RUNTIME_ERROR", message=message, hint=hint)
            else:
                from fcmd.console import print_error

                print_error(message, code="RUNTIME_ERROR", hint=hint)
            return int(ExitCode.FAILURE)

        return run_tool(tool_name, argv)


def main() -> None:
    """主入口：解析参数并执行。"""
    sys.exit(FcmdApp().run())


if __name__ == "__main__":
    main()
