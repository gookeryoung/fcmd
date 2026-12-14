#!/usr/bin/env python3
"""硬约束台账校验：docs/CONSTRAINTS.md 的机器可判定部分。

为什么需要它（而不是靠人读文档）：
  台账的失效方式从来不是「写得不好」，而是「悄悄漂掉」——编号被重复使用、
  引用的文件被删了、校验列写了一条并不存在的 make 目标。这三种都不会报错，
  只会在半年后让人对着一份说谎的文档做决策。

校验项（任一不满足即退出 1）：
  1. 存在至少一个分组表，列头为 `| # | 约束 | 校验 | 来源 |`
  2. 编号格式为 H<数字>，全表唯一
  3. 「校验」列非空，且为 `人工:...` 或引用了 scripts/make.sh 里真实存在的目标
  4. 「来源」列非空；提到 `docs/` 下文件时必须存在
  5. 正文里出现的 `H<n>` 引用都能找到定义

用法：python3 scripts/check_constraints.py [--quiet]
退出码：0 通过 / 1 有问题
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
LEDGER = "docs/CONSTRAINTS.md"
MAKE_SH = "scripts/make.sh"
ID_RE = re.compile(r"^H\d+$")
NOISE = {"-", "—", "n/a", "N/A"}

problems: list[str] = []


def read(rel: str) -> str | None:
    path = ROOT / rel
    if not path.exists():
        problems.append(f"缺少文件 {rel}")
        return None
    return path.read_text(encoding="utf-8")


def make_targets(text: str) -> set[str]:
    """从 case 分支里取出目标集合（允许 `b|build)` 这种别名）。"""
    targets: set[str] = set()
    for match in re.finditer(r"(?m)^\s*([a-zA-Z0-9_|)\s-]+)\)\s*cmd_", text):
        for part in match.group(1).split("|"):
            name = part.strip()
            if name:
                targets.add(name)
    return targets


def cells_of(line: str) -> list[str]:
    # 单元格常带 markdown 反引号，比对前一律剥掉，否则同一份台账会因为
    # 写不写反引号而在门禁上表现不同。
    raw = line.strip()
    raw = raw.removeprefix("|").removesuffix("|")
    return [cell.strip().replace("`", "") for cell in raw.split("|")]


def main() -> int:
    quiet = "--quiet" in sys.argv[1:]
    log = (lambda msg: None) if quiet else print

    ledger = read(LEDGER)
    make_script = read(MAKE_SH) or ""
    targets = make_targets(make_script)

    if ledger is not None:
        defined: set[str] = set()
        seen: dict[str, int] = {}
        tables = 0
        rows = 0

        for raw in ledger.splitlines():
            line = raw.strip()
            if not line.startswith("|"):
                continue
            cells = cells_of(line)

            if cells[0] == "#" and len(cells) >= 4:
                tables += 1
                if cells[1:4] != ["约束", "校验", "来源"]:
                    problems.append(
                        f"{LEDGER}: 分组表列头应为「| # | 约束 | 校验 | 来源 |」，实际为「{line}」"
                    )
                continue

            if all(re.fullmatch(r":?-{3,}:?", cell) for cell in cells):
                continue
            if not ID_RE.match(cells[0]):
                continue

            rows += 1
            ident, rule, check, source = cells[0], cells[1], cells[2], cells[3] if len(cells) > 3 else ""
            seen[ident] = seen.get(ident, 0) + 1
            defined.add(ident)

            if not rule or rule in NOISE:
                problems.append(f"{ident}: 「约束」列为空")
            if not check or check in NOISE:
                problems.append(f"{ident}: 「校验」列为空——没有校验手段的约束无法被守住")
            elif not check.startswith("人工:"):
                found = re.findall(r"make\s+([a-zA-Z0-9_-]+)", check)
                if not found:
                    problems.append(
                        f"{ident}: 「校验」列既不是「人工:…」也没有 make 命令，收到「{check}」"
                    )
                for target in found:
                    if target not in targets:
                        problems.append(
                            f"{ident}: 校验引用了不存在的 make 目标 `{target}`（{MAKE_SH} 里没有）"
                        )

            if not source or source in NOISE:
                problems.append(f"{ident}: 「来源」列为空")
            else:
                for match in re.finditer(r"(docs/[^\s`）)，,]+)", source):
                    rel = match.group(1).rstrip("。；;")
                    if not (ROOT / rel).exists():
                        problems.append(f"{ident}: 来源引用了不存在的文件 {rel}")

        if tables == 0:
            problems.append(f"{LEDGER}: 没有找到任何分组表（列头应为 | # | 约束 | 校验 | 来源 |）")
        if rows == 0:
            problems.append(f"{LEDGER}: 没有解析到任何约束条目")

        for ident, times in seen.items():
            if times > 1:
                problems.append(f"{ident}: 编号重复出现 {times} 次（编号必须全表唯一）")

        # 正文里引用的 H# 必须在台账内有定义；「已删除」段允许提及旧编号。
        deleted = ledger.find("## 已删除")
        body = ledger if deleted == -1 else ledger[:deleted]
        for match in re.finditer(r"\bH(\d+)\b", body):
            ident = f"H{match.group(1)}"
            if ident not in defined:
                problems.append(f"正文引用了未定义的 {ident}（若已删除，请把引用一并清掉）")

        log(f"台账: {tables} 个分组表 / {rows} 条约束 / {len(defined)} 个唯一编号")

    if problems:
        for problem in problems:
            print(f"[fail] {problem}")
        return 1

    log("硬约束台账校验通过。")
    return 0


if __name__ == "__main__":
    sys.exit(main())