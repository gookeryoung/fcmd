#!/bin/sh
# wheel 冒烟与 Windows 产物冒烟共用的样例文件与同源对照清单（H3）。
#
# 用法：
#   . scripts/ci/smoke-cases.sh
#   smoke_make_fixtures "$TMP/work"
#   smoke_compare_cases
#
# 调用方必须定义 smoke_compare <label> <args...>，并把工作目录切到 fixture 目录后
# 再用相同参数分别运行 wheel 与二进制；用例里的相对路径因此两边一致。

smoke_make_fixtures() {
  mkdir -p "$1"
  printf 'alpha\nbeta\n' > "$1/sample.txt"
  printf 'name,age\nAlice,30\n' > "$1/sample.csv"
  printf 'a\nb\n' > "$1/old.txt"
  printf 'a\nc\n' > "$1/new.txt"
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