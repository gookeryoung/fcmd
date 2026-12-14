#!/usr/bin/env python3
"""ADR 落地状态校验：把「已落地」从一句自我声明变成可证伪的断言。

为什么需要它：
  规格书与 ADR 的失效方式不是「写得不准」，而是「悄悄漂掉」——
  代码已经改了、删了、或压根没写，而落地表还停在「已落地」。
  这种文档比没有文档更危险，因为它会让人停止核实。

校验项（任一不满足即退出 1）：
  1. Status 只能是 Proposed / Accepted / Implemented（作废的 ADR 应删除）
  2. 存在「## 落地状态」小节，且表头为 | 期 | 状态 | 代码落点 | 测试 | 提交 |
  3. 「状态」只能是 未开始 / 进行中 / 已落地 / 未采用
  4. 标「已落地」的期：代码落点里的路径必须真实存在
  5. 标「已落地」的期：「提交」列必须填 commit sha
  6. Status=Implemented 时不允许存在「进行中」的期
  7. 全部期都已落地 / 未采用时，Status 应为 Implemented（否则告警）
  8. 存在「## 交接」小节，且有「当前阶段」与「下一步」

用法：python3 scripts/check_adr.py [--quiet]
退出码：0 通过 / 1 有问题
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ADR_DIR = ROOT / "docs/adr"
SKIP = {"README.md", "TEMPLATE.md"}

VALID_STATUS = {"Proposed", "Accepted", "Implemented"}
RETIRED_STATUS = {"Superseded", "Deprecated"}
VALID_PHASE = {"未开始", "进行中", "已落地", "未采用"}

problems: list[str] = []
warnings: list[str] = []


def fail(name: str, message: str) -> None:
    problems.append(f"{name}: {message}")


def warn(name: str, message: str) -> None:
    warnings.append(f"{name}: {message}")


def cells_of(line: str) -> list[str]:
    raw = line.strip().removeprefix("|").removesuffix("|")
    return [cell.strip().replace("`", "").replace("**", "") for cell in raw.split("|")]


def section(text: str, heading: str) -> str | None:
    match = re.search(rf"(?m)^##\s+{heading}.*$", text)
    if not match:
        return None
    rest = text[match.end() :]
    following = re.search(r"(?m)^##\s+", rest)
    return rest[: following.start()] if following else rest


def main() -> int:
    quiet = "--quiet" in sys.argv[1:]
    log = (lambda message: None) if quiet else print

    if not ADR_DIR.exists():
        print("没有 docs/adr 目录，跳过。")
        return 0

    files = [path for path in sorted(ADR_DIR.iterdir()) if path.suffix == ".md" and path.name not in SKIP]
    checked = 0

    for path in files:
        rel = f"docs/adr/{path.name}"
        text = path.read_text(encoding="utf-8")

        status_match = re.search(r"(?m)^Status:\s*(\w+)", text)
        status = None
        if not status_match:
            fail(rel, "缺少 Status 行")
        else:
            status = status_match.group(1)
            if status in RETIRED_STATUS:
                fail(rel, f"Status={status}：作废的 ADR 应直接删除，不保留")
            elif status not in VALID_STATUS:
                fail(rel, f"Status={status} 不合法（只允许 Proposed / Accepted / Implemented）")

        land = section(text, "落地状态")
        if land is None:
            fail(rel, "缺少「## 落地状态」小节")
            continue

        rows: list[list[str]] = []
        saw_header = False
        for raw in land.splitlines():
            line = raw.strip()
            if not line.startswith("|"):
                continue
            cells = cells_of(line)
            if re.fullmatch(r"-{3,}", cells[0]):
                continue
            if cells[0] == "期":
                saw_header = True
                if len(cells) < 5 or cells[1:5] != ["状态", "代码落点", "测试", "提交"]:
                    fail(rel, "落地状态表头应为 | 期 | 状态 | 代码落点 | 测试 | 提交 |")
                continue
            rows.append(cells)

        if not saw_header:
            fail(rel, "落地状态表缺表头（| 期 | 状态 | 代码落点 | 测试 | 提交 |）")
            continue
        if not rows:
            fail(rel, "落地状态表没有任何期")

        has_in_progress = False

        for row in rows:
            phase, state = row[0], row[1]
            code = row[2] if len(row) > 2 else ""
            commit = row[4] if len(row) > 4 else ""

            if state not in VALID_PHASE:
                fail(rel, f"{phase}: 状态「{state}」不合法（只允许 未开始 / 进行中 / 已落地 / 未采用）")
                continue
            if state == "进行中":
                has_in_progress = True

            if state == "已落地":
                checked += 1
                paths = [
                    found
                    for found in re.findall(
                        r"([A-Za-z0-9_./-]+\.(?:rs|toml|py|md|yml|yaml|sh|ps1|json|lock))", code
                    )
                    if "/" in found
                ]
                if not paths:
                    fail(rel, f"{phase}: 已落地但代码落点里没有可校验的路径")
                for candidate in paths:
                    if not (ROOT / candidate).exists():
                        fail(rel, f"{phase}: 代码落点不存在 {candidate}")
                if not commit or commit in {"—", "-"}:
                    fail(rel, f"{phase}: 已落地但「提交」列为空，应填 commit sha")

        if status == "Implemented" and has_in_progress:
            fail(rel, "Status=Implemented 但仍有「进行中」的期")
        all_done = bool(rows) and all(row[1] in {"已落地", "未采用"} for row in rows)
        if status == "Accepted" and all_done:
            warn(rel, "全部期已落地或未采用，但 Status 仍是 Accepted，考虑改为 Implemented")
        if status == "Proposed" and any(row[1] == "已落地" for row in rows):
            warn(rel, "Status=Proposed 但已有「已落地」的期")

        handover = section(text, "交接")
        if handover is None:
            fail(rel, "缺少「## 交接」小节")
        else:
            if "当前阶段" not in handover:
                fail(rel, "交接小节缺「当前阶段」")
            if "下一步" not in handover:
                fail(rel, "交接小节缺「下一步」")

    log(f"ADR 落地校验: {len(files)} 份 ADR / {checked} 个「已落地」期")

    if warnings and not quiet:
        for message in warnings:
            print(f"[warn] {message}")
    if problems:
        for message in problems:
            print(f"[fail] {message}")
        return 1

    log("ADR 落地校验通过。")
    return 0


if __name__ == "__main__":
    sys.exit(main())