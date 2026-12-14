#!/usr/bin/env python3
"""文档门禁：只做「可机械判定」的事，**只报不改**（不提供 --fix）。

为什么不做 --fix：自动改写会让文档漂移变成「门禁帮我改的」，
改动来源消失后没人再对内容负责。报给人 / agent 显式处理。

规则（任一不满足即退出 1）：
  link   —— 相对链接指向的文件必须存在
  anchor —— `file.md#小节` 的锚点必须在该文件里真的存在
  table  —— 表格每行列数必须与表头一致
  ref    —— 正文里的 `H<n>` / `ADR NNNN` / `S0001` 必须能解析到台账 / 目录
  size   —— 单文件体积上限
  spec   —— 规格书的「规格编号」必须与文件名一致

只读放行：docs/releases/**、docs/benchmarks/** 不参与 link / ref 判定。

用法：python3 scripts/check_docs.py [--quiet]
退出码：0 通过 / 1 有问题
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

MAX_BYTES = {
    "default": 32 * 1024,
    "AGENTS.md": 12 * 1024,
    "docs/CONSTRAINTS.md": 16 * 1024,
}

SKIP_REF = ("docs/releases/", "docs/benchmarks/", "tests/fixtures/")

problems: list[str] = []


def fail(file: str, rule: str, message: str) -> None:
    problems.append(f"{file}  [{rule}] {message}")


def walk(directory: Path) -> list[Path]:
    if not directory.exists():
        return []
    found: list[Path] = []
    for entry in sorted(directory.iterdir()):
        if entry.name.startswith(".") or entry.name == "__pycache__":
            continue
        if entry.is_dir():
            found.extend(walk(entry))
        elif entry.suffix == ".md":
            found.append(entry)
    return found


def strip_fences(text: str) -> list[str]:
    """去掉围栏代码块，避免把代码里的 | 和 [ ] 当成表格 / 链接。"""
    lines: list[str] = []
    in_fence = False
    for line in text.splitlines():
        if re.match(r"^\s*(```|~~~)", line):
            in_fence = not in_fence
            lines.append("")
            continue
        lines.append("" if in_fence else line)
    return lines


def slugify(text: str) -> str:
    """GitHub 风格锚点：小写、去标点、空格转连字符。"""
    slug = text.strip().lower().replace("`", "")
    slug = re.sub(r"[^\w\s-]", "", slug, flags=re.UNICODE)
    return re.sub(r"\s+", "-", slug)


def anchors_of(path: Path) -> set[str]:
    if not path.exists():
        return set()
    anchors: set[str] = set()
    for line in path.read_text(encoding="utf-8").splitlines():
        match = re.match(r"^#{1,6}\s+(.*)$", line)
        if match:
            anchors.add(slugify(match.group(1)))
    return anchors


def collect_ids(directory: Path, pattern: str) -> set[str]:
    if not directory.exists():
        return set()
    ids: set[str] = set()
    for entry in directory.iterdir():
        match = re.match(pattern, entry.name)
        if match:
            ids.add(match.group(1))
    return ids


def main() -> int:
    quiet = "--quiet" in sys.argv[1:]
    log = (lambda message: None) if quiet else print

    targets = [ROOT / "README.md", *walk(ROOT / "docs"), ROOT / "AGENTS.md"]
    targets = [path for path in targets if path.exists()]

    constraint_ids: set[str] = set()
    ledger = ROOT / "docs/CONSTRAINTS.md"
    if ledger.exists():
        for match in re.finditer(r"(?m)^\|\s*(H\d+)\s*\|", ledger.read_text(encoding="utf-8")):
            constraint_ids.add(match.group(1))

    adr_ids = collect_ids(ROOT / "docs/adr", r"^(\d{4})-.*\.md$")
    spec_ids = collect_ids(ROOT / "docs/specs", r"^(\d{4})-[a-z0-9-]+\.md$")

    anchor_cache: dict[Path, set[str]] = {}

    for abs_path in targets:
        rel = abs_path.relative_to(ROOT).as_posix()
        text = abs_path.read_text(encoding="utf-8")
        lines = strip_fences(text)
        skip_ref = any(rel.startswith(prefix) for prefix in SKIP_REF)

        limit = MAX_BYTES.get(rel, MAX_BYTES["default"])
        size = len(text.encode("utf-8"))
        if size > limit:
            fail(rel, "size", f"{size / 1024:.1f} KB 超过上限 {limit / 1024:.0f} KB——先拆文件，再谈放宽上限")

        header_cells: int | None = None
        for index, raw in enumerate(lines):
            line = raw.strip()
            if not line.startswith("|"):
                header_cells = None
                continue
            cells = len(line.removeprefix("|").removesuffix("|").split("|"))
            if header_cells is None:
                header_cells = cells
                continue
            if cells != header_cells:
                fail(rel, "table", f"第 {index + 1} 行有 {cells} 列，表头是 {header_cells} 列")

        if skip_ref:
            continue

        for match in re.finditer(r"\[[^\]]*\]\(([^)\s]+)\)", text):
            target = match.group(1)
            if re.match(r"^(https?:|mailto:|#|/)", target):
                continue
            if target.startswith("<"):
                continue
            path_part, _, anchor = target.partition("#")
            resolved = (abs_path.parent / path_part).resolve() if path_part else abs_path
            if path_part and not resolved.exists():
                fail(rel, "link", f"链接目标不存在：{target}")
                continue
            if anchor and resolved.suffix == ".md" and resolved.exists():
                if resolved not in anchor_cache:
                    anchor_cache[resolved] = anchors_of(resolved)
                anchors = anchor_cache[resolved]
                if anchors and anchor.lower() not in anchors:
                    fail(rel, "anchor", f"锚点不存在：{target}")

        if constraint_ids:
            for match in re.finditer(r"\bH(\d+)\b", text):
                ident = f"H{match.group(1)}"
                if ident not in constraint_ids:
                    fail(rel, "ref", f"引用了台账里不存在的约束 {ident}")

        if adr_ids:
            for match in re.finditer(r"\bADR\s*(\d{4})\b", text):
                if match.group(1) not in adr_ids:
                    fail(rel, "ref", f"引用了不存在的 ADR {match.group(1)}")

        if spec_ids:
            for match in re.finditer(r"\bS(\d{4})\b", text):
                if match.group(1) not in spec_ids:
                    fail(rel, "ref", f"引用了不存在的规格书 S{match.group(1)}")

    spec_dir = ROOT / "docs/specs"
    if spec_dir.exists():
        for entry in spec_dir.iterdir():
            match = re.match(r"^(\d{4})-[a-z0-9-]+\.md$", entry.name)
            if not match:
                continue
            rel = f"docs/specs/{entry.name}"
            text = entry.read_text(encoding="utf-8")
            declared = re.search(r"规格编号：S(\d{4})", text)
            if not declared:
                fail(rel, "spec", f"缺少「规格编号：S{match.group(1)}」行")
            elif declared.group(1) != match.group(1):
                fail(rel, "spec", f"文件名编号 {match.group(1)} 与正文规格编号 S{declared.group(1)} 不一致")

    log(f"文档门禁: 检查 {len(targets)} 个文件（link / anchor / table / ref / size）")

    if problems:
        for problem in problems:
            print(f"[fail] {problem}")
        print(f"\n共 {len(problems)} 处问题。只报不改：请显式修改后重跑。")
        return 1

    log("文档门禁通过。")
    return 0


if __name__ == "__main__":
    sys.exit(main())