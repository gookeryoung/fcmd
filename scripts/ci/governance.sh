#!/bin/sh
# 治理门禁：文档质量 + 硬约束台账 + ADR 落地表，唯一实现是 `fcmd check`（ADR 0020）。
# ADR 规则仍住在 crates/fcmd-cli/src/tools/repo/adr/mod.rs（ADR 0015），`fcmd adr check` 与
# `fcmd check adr` 走同一份实现，只是出口形状不同；需要 Rust 工具链，因此本脚本
# 不进 pre-commit（钩子里编译会把提交拖到分钟级，逼人用 --no-verify），
# 由 make check-fast 与 CI 负责。
#
# 放在脚本里而不是 .cnb.yml 的 shell 片段：CNB Runner 会把同一 stage 的多个 script
# 项拼进一段 shell，跨项的 `&&` 拼接会报 `sh: N: Syntax error: "&&" unexpected`。
set -eu

cd "$(dirname "$0")/../.."

if ! command -v cargo >/dev/null 2>&1; then
  echo "缺少 cargo：治理门禁由 fcmd check 提供，需要 Rust 工具链（ADR 0020）" >&2
  exit 1
fi

# 10 分钟预算：冷启动编译 fcmd 通常 1~4 分钟；卡在依赖下载或编译锁时不拖满 stage 超时。
budget=${FCMD_CI_GOVERNANCE_TIMEOUT:-600}
sh scripts/ci/run-timed.sh "fcmd check（治理门禁）" "$budget" \
  cargo run --quiet -p fcmd-cli -- check