#!/bin/sh
# 等本 tag 的 CNB Release 出现，再让 aarch64 / musllinux 流水线上传附件。
#
# 三条 tag 流水线并行，Release 由 release-linux 的 create-release 创建；
# 另外两条先跑完时直接上传会 404，所以在附件步骤前轮询。
# 超时按 30 分钟设：release-linux 的 gate + wheel + sdist 通常远小于它。
set -eu

API=${CNB_API_ENDPOINT:-https://api.cnb.cool}
REPO=${CNB_REPO_SLUG_LOWERCASE:-${CNB_REPO_SLUG:-}}
TAG=${CNB_BRANCH:-}
TIMEOUT=${RELEASE_WAIT_SECONDS:-1800}
TOKEN=${CNB_TOKEN:-}

[ -n "$REPO" ] || { echo "缺少 CNB_REPO_SLUG" >&2; exit 1; }
[ -n "$TAG" ] || { echo "缺少 CNB_BRANCH（tag 名）" >&2; exit 1; }

command -v curl >/dev/null 2>&1 || apk add --no-cache curl >/dev/null

deadline=$(( $(date +%s) + TIMEOUT ))
while :; do
  if curl -fsS -o /dev/null \
    -H "Authorization: Bearer ${TOKEN}" \
    -H "Accept: application/json" \
    "$API/$REPO/-/releases/tags/$TAG"; then
    echo "release $TAG 已就绪，可以上传附件"
    exit 0
  fi
  if [ "$(date +%s)" -ge "$deadline" ]; then
    echo "等待 release $TAG 超时（${TIMEOUT}s）：先确认 release-linux 是否失败" >&2
    exit 1
  fi
  sleep 15
done