"""校验硬约束台账 ``docs/CONSTRAINTS.md``（格式、编号唯一、来源与机器命令可解析）。

台账是 H# 的**唯一编号源**：AGENTS / 流程文档 / ADR 只写 H#，口径写在台账。
本脚本防的是台账自身的腐烂：

- 表头列固定为 ``| # | 约束 | 校验 | 来源 |``，编号 ``H<n>`` 唯一且不复用；
- ``来源`` / ``校验`` 里引用的 ``ADR NNNN`` 必须存在对应文件（防孤儿）；
- ``校验`` 里引用的 ``make <target>`` 必须是 Makefile 里真实存在的目标（防失效门禁）；
- AGENTS.md / 流程文档里引用的 H# 必须在台账登记（防悬空编号）。

用法::

    make constraint-check
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LEDGER = ROOT / "docs" / "CONSTRAINTS.md"
MAKEFILE = ROOT / "Makefile"
ADR_DIR = ROOT / "docs" / "adr"
REFERENCING_DOCS = (ROOT / "AGENTS.md", ROOT / "docs" / "AI_DRIVEN_DEV_FLOW.md")

HEADER = ("#", "约束", "校验", "来源")
ID_RE = re.compile(r"^H\d+$")
ADR_REF_RE = re.compile(r"ADR\s+(\d{4})")
MAKE_REF_RE = re.compile(r"make\s+([a-zA-Z][\w-]*)")
TARGET_RE = re.compile(r"^([a-zA-Z][\w-]*(?:\s+[\w-]+)*)\s*:(?!=)")
H_REF_RE = re.compile(r"\bH(\d+)\b")


def make_targets() -> set[str]:
    """Makefile 里定义的全部目标名（含多目标行 ``build b:``）。"""
    targets: set[str] = set()
    for line in MAKEFILE.read_text(encoding="utf-8").splitlines():
        match = TARGET_RE.match(line)
        if match:
            targets.update(match.group(1).split())
    return targets


def ledger_rows(text: str) -> list[tuple[int, list[str]]]:
    """台账里所有 ``H<n>`` 行：``(行号, 四个单元格)``。"""
    rows: list[tuple[int, list[str]]] = []
    for lineno, line in enumerate(text.splitlines(), 1):
        stripped = line.strip()
        if not stripped.startswith("|"):
            continue
        cells = [cell.strip() for cell in stripped.strip("|").split("|")]
        if cells and ID_RE.match(cells[0]):
            rows.append((lineno, cells))
    return rows


def check_rows(rows: list[tuple[int, list[str]]], targets: set[str]) -> list[str]:
    """逐行校验列数、编号唯一、ADR / make 引用可解析。"""
    problems: list[str] = []
    seen: dict[str, int] = {}
    for lineno, cells in rows:
        where = f"{LEDGER.name}:{lineno}"
        if len(cells) != len(HEADER):
            problems.append(f"{where}: 应为 {len(HEADER)} 列（{' | '.join(HEADER)}），实际 {len(cells)} 列")
            continue
        ident, constraint, check, source = cells
        if ident in seen:
            problems.append(f"{where}: 编号 {ident} 重复（首次出现在第 {seen[ident]} 行）")
        seen[ident] = lineno
        if not constraint or not check or not source:
            problems.append(f"{where}: {ident} 的「约束 / 校验 / 来源」不能为空")
            continue
        for number in ADR_REF_RE.findall(f"{check} {source}"):
            if not any(ADR_DIR.glob(f"{number}-*.md")):
                problems.append(f"{where}: {ident} 引用的 ADR {number} 不存在（{ADR_DIR.name}/{number}-*.md）")
        for target in MAKE_REF_RE.findall(check):
            if target not in targets:
                problems.append(f"{where}: {ident} 引用的 make 目标 `{target}` 在 Makefile 中不存在")
    return problems


def check_references(registered: set[str]) -> list[str]:
    """文档里引用的 H# 必须在台账登记（防止删条目后留下悬空引用）。"""
    problems: list[str] = []
    for doc in REFERENCING_DOCS:
        if not doc.is_file():
            continue
        for lineno, line in enumerate(doc.read_text(encoding="utf-8").splitlines(), 1):
            for number in H_REF_RE.findall(line):
                ident = f"H{number}"
                if ident not in registered:
                    problems.append(f"{doc.relative_to(ROOT).as_posix()}:{lineno}: 引用的 {ident} 未在台账登记")
    return problems


def main() -> int:
    if not LEDGER.is_file():
        print(f"constraint-check: 缺少 {LEDGER.relative_to(ROOT).as_posix()}")
        return 1
    targets = make_targets()
    rows = ledger_rows(LEDGER.read_text(encoding="utf-8"))
    problems = check_rows(rows, targets)
    problems += check_references({cells[0] for _, cells in rows if cells})
    for problem in problems:
        print(f"constraint-check: {problem}")
    if problems:
        return 1
    print(f"constraint-check: 通过 ({len(rows)} 条约束)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
