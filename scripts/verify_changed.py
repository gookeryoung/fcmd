"""只跑与本次 git 改动相关的测试（内环定向验证）。

为什么要它
----------
全量 ``make test`` 约 30s，内环每改一行都跑一遍纯属浪费；但「凭感觉挑几个文件」又会漏测。
本脚本按**静态可推断**的规则收窄影响面，推断不出来时一律回退全量（fail-safe，宁慢不漏）。

判定链
------
1. 收集改动集：``git diff --name-only <base>`` + 未跟踪文件（新增测试不会被跳过）。
2. 命中 DANGER（测试基建 / 依赖 / 顶格模块，见下）→ 全量。
3. 其余按两条线索取并集：

   - **同路径约定**：``src/fcmd/tools/net/x.py`` → ``tests/tools/net/``；
   - **导入反查**：测试文件 ``from/import fcmd...`` 的模块与其父包（如
     ``fcmd.tools.net``）覆盖改动模块。

4. 命中文件数 > 60%、零命中或只剩非测试文件 → 全量（定向已无收益 / 影响面不可推断）。

用法::

    make go                                 # check-fast + 定向测试（收窄失败即退出 3）
    make verify-changed BASE=origin/main     # 与远端分支比（阶段收尾 / PR）
    uv run python scripts/verify_changed.py --dry-run   # 只看计划，不跑测试
"""

from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TESTS = ROOT / "tests"

# 改动这些路径时静态分析无法推断影响面 -> 全量（fail-safe）
DANGER = (
    "tests/conftest.py",
    "tests/helpers.py",
    "tests/__init__.py",
    "pytest.ini",
    "pyproject.toml",
    "uv.lock",
    ".coveragerc",
)

# 生成物不参与导入图推断：它们的校验集中在清单测试里（改完源码本来就会一起重生成）
GENERATED_TESTS = {
    "src/fcmd/cli/_manifest_data.py": "tests/cli/test_tools_manifest.py",
    "src/fcmd/cli/_manifest_help.py": "tests/cli/test_tools_manifest.py",
    "src/fcmd/cli/_manifest_list.txt": "tests/cli/test_tools_manifest.py",
}

# src/fcmd 顶层模块（console / _compat / _lazylog ...）被几乎所有测试导入，
# 按「父包 fcmd」反查会命中全量，直接按 DANGER 处理。
TOP_LEVEL_RE = re.compile(r"^src/fcmd/[^/]+\.py$")
TEST_IMPORT_RE = re.compile(r"^\s*(?:from|import)\s+(fcmd[\w.]*)", re.MULTILINE)
# 定向命中超过这个比例就没有速度收益了（全量还有 0 漏测风险）
MAX_SELECT_RATIO = 0.6


def _git(*args: str) -> str:
    """执行 git 命令并返回 stdout（失败返回空串，由调用方回退全量）。"""
    return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True, check=False).stdout


def changed_files(base: str) -> list[str]:
    """返回相对 base 的改动文件（含未跟踪），posix 风格。"""
    diffed = _git("diff", "--name-only", base)
    untracked = _git("ls-files", "--others", "--exclude-standard")
    paths = {line.strip().replace("\\", "/") for line in (diffed + "\n" + untracked).splitlines()}
    return sorted(path for path in paths if path)


def module_of(path: str) -> str | None:
    """``src/fcmd/tools/net/portcheck.py`` -> ``fcmd.tools.net.portcheck``。"""
    if not path.startswith("src/fcmd/") or not path.endswith(".py"):
        return None
    return path[len("src/") : -len(".py")].replace("/", ".").removesuffix(".__init__")


def impact_key(path: str) -> str | None:
    """改动模块对应的「测试导入前缀」。

    ``fcmd.tools.net.portcheck`` -> ``fcmd.tools.net``（父包，覆盖同包内互相引用）；
    ``fcmd.console`` -> ``fcmd.console``（顶格模块按自身，顶格模块已在 DANGER 里拦截）。
    """
    module = module_of(path)
    if module is None:
        return None
    parts = module.split(".")
    return ".".join(parts[:-1]) if len(parts) > 2 else module


def tests_under(path: str) -> set[str]:
    """同路径约定：``src/fcmd/a/b/x.py`` -> ``tests/a/b/test_*.py``。"""
    if not path.startswith("src/fcmd/") or not path.endswith(".py"):
        return set()
    parts = Path(path[len("src/fcmd/") :]).with_suffix("").parts[:-1]
    base = TESTS.joinpath(*parts)
    if not base.is_dir():
        return set()
    return {test.relative_to(ROOT).as_posix() for test in base.rglob("test_*.py")}


def build_reverse_index() -> dict[str, set[str]]:
    """``测试导入的模块 -> 测试文件``（相对仓库根）。"""
    index: dict[str, set[str]] = {}
    for test in sorted(TESTS.rglob("test_*.py")):
        rel = test.relative_to(ROOT).as_posix()
        for module in TEST_IMPORT_RE.findall(test.read_text(encoding="utf-8", errors="replace")):
            index.setdefault(module, set()).add(rel)
    return index


def tests_for_key(key: str, index: dict[str, set[str]]) -> set[str]:
    """导入前缀为 key（含其子模块）的测试文件。"""
    hits: set[str] = set()
    for module, files in index.items():
        if module == key or module.startswith(key + "."):
            hits |= files
    return hits


def plan(changed: list[str]) -> tuple[list[str] | None, str]:
    """返回 (定向测试文件列表；None 表示跑全量, 原因)。"""
    danger = [path for path in changed if path.startswith(DANGER) or TOP_LEVEL_RE.match(path)]
    if danger:
        return None, f"共享基础设施命中: {danger[0]}"

    python_changes = [
        path
        for path in changed
        if path not in GENERATED_TESTS and path.endswith(".py") and path.startswith(("src/", "tests/"))
    ]
    generated = {test for path, test in GENERATED_TESTS.items() if path in changed}
    if not python_changes and not generated:
        return [], "没有 src/ 或 tests/ 代码改动（scripts/ 等工具链由 check-fast 覆盖）"

    index = build_reverse_index()
    selected: set[str] = {
        path for path in python_changes if path.startswith("tests/") and Path(path).name.startswith("test_")
    }
    selected |= generated
    keys: set[str] = set()
    for path in python_changes:
        if not path.startswith("src/"):
            continue
        selected |= tests_under(path)
        key = impact_key(path)
        if key is not None:
            keys.add(key)
            selected |= tests_for_key(key, index)

    total = sum(1 for _ in TESTS.rglob("test_*.py"))
    if not selected:
        return None, "没有测试静态引用改动模块，影响面不可推断"
    if total and len(selected) / total > MAX_SELECT_RATIO:
        return None, f"命中 {len(selected)}/{total} 个测试文件，定向已无速度收益"

    if keys:
        reason = f"同路径目录 + 导入前缀 {', '.join(sorted(keys))}"
    elif generated and not python_changes:
        reason = "仅清单生成物改动，跑清单一致性测试"
    else:
        reason = "同路径目录"
    return sorted(selected), reason


def _jobs() -> str:
    """pytest-xdist worker 数（Makefile 导出 PYTEST_JOBS，缺省 8）。"""
    return os.environ.get("PYTEST_JOBS", "8")


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="只跑与 git 改动相关的测试（收窄失败时回退全量）")
    parser.add_argument("--base", default="HEAD", help="比较基准（默认 HEAD，含未提交改动）")
    parser.add_argument("--dry-run", action="store_true", help="只打印计划，不执行")
    parser.add_argument(
        "--strict-targeted",
        action="store_true",
        help="收窄失败时退出 3（供 make go 使用），而不是静默跑全量",
    )
    args = parser.parse_args(argv)

    changed = changed_files(args.base)
    if not changed:
        print(f"[verify-changed] 相对 {args.base} 无改动，无需验证。")
        return 0

    print(f"[verify-changed] 相对 {args.base} 有 {len(changed)} 个文件改动:")
    for path in changed[:30]:
        print(f"  - {path}")
    if len(changed) > 30:
        print(f"  ... 其余 {len(changed) - 30} 个")

    tests, reason = plan(changed)
    if tests is None:
        print(f"[verify-changed] 回退全量（{reason}）")
        if args.strict_targeted:
            print(
                "[verify-changed] 拒绝：本次改动无法收窄；请显式跑 `make flow`（全量）或 `make check`（含覆盖率）。",
                file=sys.stderr,
            )
            return 3
        cmd = [sys.executable, "-m", "pytest", "-m", "not slow", "-n", _jobs()]
    elif tests:
        print(f"[verify-changed] 定向 {len(tests)} 个测试文件（{reason}）:")
        for path in tests:
            print(f"  - {path}")
        cmd = [sys.executable, "-m", "pytest", "-m", "not slow", "-n", _jobs(), *tests]
    else:
        print(f"[verify-changed] 无需跑测试（{reason}）；纯文档 / 配置请用 make check-docs / check-fast。")
        return 0

    if args.dry_run:
        print(f"[verify-changed] --dry-run 未执行: {' '.join(cmd)}")
        return 0

    print(f"\n[verify-changed] >> {' '.join(cmd)}", flush=True)
    code = subprocess.call(cmd, cwd=ROOT)
    if code != 0:
        print(f"[verify-changed] 失败（exit={code}）：修根因后重跑本命令，不要用参数绕过。", file=sys.stderr)
        return code

    print("\n[verify-changed] 定向验证通过；全量套件由 CI 裁定（收尾 / 发版才跑 make flow / make check）。")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
