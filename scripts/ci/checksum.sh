#!/bin/sh
# 为发版产物生成校验文件。
# 覆盖 dist/ 下会随 Release 发布的文件（wheel + sdist + 独立二进制归档），不含校验文件自身。
#
# 用法：sh scripts/ci/checksum.sh [输出文件名]
#   release-linux        → SHA256SUMS.txt（Linux 二进制 + wheel + sdist）
#   release-aarch64      → SHA256SUMS-aarch64.txt
#   release-musllinux    → SHA256SUMS-musllinux.txt
#   维护者 Windows 机器  → SHA256SUMS-windows.txt（zip + win_amd64 wheel）
# 各平台各写一份：同名文件传进同一个 Release 会被覆盖，只剩最后一组校验值。
set -eu

cd "$(dirname "$0")/../.."

out=${1:-SHA256SUMS.txt}

[ -d dist ] || { echo "缺少 dist/" >&2; exit 1; }

files=$(find dist -maxdepth 1 -type f \( -name '*.whl' -o -name '*.tar.gz' -o -name '*.zip' \) | sort)
[ -n "$files" ] || { echo "dist/ 里没有可发布产物" >&2; exit 1; }

# shellcheck disable=SC2086
sha256sum $files | sed 's#dist/##' > "$out"
cat "$out"