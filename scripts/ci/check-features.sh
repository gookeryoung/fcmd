#!/bin/sh
# 工具级 feature 矩阵（ADR 0014 P1）。
#
# 证明三件事：
#   1. 默认 full 构建仍含全部工具（裁剪是增量能力，不改变现有行为）；
#   2. 最小构建 / 零工具构建都能编译，`fcmd tools` 只列编译集（I4）；
#   3. 单个工具开关能独立成立，说明模块、Commands、registry 三处 cfg 对齐。
#
# 用法：sh scripts/ci/check-features.sh
set -eu

cd "$(dirname "$0")/../.."

tmp=$(mktemp -d 2>/dev/null || mktemp -d -t fcmd-features)
trap 'rm -rf "$tmp"' EXIT HUP INT TERM

fail() {
  echo "[失败] $*" >&2
  exit 1
}

# JSON 是 compact 输出：`"name":"hash"`，直接按字节找即可。
assert_tools() {
  file=$1
  shift
  for tool in "$@"; do
    grep -q "\"name\":\"$tool\"" "$file" ||
      fail "索引里缺少 $tool：$(cat "$file")"
  done
}

assert_absent() {
  file=$1
  shift
  for tool in "$@"; do
    if grep -q "\"name\":\"$tool\"" "$file"; then
      fail "索引里不应出现 $tool（未编译进来）：$(cat "$file")"
    fi
  done
}

echo "== 1/4 full：三十个工具都在"
cargo run --quiet -p fcmd-cli -- tools --json >"$tmp/full.json"
assert_tools "$tmp/full.json" doctor hash json math wc config completions info tools adr check bump release toolchain git code case conv date csv diff id path stat text toml which regex search rename

echo "== 2/4 最小：hash + tools + adr + bump + release + info"
cargo check -p fcmd-cli --no-default-features --features tool-hash,tool-tools
cargo run --quiet -p fcmd-cli --no-default-features --features tool-hash,tool-tools -- \
  tools --json >"$tmp/min.json"
assert_tools "$tmp/min.json" hash info tools adr bump release
assert_absent "$tmp/min.json" doctor json math wc config completions toolchain git code case check conv date csv diff id path stat text toml which regex search rename
if cargo run --quiet -p fcmd-cli --no-default-features --features tool-hash,tool-tools -- \
  wc >/dev/null 2>&1; then
  fail "被裁掉的 wc 仍可调用"
fi

echo "== 3/4 零工具：只剩 tools + adr + bump + release + info 索引"
cargo run --quiet -p fcmd-cli --no-default-features -- tools --json >"$tmp/zero.json"
assert_tools "$tmp/zero.json" info tools adr bump release
assert_absent "$tmp/zero.json" doctor hash json math wc config completions toolchain git code case check conv date csv diff id path stat text toml which regex search rename

echo "== 4/4 单工具：json 独立成立"
cargo run --quiet -p fcmd-cli --no-default-features --features tool-json,tool-tools -- \
  tools --json >"$tmp/one.json"
assert_tools "$tmp/one.json" json info tools adr bump release
assert_absent "$tmp/one.json" doctor hash math wc config completions toolchain git code case check conv date csv diff id path stat text toml which regex search rename

echo "feature 矩阵通过。"
