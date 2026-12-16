#!/bin/sh
# 安装器冒烟（ADR 0014 P0）。
#
# 用临时密钥把本地构建的归档签成一套「发布布局」，再跑真实安装脚本：
#   1. 正常安装 / 卸载 / doctor 可运行；
#   2. 签名被改、归档被改、缺签名三种情况都必须拒绝，且不落半成品；
#   3. 安装脚本内置公钥与 scripts/minisign.pub 同步。
#
# 全程只读本地文件（file://），不联网（H7）。
# 依赖：minisign、curl、tar、sha256sum。CI 用 Alpine/Debian 的 minisign 即可。
set -eu

cd "$(dirname "$0")/../.."

for tool in minisign curl tar sha256sum; do
  command -v "$tool" >/dev/null 2>&1 || {
    echo "缺少 $tool：安装器冒烟需要 minisign + curl + tar + coreutils" >&2
    exit 3
  }
done

# 发布归档是 x86_64-unknown-linux-gnu（glibc 动态链接）。musl 容器（Alpine）里
# 二进制连进程都起不来，安装器自检只会看到空版本号；环境不对就在这里说清楚。
if [ -e /lib/ld-musl-x86_64.so.1 ]; then
  echo "本冒烟要在 glibc 系统上跑（归档是 gnu target）：Alpine/musl 镜像请换成 debian 系" >&2
  exit 3
fi

tmp=$(mktemp -d 2>/dev/null || mktemp -d -t fcmd-installer)
trap 'rm -rf "$tmp"' EXIT HUP INT TERM

version=$(sed -n '/^\[workspace\.package\]/,/^\[/p' Cargo.toml |
  sed -n 's/^version[[:space:]]*=[[:space:]]*"\(.*\)"/\1/p' | head -n 1)
[ -n "$version" ] || { echo "无法从 Cargo.toml 读出版本号" >&2; exit 1; }

archive=$(ls -t dist/fcmd-"$version"-*x86_64-unknown-linux-gnu.tar.gz 2>/dev/null | head -n 1 || true)
if [ -z "$archive" ]; then
  cargo run --quiet --release -p fcmd-cli -- release --ci binary
  archive=$(ls -t dist/fcmd-"$version"-*x86_64-unknown-linux-gnu.tar.gz | head -n 1)
fi
[ -f "$archive" ] || { echo "找不到 Linux 二进制归档" >&2; exit 1; }
archive_name=$(basename "$archive")

fail() {
  echo "[失败] $*" >&2
  exit 1
}

# 公钥三处同步：脚本内置值必须等于 scripts/minisign.pub 的第二行。
prod_pub=$(awk 'NR == 2 { print }' scripts/minisign.pub)
[ -n "$prod_pub" ] || fail "scripts/minisign.pub 缺少公钥行"
grep -q "^MINISIGN_PUBKEY=\"$prod_pub\"$" scripts/install.sh ||
  fail "install.sh 内置公钥与 scripts/minisign.pub 不一致"
grep -q "$prod_pub" scripts/install.ps1 ||
  fail "install.ps1 内置公钥与 scripts/minisign.pub 不一致"

# Windows PowerShell 5.1 只有看到 UTF-8 BOM 才按 UTF-8 解析；install.ps1 含中文，
# 缺 BOM 时在中文系统会按 ANSI 解码并报语法错误（v0.5.5 真机验证发现）。
[ "$(head -c 3 scripts/install.ps1 | od -An -tx1 | tr -d ' \n')" = "efbbbf" ] ||
  fail "scripts/install.ps1 缺少 UTF-8 BOM（Windows PowerShell 5.1 会解析失败）"

# 临时密钥：2.x 需要 -E 才能生成 Ed25519；0.11 没有 -E，只有 Ed25519。
gen_flags=""
if minisign -h 2>&1 | grep -q -- "-E"; then
  gen_flags="-E"
fi
# shellcheck disable=SC2086
minisign -G $gen_flags -W -p "$tmp/test.pub" -s "$tmp/test.key" -f >/dev/null
test_pub=$(awk 'NR == 2 { print }' "$tmp/test.pub")
[ -n "$test_pub" ] || fail "临时密钥生成失败"

# 用临时公钥替换安装脚本里的内置值：只测安装逻辑，不触碰生产公钥常量。
sed "s|^MINISIGN_PUBKEY=.*|MINISIGN_PUBKEY=\"$test_pub\"|" scripts/install.sh >"$tmp/install.sh"
chmod +x "$tmp/install.sh"
grep -q "^MINISIGN_PUBKEY=\"$test_pub\"$" "$tmp/install.sh" || fail "替换测试公钥失败"

# 造一套发布布局：<root>/download/v<version>/{归档, SHA256SUMS.txt, .minisig}
make_release() {
  root=$1
  dir="$root/download/v$version"
  mkdir -p "$dir"
  cp "$archive" "$dir/"
  (
    cd "$dir"
    sha256sum "$archive_name" >SHA256SUMS.txt
    minisign -S -s "$tmp/test.key" -m SHA256SUMS.txt -x SHA256SUMS.txt.minisig >/dev/null
  )
  printf '%s\n' "$dir"
}

run_install() {
  root=$1
  prefix=$2
  FCMD_HOME="$tmp/home" sh "$tmp/install.sh" \
    --version "v$version" --base-url "file://$root" --dir "$prefix" --no-path
}

expect_fail() {
  root=$1
  prefix=$2
  label=$3
  if run_install "$root" "$prefix" >"$tmp/last.out" 2>&1; then
    cat "$tmp/last.out" >&2
    fail "$label：安装器应拒绝"
  fi
  [ ! -e "$prefix/fcmd" ] || fail "$label：失败后落下了半成品"
  echo "  ok  拒绝：$label"
}

echo "== 1/5 正常安装与运行"
good="$tmp/good"
make_release "$good" >/dev/null
mkdir -p "$tmp/home"
prefix="$tmp/prefix"
run_install "$good" "$prefix" >/dev/null
[ -x "$prefix/fcmd" ] || fail "没有安装出可执行的 fcmd"
got=$("$prefix/fcmd" --version)
[ "$got" = "fcmd $version" ] || fail "版本不一致：$got"
FCMD_HOME="$tmp/home" "$prefix/fcmd" doctor --json | grep -q '"ok":true' ||
  fail "安装后的 doctor 不可用"
echo "  ok  $got → $prefix/fcmd"

echo "== 2/5 卸载只删二进制与空目录"
sh "$tmp/install.sh" --uninstall --dir "$prefix" >/dev/null
[ ! -e "$prefix/fcmd" ] || fail "卸载后二进制仍在"
[ ! -e "$prefix" ] || fail "卸载后空目录仍在"
echo "  ok  已卸载"

echo "== 3/5 签名被改必须拒绝"
bad_sig="$tmp/bad-sig"
make_release "$bad_sig" >/dev/null
printf '\n# tampered\n' >>"$bad_sig/download/v$version/SHA256SUMS.txt"
expect_fail "$bad_sig" "$tmp/prefix-bad-sig" "签名不匹配"

echo "== 4/5 归档被改必须拒绝"
bad_archive="$tmp/bad-archive"
make_release "$bad_archive" >/dev/null
printf 'x' >>"$bad_archive/download/v$version/$archive_name"
expect_fail "$bad_archive" "$tmp/prefix-bad-archive" "SHA-256 不匹配"

echo "== 5/5 缺签名必须拒绝"
no_sig="$tmp/no-sig"
make_release "$no_sig" >/dev/null
rm -f "$no_sig/download/v$version/SHA256SUMS.txt.minisig"
expect_fail "$no_sig" "$tmp/prefix-no-sig" "缺少签名"

echo "安装器冒烟通过。"