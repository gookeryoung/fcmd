#!/bin/sh
# wheel 冒烟：证明「uvx 装得上、跑得动、和二进制同源」。
#
# 这是本项目唯一的 L3 门禁（AGENTS.md §3.2）：改 pyproject / crab-py / python/ 后
# 必须跑。四条路径都要覆盖，少一条就可能出现「uvx 能跑但 python -m 挂」。
set -eu

cd "$(dirname "$0")/../.."

WHL=$(ls -t dist/*.whl 2>/dev/null | head -n 1 || true)
[ -n "$WHL" ] || { echo "dist/ 里没有 wheel，先跑 scripts/ci/build-wheel.sh" >&2; exit 1; }
WHL="./$WHL"

command -v uv >/dev/null 2>&1 || { echo "缺少 uv，无法验证 uvx 路径" >&2; exit 1; }

echo "== 1/4 uvx --version"
uvx --refresh --from "$WHL" crab --version

echo "== 2/4 uvx tools --json"
uvx --refresh --from "$WHL" crab tools --json |
  uv run --no-project python -c 'import json,sys; d=json.load(sys.stdin); assert d["ok"] and d["tool"]=="tools", d'

echo "== 3/4 python -m crab"
uv run --no-project --with "$WHL" python -m crab --version

echo "== 4/4 import crab"
uv run --no-project --with "$WHL" python -c 'import crab; print("import crab OK", crab.__version__)'

echo "wheel 冒烟通过。"