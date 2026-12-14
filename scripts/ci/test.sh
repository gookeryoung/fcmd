#!/bin/sh
# PR / push 的测试入口。单独成脚本是为了避开 CNB Runner 对同一 stage
# 多个 script 项的拼接限制（见 .cnb.yml 顶部约定）。
set -eu

cd "$(dirname "$0")/../.."

cargo test -p crab-core -p crab-cli