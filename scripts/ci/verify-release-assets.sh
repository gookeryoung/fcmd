#!/bin/sh
# 发版门禁：上传后回查 Release 附件清单。
#
# 背景：附件上传插件对不存在的路径只告警不失败，流水线仍然绿，Release 却少包。
#
# 用法：
#   sh scripts/ci/verify-release-assets.sh
#     不带参数（release-linux）：要求 SHA256SUMS.txt、RELEASE_NOTES.md 与任意 wheel。
#   sh scripts/ci/verify-release-assets.sh <wheel 标签子串> <校验文件名>
#     （release-aarch64 / release-musllinux）：只要求本平台的 wheel 与本平台校验文件。
#     发布说明由 release-linux 负责，这两条流水线可能先于它上传完，不能在这里要求。
set -eu

cd "$(dirname "$0")/../.."

expected=${1:-}
sums=${2:-SHA256SUMS.txt}
if [ -n "$expected" ] && [ -z "${2:-}" ]; then
  echo "用法: verify-release-assets.sh [<wheel 标签子串> <校验文件名>]" >&2
  exit 2
fi

API=${CNB_API_ENDPOINT:-https://api.cnb.cool}
REPO=${CNB_REPO_SLUG_LOWERCASE:-${CNB_REPO_SLUG:-}}
TAG=${CNB_BRANCH:-}
[ -n "$REPO" ] || { echo "缺少 CNB_REPO_SLUG" >&2; exit 1; }
[ -n "$TAG" ] || { echo "缺少 CNB_BRANCH（tag 名）" >&2; exit 1; }

command -v curl >/dev/null 2>&1 || apk add --no-cache curl >/dev/null

json=$(curl -fsS \
  -H "Authorization: Bearer ${CNB_TOKEN}" \
  -H "Accept: application/json" \
  "$API/$REPO/-/releases/tags/$TAG")

missing=0
if ! printf '%s' "$json" | grep -Eq "\"name\"[[:space:]]*:[[:space:]]*\"$sums\""; then
  echo "missing release asset: $sums" >&2
  missing=1
fi

if [ -n "$expected" ]; then
  if ! printf '%s' "$json" |
    grep -Eq "\"name\"[[:space:]]*:[[:space:]]*\"[^\"]*${expected}[^\"]*\.whl\""; then
    echo "missing release asset: *${expected}*.whl" >&2
    missing=1
  fi
else
  if ! printf '%s' "$json" | grep -Eq '"name"[[:space:]]*:[[:space:]]*"[^"]+\.whl"'; then
    echo "missing release asset: *.whl" >&2
    missing=1
  fi
  if ! printf '%s' "$json" |
    grep -Eq '"name"[[:space:]]*:[[:space:]]*"RELEASE_NOTES\.md"'; then
    echo "missing release asset: RELEASE_NOTES.md" >&2
    missing=1
  fi
  # ADR 0014 P0：Linux 独立二进制 + 校验文件的签名必须一起在 Release 里。
  if ! printf '%s' "$json" |
    grep -Eq '"name"[[:space:]]*:[[:space:]]*"[^"]*x86_64-unknown-linux-gnu\.tar\.gz"'; then
    echo "missing release asset: *x86_64-unknown-linux-gnu.tar.gz" >&2
    missing=1
  fi
  if ! printf '%s' "$json" |
    grep -Eq '"name"[[:space:]]*:[[:space:]]*"SHA256SUMS\.txt\.minisig"'; then
    echo "missing release asset: SHA256SUMS.txt.minisig" >&2
    missing=1
  fi
fi

if [ "$missing" -ne 0 ]; then
  echo "release $TAG is incomplete" >&2
  exit 1
fi

if [ -n "$expected" ]; then
  echo "release $TAG assets OK（$sums + *$expected*.whl）"
else
  echo "release $TAG assets OK（wheel + Linux 二进制 + 校验文件/签名 + 说明）"
fi