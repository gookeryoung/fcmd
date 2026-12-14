#!/bin/sh
# 校验 dist/ 里 wheel 的平台标签。
#
# 为什么要单独一步：标签由构建主机的 libc / 架构决定，错了不会在构建时报错，
# 只会在用户 `pip install` 时变成「找不到匹配版本」。发版流水线应当场红。
#
# 用法：sh scripts/ci/check-wheel-tag.sh <标签子串>
#   例：manylinux_2_34_x86_64 / manylinux_2_34_aarch64 / musllinux_1_2_x86_64
set -eu

cd "$(dirname "$0")/../.."

expected=${1:-}
if [ -z "$expected" ]; then
  echo "用法: check-wheel-tag.sh <期望的 wheel 平台标签子串>" >&2
  exit 2
fi

wheels=$(find dist -maxdepth 1 -type f -name '*.whl' | sort)
count=$(printf '%s\n' "$wheels" | grep -c . || true)
if [ "$count" -ne 1 ]; then
  echo "dist/ 里应有且只有一个 wheel，实际 $count 个：" >&2
  printf '%s\n' "$wheels" >&2
  exit 1
fi

case "$wheels" in
  *"$expected"*)
    echo "wheel 标签 OK：$(basename "$wheels")"
    ;;
  *)
    echo "wheel 标签不符：期望含 $expected，实际 $(basename "$wheels")" >&2
    exit 1
    ;;
esac