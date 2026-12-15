#!/bin/sh
# 分发门禁（L3）：准备解释器 → 静态检查 PyO3 crate → 构建 wheel → 标签断言 → 四路安装 + 同源对照。
#
# 单独成脚本的原因见 .cnb.yml 顶部：CNB 会把同一 stage 的多个 script 项拼成一段 shell。
#
# 用法：sh scripts/ci/ci-python.sh [<期望的 wheel 平台标签>]
#   release-linux   → manylinux_2_34_x86_64
#   release-aarch64 → manylinux_2_34_aarch64
#   不带参数时只构建与冒烟，不校验标签（PR 的分发门禁走这条路径）。
set -eu

cd "$(dirname "$0")/../.."

expected=${1:-}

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

cargo clippy -p fcmd-py --all-targets -- -D warnings
compat=""
case "$expected" in
  musllinux_1_2_*) compat=musllinux_1_2 ;;
esac
if [ -n "$expected" ] && [ -n "$compat" ]; then
  cargo run --quiet --release -p fcmd-cli -- release --ci wheel \
    --compatibility "$compat" --expected "$expected"
elif [ -n "$expected" ]; then
  cargo run --quiet --release -p fcmd-cli -- release --ci wheel --expected "$expected"
else
  cargo run --quiet --release -p fcmd-cli -- release --ci wheel
fi
sh scripts/ci/wheel-smoke.sh