#!/bin/sh
# 默认构建（full）里应当出现在 `fcmd tools` 中的工具名，一行一个、已排序。
#
# 唯一真实来源是 crates/fcmd-cli/Cargo.toml：`full` feature 列表里的每个 `tool-<名字>`
# 对应一个子命令（`tools` 由占位的 `tool-tools` 带出），再加上没有 feature 开关、
# 始终编译的 `adr` / `bump` / `release` / `info` / `schema`（S0002）。脚本里不再手抄一份名单：
# v0.5.0 发版就是因为 wheel 冒烟里抄漏了新增的 `check`，L3 门禁红在 tag 上。
#
# 用法：sh scripts/ci/expected-tools.sh
set -eu

cd "$(dirname "$0")/../.."

manifest=crates/fcmd-cli/Cargo.toml
[ -f "$manifest" ] || {
  echo "找不到 $manifest" >&2
  exit 1
}

{
  # `full = [` 到 `]` 之间的 `"tool-xxx",`，去掉前缀就是子命令名。
  sed -n '/^full = \[/,/^\]/p' "$manifest" |
    sed -n 's/^[[:space:]]*"tool-\([a-z0-9-]*\)",\{0,1\}[[:space:]]*$/\1/p'
  # 没有 feature 开关、始终编译的命令。
  printf '%s\n' adr bump info release schema
} | sort -u