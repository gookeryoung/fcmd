#!/bin/sh
# wheel 冒烟与 Windows 产物冒烟共用的样例文件、同源对照与工具清单断言（H3）。
#
# 用法：
#   . scripts/ci/smoke-cases.sh
#   smoke_make_fixtures "$TMP/work"
#   SMOKE_TMP="$TMP_ABS"   # 临时输出目录，调用方给出绝对路径
#   smoke_assert_tools "$TMP/expected-tools.txt" "$TMP/tools.json"
#   smoke_compare_cases
#
# 调用方必须定义：
#   run_wheel <args...>   运行 wheel 形态（uvx / python -m），输出到 stdout/stderr
#   run_binary <args...>  运行独立二进制形态，输出到 stdout/stderr
# 以及把工作目录切到 fixture 目录（用例里的相对路径两边因此一致）。
# 可选：
#   SMOKE_PY        解析 tools --json 的 Python 命令，默认 python3
#   SMOKE_CRLF=1    比较 stdout 前统一去掉 CR（Wine 下换行不一定完全同形）

smoke_make_fixtures() {
  mkdir -p "$1"
  printf 'alpha\nbeta\n' > "$1/sample.txt"
  printf 'name,age\nAlice,30\n' > "$1/sample.csv"
  printf 'a\nb\n' > "$1/old.txt"
  printf 'a\nc\n' > "$1/new.txt"
}

# 断言 tools --json 的工具集合与 Cargo.toml full feature 推导出的清单一致。
smoke_assert_tools() {
  # shellcheck disable=SC2086
  ${SMOKE_PY:-python3} - "$1" "$2" <<'PY'
import json, sys

want = sorted(line.strip() for line in open(sys.argv[1], encoding="utf-8") if line.strip())
with open(sys.argv[2], encoding="utf-8") as handle:
    d = json.load(handle)
assert d["ok"] and d["tool"] == "tools", d
got = sorted(t["name"] for t in d["data"]["tools"])
missing = [name for name in want if name not in got]
extra = [name for name in got if name not in want]
assert not missing and not extra, f"缺 {missing}，多 {extra}"
print(f"  ok  {len(got)} 个工具与 Cargo.toml 的 full feature 一致")
PY
}

# 对同一组参数分别运行 wheel 与二进制，比较退出码与 stdout。
smoke_compare() {
  label=$1
  shift
  set +e
  run_wheel "$@" >"$SMOKE_TMP/wheel.out" 2>"$SMOKE_TMP/wheel.err"
  wheel_code=$?
  run_binary "$@" >"$SMOKE_TMP/bin.out" 2>"$SMOKE_TMP/bin.err"
  bin_code=$?
  set -e

  if [ "$wheel_code" -ne "$bin_code" ]; then
    echo "  [失败] $label：退出码 wheel=$wheel_code binary=$bin_code" >&2
    cat "$SMOKE_TMP/wheel.err" "$SMOKE_TMP/bin.err" >&2
    exit 1
  fi
  if [ "${SMOKE_CRLF:-0}" = 1 ]; then
    tr -d '\r' <"$SMOKE_TMP/wheel.out" >"$SMOKE_TMP/wheel.clean"
    tr -d '\r' <"$SMOKE_TMP/bin.out" >"$SMOKE_TMP/bin.clean"
    wheel_out="$SMOKE_TMP/wheel.clean"
    bin_out="$SMOKE_TMP/bin.clean"
  else
    wheel_out="$SMOKE_TMP/wheel.out"
    bin_out="$SMOKE_TMP/bin.out"
  fi
  if ! diff -u "$wheel_out" "$bin_out" >&2; then
    echo "  [失败] $label：stdout 不一致" >&2
    exit 1
  fi
  echo "  ok  $label（退出 $wheel_code）"
}

smoke_compare_cases() {
  smoke_compare "--version" --version
  smoke_compare "tools（文本）" tools
  smoke_compare "tools --json" tools --json
  smoke_compare "hash（文本）" hash sample.txt
  smoke_compare "hash --json" hash sample.txt --json
  smoke_compare "wc（文本）" wc sample.txt
  smoke_compare "wc --json" wc sample.txt --json
  smoke_compare "csv show --json" csv show sample.csv --json
  smoke_compare "csv to-json" csv to-json sample.csv
  smoke_compare "diff file --json" diff file old.txt new.txt --json
  smoke_compare "date add --json" date add 2026-01-15 30 --json
  smoke_compare "conv datasize --json" conv datasize 1 GB MB --json
  smoke_compare "case snake --json" case snake HTTPServer --json
  smoke_compare "text sort --json" text sort sample.txt --json
  smoke_compare "math eval --json" math eval "1 + 2 * 3" --json
  smoke_compare "completions bash" completions bash
  smoke_compare "缺文件 --json" hash missing.txt --json
}