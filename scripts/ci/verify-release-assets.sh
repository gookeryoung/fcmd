#!/bin/sh
# 发版门禁：上传后回查 Release 附件清单。
#
# 背景：附件上传插件对不存在的路径只告警不失败，流水线仍然绿，Release 却少包。
# 这里至少要求三件事：校验文件在、发布说明在、至少一个 wheel 在。
set -eu

cd "$(dirname "$0")/../.."

API=${CNB_API_ENDPOINT:-https://api.cnb.cool}
REPO=${CNB_REPO_SLUG_LOWERCASE:-$CNB_REPO_SLUG}
TAG=${CNB_BRANCH}

command -v curl >/dev/null 2>&1 || apk add --no-cache curl >/dev/null

json=$(curl -fsS \
  -H "Authorization: Bearer ${CNB_TOKEN}" \
  -H "Accept: application/json" \
  "$API/$REPO/-/releases/tags/$TAG")

missing=0
for name in "SHA256SUMS.txt" "RELEASE_NOTES.md"; do
  if ! printf '%s' "$json" | grep -Eq "\"name\"[[:space:]]*:[[:space:]]*\"$name\""; then
    echo "missing release asset: $name" >&2
    missing=1
  fi
done

if ! printf '%s' "$json" | grep -Eq '"name"[[:space:]]*:[[:space:]]*"[^"]+\.whl"'; then
  echo "missing release asset: *.whl" >&2
  missing=1
fi

if [ "$missing" -ne 0 ]; then
  echo "release $TAG is incomplete" >&2
  exit 1
fi

echo "release $TAG assets OK（校验文件 + 说明 + 至少一个 wheel）"