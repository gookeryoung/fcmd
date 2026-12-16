#!/bin/sh
# Windows 产物冒烟（ADR 0022）：在 Linux 容器里用 Wine 运行交叉编译产物。
# 需要 Wine 10+（Debian trixie 的 wine64）：产物静态导入 bcryptprimitives.dll
# （getrandom 0.3 / Windows 10+ ProcessPrng），bookworm 的 Wine 8 没有这个 DLL。
#
# 检查项：
#   1. zip 结构与 PE32+ x86-64 头；wheel 标签是 win_amd64；
#   2. Windows embeddable Python 装 win_amd64 wheel：import fcmd / python -m fcmd / fcmd.api；
#   3. tools --json 全集与 Cargo.toml 的 full feature 一致；
#   4. fcmd.exe 与 wheel 同源对照（H3）。
#
# 这是「Linux 上能跑」的冒烟，不替代真实 Windows 一次性验收；但能挡住错误 PE 架构、
# 缺 DLL 导入、wheel 结构错位、两形态输出漂移这些最常见的交叉编译翻车。
set -eu

cd "$(dirname "$0")/../.."

fail() { echo "[失败] $*" >&2; exit 1; }

WHEEL=$(ls -t dist/*win_amd64.whl 2>/dev/null | head -n 1 || true)
ZIP=$(ls -t dist/*x86_64-pc-windows-msvc.zip 2>/dev/null | head -n 1 || true)
[ -n "$WHEEL" ] || fail "dist/ 里没有 win_amd64 wheel，先跑 scripts/ci/build-windows.sh"
[ -n "$ZIP" ] || fail "dist/ 里没有 x86_64-pc-windows-msvc.zip，先跑 scripts/ci/build-windows.sh"
WHEEL="./$WHEEL"
ZIP="./$ZIP"

version=$(basename "$WHEEL" | sed -E 's/^fcmd-([^-]+)-.*$/\1/')
case "$(basename "$WHEEL")" in
  fcmd-"$version"-cp310-abi3-win_amd64.whl) ;;
  *) fail "wheel 文件名/标签不符：$(basename "$WHEEL")" ;;
esac
echo "== 0/6 产物：$WHEEL / $ZIP（版本 $version）"

# WINEPREFIX 必须是绝对路径，否则 wine 直接报 invalid directory 不启动。
TMP="$(pwd)/dist/.windows-smoke"
rm -rf "$TMP"
mkdir -p "$TMP/zip" "$TMP/py" "$TMP/work"
trap 'rm -rf "$TMP"' EXIT HUP INT TERM

unzip -q "$ZIP" -d "$TMP/zip"
for f in fcmd.exe README.md LICENSE; do
  [ -f "$TMP/zip/$f" ] || fail "zip 里缺少 $f"
done
unzip -q "$WHEEL" -d "$TMP/py"
[ -f "$TMP/py/fcmd/_fcmd.pyd" ] || fail "wheel 里缺少 fcmd/_fcmd.pyd"

# file 在 Debian 的 llvm 依赖之外，由流水线 smoke stage 安装；缺失时明确报错而不是静默跳过。
if command -v file >/dev/null 2>&1; then
  file "$TMP/zip/fcmd.exe" | grep -q 'PE32+ executable.*x86-64' ||
    fail "fcmd.exe 不是 PE32+ x86-64：$(file "$TMP/zip/fcmd.exe")"
  file "$TMP/py/fcmd/_fcmd.pyd" | grep -q 'PE32+ executable.*x86-64' ||
    fail "_fcmd.pyd 不是 PE32+ x86-64：$(file "$TMP/py/fcmd/_fcmd.pyd")"
  echo "== 1/6 PE 头核对通过"
else
  fail "缺少 file 命令，无法核对 PE 头（smoke stage 需 apt-get install file）"
fi

if command -v wine64 >/dev/null 2>&1; then
  WINE=wine64
elif command -v wine >/dev/null 2>&1; then
  WINE=wine
elif [ -x /usr/lib/wine/wine64 ]; then
  # Debian 的 wine64 包只装 /usr/lib/wine/wine64，不往 PATH 放包装脚本。
  WINE=/usr/lib/wine/wine64
else
  fail "缺少 wine（smoke stage 需 apt-get install wine64）"
fi

export WINEPREFIX="$TMP/wineprefix"
export WINEARCH=win64
export WINEDEBUG=-all
export WINEDLLOVERRIDES="mscoree,mshtml="
mkdir -p "$WINEPREFIX"

# 用最低支持的 Python 3.10 跑 abi3 wheel：3.10.11 是 3.10 最后一个提供 Windows 二进制的版本。
PY_URL=${WINDOWS_PYTHON_URL:-https://www.python.org/ftp/python/3.10.11/python-3.10.11-embed-amd64.zip}
curl -fsSL --retry 3 --retry-delay 2 --max-time 300 "$PY_URL" -o "$TMP/python-embed.zip"
unzip -q "$TMP/python-embed.zip" -d "$TMP/py"
[ -f "$TMP/py/python.exe" ] || fail "embeddable Python 解压后缺少 python.exe"
echo "== 2/6 Windows embeddable Python 就绪"

printf 'alpha\nbeta\n' > "$TMP/work/sample.txt"
printf 'name,age\nAlice,30\n' > "$TMP/work/sample.csv"
printf 'a\nb\n' > "$TMP/work/old.txt"
printf 'a\nc\n' > "$TMP/work/new.txt"

run_py() {
  (cd "$TMP/work" && "$WINE" "$TMP/py/python.exe" "$@")
}
run_exe() {
  (cd "$TMP/work" && "$WINE" "$TMP/zip/fcmd.exe" "$@")
}

# 1) wheel 版本与 import：Python embeddable 的 ._pth 含 "."，wheel 解压在 python.exe 同目录。
got=$(run_py -m fcmd --version | tr -d '\r')
[ "$got" = "fcmd $version" ] || fail "wheel --version 不符：期望 fcmd $version，实际 $got"
got=$(run_py -c 'import fcmd; print(fcmd.__version__)' | tr -d '\r')
[ "$got" = "$version" ] || fail "import fcmd 版本不符：期望 $version，实际 $got"
echo "== 3/6 wheel 可 import、python -m fcmd 可运行"

# 2) tools 全集与 Cargo.toml 的 full feature 一致（同 wheel-smoke 口径）。
sh scripts/ci/expected-tools.sh >"$TMP/expected-tools.txt"
run_py -m fcmd tools --json >"$TMP/wheel-tools.json"
python3 - "$TMP/expected-tools.txt" "$TMP/wheel-tools.json" <<'PY'
import json, sys
want = sorted(line.strip() for line in open(sys.argv[1], encoding="utf-8") if line.strip())
d = json.load(open(sys.argv[2], encoding="utf-8"))
assert d["ok"] and d["tool"] == "tools", d
got = sorted(t["name"] for t in d["data"]["tools"])
missing = [name for name in want if name not in got]
extra = [name for name in got if name not in want]
assert not missing and not extra, f"缺 {missing}，多 {extra}"
print(f"  ok  {len(got)} 个工具与 Cargo.toml 的 full feature 一致")
PY
echo "== 4/6 wheel tools --json 全集一致"

# 3) Python SDK：call 会起 python.exe -m fcmd 子进程，覆盖 Windows 下的子进程路径。
# 写成临时脚本而不是 -c 多行参数：Wine 转交命令行时多行/非 ASCII 参数会被截断；
# 输出保持 ASCII，Wine 下 embeddable Python 的 stdout 默认编码是 cp1252。
cat >"$TMP/work/sdk_check.py" <<'SDK'
from fcmd import api

r = api.hash("sample.txt")
assert r.ok, r
print("  ok  fcmd.api SDK works via Windows subprocess")
SDK
run_py "$TMP/work/sdk_check.py"
echo "== 5/6 fcmd.api SDK 通过"

# 4) binary 与 wheel 同源对照（H3）。
compare() {
  label=$1
  shift
  set +e
  run_py -m fcmd "$@" >"$TMP/wheel.out" 2>"$TMP/wheel.err"
  wheel_code=$?
  run_exe "$@" >"$TMP/bin.out" 2>"$TMP/bin.err"
  bin_code=$?
  set -e
  if [ "$wheel_code" -ne "$bin_code" ]; then
    echo "  [失败] $label：退出码 wheel=$wheel_code binary=$bin_code" >&2
    cat "$TMP/wheel.err" "$TMP/bin.err" >&2
    exit 1
  fi
  # 统一去掉 CRLF：Wine 下两个进程的换行不一定完全同形，比较的是内容本身。
  tr -d '\r' <"$TMP/wheel.out" >"$TMP/wheel.clean"
  tr -d '\r' <"$TMP/bin.out" >"$TMP/bin.clean"
  if ! diff -u "$TMP/wheel.clean" "$TMP/bin.clean" >&2; then
    echo "  [失败] $label：stdout 不一致" >&2
    exit 1
  fi
  echo "  ok  $label（退出 $wheel_code）"
}

compare "--version" --version
compare "tools（文本）" tools
compare "tools --json" tools --json
compare "hash（文本）" hash sample.txt
compare "hash --json" hash sample.txt --json
compare "wc（文本）" wc sample.txt
compare "wc --json" wc sample.txt --json
compare "csv show --json" csv show sample.csv --json
compare "csv to-json" csv to-json sample.csv
compare "diff file --json" diff file old.txt new.txt --json
compare "date add --json" date add 2026-01-15 30 --json
compare "conv datasize --json" conv datasize 1 GB MB --json
compare "case snake --json" case snake HTTPServer --json
compare "text sort --json" text sort sample.txt --json
compare "math eval --json" math eval "1 + 2 * 3" --json
compare "completions bash" completions bash
compare "缺文件 --json" hash missing.txt --json

echo "== 6/6 同源对照通过"
echo "Windows 产物冒烟通过。"