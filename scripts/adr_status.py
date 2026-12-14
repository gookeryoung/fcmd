#!/usr/bin/env python3
"""ADR 未落地项一览：只读、不改文件。

与 check_adr.py 的分工：
  check_adr.py 负责「已落地」可证伪（路径存在、提交号非空），是门禁；
  本脚本负责「还差什么」一眼可见，是给人和 agent 看的视图。
  格式以 check_adr.py 为准：解析同样的 | 期 | 状态 | 代码落点 | 测试 | 提交 | 表。

用法：python3 scripts/adr_status.py
退出码：0（只读视图，不参与门禁；ADR 格式问题由 make adr-check 报）
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ADR_DIR = ROOT / "docs/adr"
SKIP = {"README.md", "TEMPLATE.md"}
# 未落地 = 未开始 + 进行中；已落地与未采用都不算「还差什么」。
PENDING = {"未开始", "进行中"}


def cells_of(line: str) -> list[str]:
    raw = line.strip().removeprefix("|").removesuffix("|")
    return [cell.strip().replace("`", "").replace("**", "") for cell in raw.split("|")]


def section(text: str, heading: str) -> str | None:
    """取两个二级标题之间的正文。"""
    match = re.search(rf"(?m)^##\s+{heading}.*$", text)
    if not match:
        return None
    rest = text[match.end() :]
    following = re.search(r"(?m)^##\s+", rest)
    return rest[: following.start()] if following else rest


def main() -> int:
    files = (
        sorted(
            path
            for path in ADR_DIR.iterdir()
            if path.suffix == ".md" and path.name not in SKIP
        )
        if ADR_DIR.exists()
        else []
    )

    pending: list[tuple[str, str, str, list[tuple[str, str, str]], int]] = []
    landed_count = 0
    dropped_count = 0

    for path in files:
        text = path.read_text(encoding="utf-8")
        title_match = re.search(r"(?m)^#\s+ADR\s+\d+[:：]\s*(.+)$", text) or re.search(
            r"(?m)^#\s+(.+)$", text
        )
        title = title_match.group(1).strip() if title_match else path.name
        status_match = re.search(r"(?m)^Status:\s*(\w+)", text)
        status = status_match.group(1) if status_match else "?"

        land = section(text, "落地状态")
        if land is None:
            continue

        rows: list[tuple[str, str, str]] = []
        for raw in land.splitlines():
            line = raw.strip()
            if not line.startswith("|"):
                continue
            cells = cells_of(line)
            if len(cells) < 2 or re.fullmatch(r"-{3,}", cells[0]) or cells[0] == "期":
                continue
            rows.append((cells[0], cells[1], cells[2] if len(cells) > 2 else ""))

        for _, state, _ in rows:
            if state == "已落地":
                landed_count += 1
            elif state == "未采用":
                dropped_count += 1

        # 进行中排在未开始前面：正在做的比还没排期的更该先看到。
        open_rows = [row for row in rows if row[1] in PENDING]
        open_rows.sort(key=lambda row: 0 if row[1] == "进行中" else 1)
        if open_rows:
            pending.append((path.name, title, status, open_rows, len(rows)))

    if not pending:
        print(
            f"没有未落地的 ADR 项（{len(files)} 份 ADR，"
            f"{landed_count} 期已落地、{dropped_count} 期未采用）。"
        )
        return 0

    for index, (name, title, status, open_rows, total) in enumerate(pending):
        if index:
            print()
        print(f"{name}  {title}  [{status}]  已收口 {total - len(open_rows)}/{total} 期")
        for phase, state, code in open_rows:
            # 只留落点的开头：完整清单在 ADR 表里，这里追求一眼能扫完。
            display = code if code and code != "—" else ""
            if len(display) > 72:
                display = f"{display[:72]}…"
            suffix = f"  — {display}" if display else ""
            print(f"  {state}  {phase}{suffix}")

    in_progress = sum(1 for _, _, _, rows, _ in pending for row in rows if row[1] == "进行中")
    not_started = sum(1 for _, _, _, rows, _ in pending for row in rows if row[1] == "未开始")
    print(
        f"\n未落地 {in_progress + not_started} 项"
        f"（进行中 {in_progress} / 未开始 {not_started}），"
        f"涉及 {len(pending)}/{len(files)} 份 ADR；"
        f"{landed_count} 期已落地、{dropped_count} 期未采用。"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())