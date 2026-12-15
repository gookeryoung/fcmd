#!/bin/sh
# 确保当前镜像里有 curl：`fcmd release --ci wait` / `verify-release` 用它调 CNB API。
#
# Alpine 基础镜像不带 curl。收进 CLI 之前，wait-release.sh / verify-release-assets.sh
# 自己带 `command -v curl || apk add --no-cache curl` 兜底；那批脚本删掉后兜底没了，
# musllinux 流水线就在 wait-release 上红（v0.5.0，cnb-qhh-1k9sraro9）。
# 有 curl 的镜像（bookworm / python-slim）什么都不做。
set -eu

if command -v curl >/dev/null 2>&1; then
  exit 0
fi

if command -v apk >/dev/null 2>&1; then
  apk add --no-cache curl >/dev/null
  exit 0
fi

echo "镜像里没有 curl：fcmd release --ci 访问 CNB API 需要它" >&2
exit 1
