#!/bin/sh
# 把当前 tag 的发布说明复制成 RELEASE_NOTES.md，供 git:release 当作描述。
set -eu

cd "$(dirname "$0")/../.."

NOTES="docs/releases/${CNB_BRANCH}.md"
[ -f "$NOTES" ] || { echo "missing release notes: $NOTES" >&2; exit 1; }
cp "$NOTES" RELEASE_NOTES.md
cat RELEASE_NOTES.md