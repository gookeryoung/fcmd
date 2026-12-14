#!/bin/sh
# 治理门禁：硬约束台账 + 文档质量（两条都是秒级的纯 Python 检查）。
#
# ADR 落地状态不在这里：它由 `fcmd adr check` 负责（make adr-check / CI 的 adr 流水线），
# 规则只有一份实现，不再走 Python（ADR 0015）。
#
# 放在脚本里而不是 .cnb.yml 的 shell 片段：CNB Runner 会把同一 stage 的多个 script
# 项拼进一段 shell，跨项的 `&&` 拼接会报 `sh: N: Syntax error: "&&" unexpected`。
set -eu

cd "$(dirname "$0")/../.."

if command -v python3 >/dev/null 2>&1 && python3 -c "import sys" >/dev/null 2>&1; then
  PY=python3
elif command -v python >/dev/null 2>&1 && python -c "import sys" >/dev/null 2>&1; then
  PY=python
elif command -v uv >/dev/null 2>&1; then
  PY="uv run --no-project python"
else
  echo "缺少可用的 python3（或用 uv 提供解释器）" >&2
  exit 1
fi

# $PY 可能含空格（uv run --no-project python），这里故意不加引号。
$PY scripts/check_constraints.py
$PY scripts/check_docs.py