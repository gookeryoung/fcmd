#!/bin/sh
# 分发门禁（L3）：准备解释器 → 静态检查 PyO3 crate → 构建 wheel → 四路冒烟。
#
# 单独成脚本的原因见 .cnb.yml 顶部：CNB 会把同一 stage 的多个 script 项拼成一段 shell。
set -eu

cd "$(dirname "$0")/../.."

if ! command -v uv >/dev/null 2>&1; then
  echo "安装 uv…"
  curl -LsSf https://astral.sh/uv/install.sh | sh
  PATH="$HOME/.local/bin:$PATH"
  export PATH
fi
uv --version

# 解释器版本固定，避免「今天 3.13、明天 3.14」导致的 wheel 差异。
PY=$(uv python find 3.13 2>/dev/null || true)
if [ -z "$PY" ]; then
  uv python install 3.13
  PY=$(uv python find 3.13)
fi
echo "解释器：$PY"
PYO3_PYTHON="$PY"
export PYO3_PYTHON

cargo clippy -p crab-py --all-targets -- -D warnings
sh scripts/ci/build-wheel.sh
sh scripts/ci/wheel-smoke.sh