#!/bin/sh
# 构建 abi3 wheel。PyO3 的构建期需要知道解释器位置：
# - 有 uv 时用 uv 管理的 Python（版本可复现，不依赖 runner 预装了什么）；
# - 否则退回 python3 / python。
#
# 产物在 dist/，文件名形如 fcmd-0.1.0-cp39-abi3-linux_x86_64.whl。
set -eu

cd "$(dirname "$0")/../.."
mkdir -p dist
# 清掉旧 wheel：不同 abi3 tag 的旧产物混在 dist 里会被一起校验/上传。
rm -f dist/*.whl

if command -v uv >/dev/null 2>&1; then
  PY=$(uv python find 2>/dev/null || true)
  if [ -z "$PY" ]; then
    echo "uv 没有可用解释器，安装 3.13…"
    uv python install 3.13
    PY=$(uv python find 3.13)
  fi
  echo "解释器：$PY"
  PYO3_PYTHON="$PY" uvx --from 'maturin>=1.9,<2.0' maturin build --release --features full --out dist
else
  maturin build --release --features full --out dist
fi

ls -lh dist/*.whl