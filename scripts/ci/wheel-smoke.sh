#!/bin/sh
# wheel 冒烟：证明「uvx 装得上、跑得动、和二进制同源」。
#
# 这是本项目唯一的 L3 门禁（AGENTS.md §3.2）：改 pyproject / fcmd-py / python/ 后
# 必须跑。四条安装路径 + 一组 binary/wheel 输出对照，少一条就可能出现
# 「uvx 能跑但 python -m 挂」或「wheel 与二进制字段漂移」。
set -eu

cd "$(dirname "$0")/../.."
ROOT=$(pwd)

. scripts/ci/smoke-cases.sh

WHL=$(ls -t dist/*.whl 2>/dev/null | head -n 1 || true)
[ -n "$WHL" ] || { echo "dist/ 里没有 wheel，先跑 make wheel" >&2; exit 1; }
WHL="./$WHL"
WHEEL_FILE="$ROOT/$WHL"

command -v uv >/dev/null 2>&1 || { echo "缺少 uv，无法验证 uvx 路径" >&2; exit 1; }

# 临时目录放在最前面：步骤 2 就要落文件做比对，步骤 6 的同源对照复用同一份。
TMP="dist/.wheel-smoke"
rm -rf "$TMP"
mkdir -p "$TMP"
trap 'rm -rf "$TMP"' EXIT HUP INT TERM

echo "== 1/6 uvx --version"
uvx --refresh --from "$WHL" fcmd --version

echo "== 2/6 uvx tools --json（必须是全量工具）"
# 期望清单从 Cargo.toml 的 full feature 推导（scripts/ci/expected-tools.sh），不手抄：
# 新增工具只改 Cargo.toml，这里跟着走（v0.5.0 就是抄漏了 check，发版红在 L3 门禁上）。
sh scripts/ci/expected-tools.sh >"$TMP/expected-tools.txt"
[ -s "$TMP/expected-tools.txt" ] || { echo "推导不出期望的工具清单" >&2; exit 1; }
uvx --refresh --from "$WHL" fcmd tools --json |
  uv run --no-project python -c 'import json, sys
d = json.load(sys.stdin)
assert d["ok"] and d["tool"] == "tools", d
want = sorted(line.strip() for line in open(sys.argv[1], encoding="utf-8") if line.strip())
got = sorted(t["name"] for t in d["data"]["tools"])
missing = [name for name in want if name not in got]
extra = [name for name in got if name not in want]
assert not missing and not extra, f"缺 {missing}，多 {extra}"
print(f"  ok  {len(got)} 个工具与 Cargo.toml 的 full feature 一致")' "$TMP/expected-tools.txt"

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

# 样例文件与用例清单在 scripts/ci/smoke-cases.sh，与 Windows 产物冒烟共用。
TMP_ABS="$ROOT/$TMP"
mkdir -p "$TMP/home"
smoke_make_fixtures "$TMP/work"

smoke_compare() {
  label=$1
  shift
  set +e
  (cd "$TMP_ABS/work" && FCMD_HOME="$TMP_ABS/home" uvx --from "$WHEEL_FILE" fcmd "$@") >"$TMP_ABS/wheel.out" 2>"$TMP_ABS/wheel.err"
  wheel_code=$?
  (cd "$TMP_ABS/work" && FCMD_HOME="$TMP_ABS/home" cargo run --quiet --release --manifest-path "$ROOT/Cargo.toml" -p fcmd-cli --bin fcmd -- "$@") >"$TMP_ABS/bin.out" 2>"$TMP_ABS/bin.err"
  bin_code=$?
  set -e

  if [ "$wheel_code" -ne "$bin_code" ]; then
    echo "  [失败] $label：退出码 wheel=$wheel_code binary=$bin_code" >&2
    cat "$TMP_ABS/wheel.err" "$TMP_ABS/bin.err" >&2
    exit 1
  fi
  if ! diff -u "$TMP_ABS/wheel.out" "$TMP_ABS/bin.out" >&2; then
    echo "  [失败] $label：stdout 不一致" >&2
    exit 1
  fi
  echo "  ok  $label（退出 $wheel_code）"
}

smoke_compare_cases

echo "wheel 冒烟通过。"