#!/bin/sh
# 带超时预算的命令包装：CI 里一条命令卡在网络上时，按预算尽快失败，而不是等整段
# stage 超时（25~40 分钟）继续占用构建机；顺带打出开始/结束耗时，日志里能看出卡在哪一步。
#
# 用法：sh scripts/ci/run-timed.sh <标签> <秒数> <命令> [参数...]
#
# 进度行全部写 stderr，保证调用方把 stdout 重定向到文件（如 tools --json）时不被污染。
# 没有 timeout 命令的环境（极少见）退化为直接执行，不改变行为。
set -eu

label=$1
budget=$2
shift 2

start=$(date +%s)
echo "==> $label（预算 ${budget}s）" >&2

if command -v timeout >/dev/null 2>&1; then
  set +e
  timeout "$budget" "$@"
  rc=$?
  set -e
else
  set +e
  "$@"
  rc=$?
  set -e
fi

elapsed=$(( $(date +%s) - start ))

# GNU timeout 超时退出 124；部分 busybox 版本发 TERM 后返回 143。
if [ "$rc" -eq 124 ] || { [ "$rc" -eq 143 ] && [ "$elapsed" -ge "$budget" ]; }; then
  echo "[超时] $label 超过 ${budget}s 仍未完成，已终止（耗时 ${elapsed}s）" >&2
  exit 124
fi
if [ "$rc" -ne 0 ]; then
  echo "[失败] $label 退出码 $rc（耗时 ${elapsed}s）" >&2
  exit "$rc"
fi
echo "<== $label 通过（耗时 ${elapsed}s）" >&2