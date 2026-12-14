#!/bin/sh
# 路由事实：把「这次构建到底改了什么」打进日志，供事后解释某条流水线为何跳过。
#
# 只留证据，不做判定；环境变量缺失时降级为「按 HEAD 猜」，任何失败都不能让构建变红。
set -eu

cd "$(dirname "$0")/../.." || exit 0

echo "事件=${CNB_EVENT:-未知} 分支=${CNB_BRANCH:-未知} 提交=${CNB_SHA:-未知}"

base="${CNB_BEFORE_SHA:-}"
if [ -z "$base" ]; then
  base=$(git rev-parse HEAD~1 2>/dev/null || true)
fi
echo "区间=${base:-无}..HEAD"

if [ -z "$base" ] || ! git rev-parse "$base" > /dev/null 2>&1; then
  git show --pretty=format: --name-only HEAD 2>/dev/null | head -n 60 || true
  exit 0
fi

git diff --name-only "$base" HEAD 2>/dev/null | head -n 60 || true
count=$(git diff --name-only "$base" HEAD 2>/dev/null | wc -l | tr -d ' ')
echo "改动文件数 ${count:-未知}（清单最多打印 60 行）"