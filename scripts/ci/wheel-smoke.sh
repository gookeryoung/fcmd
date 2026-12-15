#!/bin/sh
# wheel 冒烟：证明「uvx 装得上、跑得动、和二进制同源」。
#
# 这是本项目唯一的 L3 门禁（AGENTS.md §3.2）：改 pyproject / fcmd-py / python/ 后
# 必须跑。四条安装路径 + 一组 binary/wheel 输出对照，少一条就可能出现
# 「uvx 能跑但 python -m 挂」或「wheel 与二进制字段漂移」。
set -eu

cd "$(dirname "$0")/../.."

WHL=$(ls -t dist/*.whl 2>/dev/null | head -n 1 || true)
[ -n "$WHL" ] || { echo "dist/ 里没有 wheel，先跑 scripts/ci/build-wheel.sh" >&2; exit 1; }
WHL="./$WHL"

command -v uv >/dev/null 2>&1 || { echo "缺少 uv，无法验证 uvx 路径" >&2; exit 1; }

echo "== 1/6 uvx --version"
uvx --refresh --from "$WHL" fcmd --version

echo "== 2/6 uvx tools --json（必须是全量工具）"
uvx --refresh --from "$WHL" fcmd tools --json |
  uv run --no-project python -c 'import json,sys; d=json.load(sys.stdin); assert d["ok"] and d["tool"]=="tools", d; names={t["name"] for t in d["data"]["tools"]}; assert names=={"doctor","hash","json","math","wc","config","completions","tools","adr","release","toolchain","git","code","csv","diff","id","date","conv","case","path","stat","text","toml","which","regex","search","rename"}, names'

echo "== 2b/6 id 冒烟"
uvx --refresh --from "$WHL" fcmd id uuid --version 4 --json |
  uv run --no-project python -c 'import json,sys; d=json.load(sys.stdin); assert d["ok"] and d["data"]["version"]==4 and len(d["data"]["value"])==36, d'

echo "== 3/6 python -m fcmd"
uv run --no-project --with "$WHL" python -m fcmd --version

echo "== 4/6 import fcmd"
uv run --no-project --with "$WHL" python -c 'import fcmd; print("import fcmd OK", fcmd.__version__)'

echo "== 5/6 fcmd.api SDK"
uv run --no-project --with "$WHL" python -m unittest discover -s python/tests -v

echo "== 6/6 同源对照（binary vs wheel）"
cargo build --quiet --release -p fcmd-cli

# 用相对路径，保证 Git Bash 与 Linux 下原生二进制和 wheel 看到同一个目录。
TMP="dist/.wheel-smoke"
rm -rf "$TMP"
mkdir -p "$TMP/home"
printf 'alpha\nbeta\n' > "$TMP/sample.txt"
printf 'name,age\nAlice,30\n' > "$TMP/sample.csv"
printf 'a\nb\n' > "$TMP/old.txt"
printf 'a\nc\n' > "$TMP/new.txt"
trap 'rm -rf "$TMP"' EXIT HUP INT TERM

compare() {
  label=$1
  shift
  set +e
  FCMD_HOME="$TMP/home" uvx --from "$WHL" fcmd "$@" >"$TMP/wheel.out" 2>"$TMP/wheel.err"
  wheel_code=$?
  FCMD_HOME="$TMP/home" cargo run --quiet --release -p fcmd-cli --bin fcmd -- "$@" >"$TMP/bin.out" 2>"$TMP/bin.err"
  bin_code=$?
  set -e

  if [ "$wheel_code" -ne "$bin_code" ]; then
    echo "  [失败] $label：退出码 wheel=$wheel_code binary=$bin_code" >&2
    cat "$TMP/wheel.err" "$TMP/bin.err" >&2
    exit 1
  fi
  if ! diff -u "$TMP/wheel.out" "$TMP/bin.out" >&2; then
    echo "  [失败] $label：stdout 不一致" >&2
    exit 1
  fi
  echo "  ok  $label（退出 $wheel_code）"
}

compare "--version" --version
compare "tools（文本）" tools
compare "tools --json" tools --json
compare "hash（文本）" hash "$TMP/sample.txt"
compare "hash --json" hash "$TMP/sample.txt" --json
compare "wc（文本）" wc "$TMP/sample.txt"
compare "wc --json" wc "$TMP/sample.txt" --json
compare "csv show --json" csv show "$TMP/sample.csv" --json
compare "csv to-json" csv to-json "$TMP/sample.csv"
compare "diff file --json" diff file "$TMP/old.txt" "$TMP/new.txt" --json
compare "date add --json" date add 2026-01-15 30 --json
compare "conv datasize --json" conv datasize 1 GB MB --json
compare "case snake --json" case snake HTTPServer --json
compare "text sort --json" text sort "$TMP/sample.txt" --json
compare "math eval --json" math eval "1 + 2 * 3" --json
compare "completions bash" completions bash
compare "缺文件 --json" hash "$TMP/missing.txt" --json

echo "wheel 冒烟通过。"