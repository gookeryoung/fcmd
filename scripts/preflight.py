"""开工前一次性体检：环境、脏工作区、上一轮失败、F0 静态门禁。

为什么要有它
------------
内环最贵的失败不是「门禁慢」，而是**改到一半才发现基线本来就是红的**：分不清哪个红
是自己引入的。本脚本用一条命令跑完（预算 ≤5s）：

1. 环境：Python 版本、``.venv``、``uv`` 可用；
2. 脏工作区：已有多少改动（提示不是一个人在改这棵树）；
3. 上一轮失败：``.pytest_cache/v/cache/lastfailed`` 的条目（超过 12h 视为上一轮之外，忽略）;
4. F0：gitkeep + adr + 约束台账 + ruff + pyrefly，全部用 ``sys.executable`` 直接跑
   （不嵌套 ``uv run``：Windows 上嵌套会争用 uv 缓存锁）。

用法::

    make preflight
    uv run python scripts/preflight.py --skip-gates    # 只看环境 / 脏工作区 / lastfailed
"""

from __future__ import annotations

import argparse
import json
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LASTFAILED = ROOT / ".pytest_cache" / "v" / "cache" / "lastfailed"
# 超过这个年龄的 lastfailed 不算「上一轮」：工作区可能已经换了分支
LASTFAILED_MAX_AGE_HOURS = 12
MIN_PYTHON = (3, 10)
GATE_TAIL_LINES = 40


def _git(*args: str) -> str:
    """执行 git 命令并返回 stdout（失败返回空串）。"""
    return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True, check=False).stdout


def dirty_files() -> list[str]:
    """``git status --porcelain`` 的非空行。"""
    return [line for line in _git("status", "--porcelain").splitlines() if line.strip()]


def last_failures() -> tuple[list[str], float | None]:
    """上一轮 pytest 失败节点与其缓存时间（缺失 / 损坏都算空）。"""
    try:
        mtime = LASTFAILED.stat().st_mtime
        data = json.loads(LASTFAILED.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return [], None
    if not isinstance(data, dict):
        return [], None
    return [str(node) for node, failed in data.items() if failed], mtime


def check_env(problems: list[str]) -> None:
    """Python 版本、虚拟环境与构建工具是否就绪。"""
    version = ".".join(map(str, sys.version_info[:3]))
    if sys.version_info[:2] < MIN_PYTHON:
        print(f"PREFLIGHT env FAIL  需要 Python ≥ {'.'.join(map(str, MIN_PYTHON))}，当前 {version}")
        problems.append("python")
    else:
        print(f"PREFLIGHT env ok    Python {version} / {sys.platform}")
    if not (ROOT / ".venv").is_dir():
        print("PREFLIGHT env FAIL  缺少 .venv（先跑 `make sync`）")
        problems.append("venv")
    for tool in ("uv",):
        if shutil.which(tool) is None:
            print(f"PREFLIGHT env FAIL  找不到 {tool}（PATH 未就绪）")
            problems.append(tool)


def print_dirty(max_lines: int) -> None:
    """脏工作区只提示不拦截：本轮改动通常本来就未提交。"""
    dirty = dirty_files()
    if not dirty:
        print("PREFLIGHT dirty      clean")
        return
    print(f"PREFLIGHT dirty      {len(dirty)} 个文件在本轮开始前已改动（不是一个人在改这棵树）")
    for line in dirty[:max_lines]:
        print(f"  {line}")
    if len(dirty) > max_lines:
        print(f"  ... 其余 {len(dirty) - max_lines} 个")
    print("  提示: `make verify-changed` 会把它们的测试一起带上；只看本轮用 BASE=<提交>")


def print_last_failures(max_lines: int) -> None:
    """上一轮失败只当提示，不当结论（定向跑只更新被执行到的条目）。"""
    failures, failed_at = last_failures()
    age_hours = (time.time() - failed_at) / 3600 if failed_at else None
    if failures and age_hours is not None and age_hours > LASTFAILED_MAX_AGE_HOURS:
        print(f"PREFLIGHT lastfailed  忽略 {age_hours:.0f}h 前的 {len(failures)} 条（不是上一轮）")
        return
    if not failures:
        print("PREFLIGHT lastfailed  none")
        return
    print(f"PREFLIGHT lastfailed  {len(failures)} 条上一轮失败（提示，不是结论）")
    for node in failures[:max_lines]:
        print(f"  {node}")
    if len(failures) > max_lines:
        print(f"  ... 其余 {len(failures) - max_lines} 条")


def run_gates(problems: list[str]) -> None:
    """跑 F0（与 ``make check-fast`` 同口径）：红的结果原样回显，便于直接修。"""
    steps: tuple[tuple[str, list[str]], ...] = (
        ("gitkeep", [str(ROOT / "scripts" / "gitkeep_check.py")]),
        ("adr", [str(ROOT / "scripts" / "adr_check.py")]),
        ("constraint", [str(ROOT / "scripts" / "check_constraints.py")]),
        ("ruff", ["-m", "ruff", "check", "."]),
        ("format", ["-m", "ruff", "format", "--check", "."]),
        ("pyrefly", ["-m", "pyrefly", "check"]),
    )
    started = time.perf_counter()
    for name, args in steps:
        proc = subprocess.run([sys.executable, *args], cwd=ROOT, capture_output=True, text=True, check=False)
        if proc.returncode == 0:
            continue
        elapsed = time.perf_counter() - started
        print(f"PREFLIGHT gates FAIL  {name} exit={proc.returncode}（{elapsed:.1f}s）")
        tail = (proc.stdout + proc.stderr).strip().splitlines()[-GATE_TAIL_LINES:]
        for line in tail:
            print(f"  {line}")
        print("  先修基线再动本轮改动（门禁失败只修根因，不用参数绕过）。")
        problems.append("gates")
        return
    print(f"PREFLIGHT gates ok    F0 {len(steps)} 项 {time.perf_counter() - started:.1f}s")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="开工前体检：环境 + 脏工作区 + 上一轮失败 + F0 门禁")
    parser.add_argument("--skip-gates", action="store_true", help="跳过 F0（gitkeep/adr/台账/ruff/pyrefly）")
    parser.add_argument("--max-lines", type=int, default=8, help="脏文件 / 失败条目最多列几行")
    args = parser.parse_args(argv)

    problems: list[str] = []
    check_env(problems)
    print_dirty(args.max_lines)
    print_last_failures(args.max_lines)
    if not args.skip_gates:
        run_gates(problems)

    if problems:
        print(f"PREFLIGHT FAIL  先修基线：{', '.join(problems)}")
        return 1
    print("PREFLIGHT OK  基线干净，可以开工（改完用 make go）")
    return 0


if __name__ == "__main__":
    sys.exit(main())
