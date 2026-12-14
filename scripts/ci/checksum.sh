#!/bin/sh
# 为发版产物生成 SHA256SUMS.txt。
# 只覆盖 dist/ 下会随 Release 发布的文件（wheel + sdist），不含校验文件自身。
set -eu

cd "$(dirname "$0")/../.."

[ -d dist ] || { echo "缺少 dist/" >&2; exit 1; }

files=$(find dist -maxdepth 1 -type f \( -name '*.whl' -o -name '*.tar.gz' \) | sort)
[ -n "$files" ] || { echo "dist/ 里没有可发布产物" >&2; exit 1; }

# shellcheck disable=SC2086
sha256sum $files | sed 's#dist/##' > SHA256SUMS.txt
cat SHA256SUMS.txt