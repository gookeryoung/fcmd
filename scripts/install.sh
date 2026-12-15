#!/bin/sh
# fcmd 独立二进制安装器（Linux x86_64，ADR 0014 P0）。
#
# 做的事：解析版本 → 下载 SHA256SUMS 与签名 → 用内置公钥验签 → 校验归档哈希 →
# 解包、试运行 → 安装到 ~/.local/bin（或 --dir）。任何一步失败都不落半成品。
#
# 用法：
#   sh install.sh [--version v0.4.2] [--dir DIR] [--base-url URL] [--no-path]
#   sh install.sh --uninstall [--dir DIR]
#
# 不要求 root；不改任何 rc 文件，PATH 只提示不代改。卸载只删二进制与空安装目录，
# 不碰 $FCMD_HOME（默认 ~/.fcmd）。
set -eu

# 发布公钥（Ed25519）。与 scripts/minisign.pub 保持一致，由 installer-smoke 校验同步。
MINISIGN_PUBKEY="RWQYSjymLmIhV8pLCSMVr9J16kih/l+lyp+dKe8EwAjRxwmocbouT1E7"

REPO_SLUG=${FCMD_REPO_SLUG:-gkzhou/fcmd}
BASE_URL=${FCMD_BASE_URL:-"https://cnb.cool/$REPO_SLUG/-/releases"}
INSTALL_DIR=${FCMD_INSTALL_DIR:-"$HOME/.local/bin"}
VERSION=${FCMD_VERSION:-latest}
UNINSTALL=0
NO_PATH=0

usage() {
  cat <<'EOF'
fcmd 安装器（Linux x86_64）

  --version <v>   指定版本（v0.4.2 或 0.4.2），默认 latest
  --dir <DIR>     安装目录，默认 ~/.local/bin
  --base-url URL  发布地址（镜像 / 离线包用），默认 CNB Release
  --no-path       不打印 PATH 提示
  --uninstall     卸载：删除 <DIR>/fcmd 与空目录，不动 $FCMD_HOME
  -h, --help      显示本帮助

依赖：curl（或 wget）、tar、sha256sum、minisign。不需要 root。
EOF
}

die() {
  echo "[错误] $*" >&2
  exit 1
}

while [ $# -gt 0 ]; do
  case "$1" in
    --version | -v)
      [ $# -ge 2 ] || die "$1 需要参数"
      VERSION=$2
      shift 2
      ;;
    --dir)
      [ $# -ge 2 ] || die "--dir 需要参数"
      INSTALL_DIR=$2
      shift 2
      ;;
    --base-url)
      [ $# -ge 2 ] || die "--base-url 需要参数"
      BASE_URL=$2
      shift 2
      ;;
    --no-path)
      NO_PATH=1
      shift
      ;;
    --uninstall)
      UNINSTALL=1
      shift
      ;;
    -h | --help)
      usage
      exit 0
      ;;
    *)
      echo "未知参数：$1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

# 去掉末尾斜杠，拼 URL 时不会出现双斜杠。
BASE_URL=${BASE_URL%/}
case "$INSTALL_DIR" in
  /*) ;;
  *) INSTALL_DIR="$(pwd)/$INSTALL_DIR" ;;
esac

if [ "$UNINSTALL" = 1 ]; then
  dest="$INSTALL_DIR/fcmd"
  if [ -e "$dest" ]; then
    rm -f "$dest"
    echo "已删除 $dest"
  else
    echo "未找到 $dest（可能装在别的目录，用 --dir 指定）"
  fi
  rmdir "$INSTALL_DIR" 2>/dev/null && echo "已删除空目录 $INSTALL_DIR" || true
  echo "未改动 \$FCMD_HOME（默认 ~/.fcmd）"
  exit 0
fi

[ "$(uname -s)" = "Linux" ] || die "这个脚本只装 Linux；Windows 用 install.ps1，macOS 不在支持范围"
case "$(uname -m)" in
  x86_64 | amd64) ;;
  *) die "P0 只提供 x86_64 Linux 二进制，当前架构：$(uname -m)" ;;
esac

case "$VERSION" in
  latest) ;;
  v*) ;;
  *) VERSION="v$VERSION" ;;
esac
case "$VERSION" in
  *[!0-9A-Za-z._-]*) die "版本号不合法：$VERSION" ;;
esac

command -v minisign >/dev/null 2>&1 ||
  die "缺少 minisign，无法验证发布签名。安装：Debian/Ubuntu 'sudo apt install minisign'，Alpine 'sudo apk add minisign'"
command -v tar >/dev/null 2>&1 || die "缺少 tar"

if command -v curl >/dev/null 2>&1; then
  fetch() { curl -fsSL --retry 2 --connect-timeout 15 -o "$2" "$1"; }
elif command -v wget >/dev/null 2>&1; then
  fetch() { wget -q -O "$2" "$1"; }
else
  die "缺少 curl 或 wget"
fi

if command -v sha256sum >/dev/null 2>&1; then
  sha256() { sha256sum "$1" | awk '{print $1}'; }
elif command -v shasum >/dev/null 2>&1; then
  sha256() { shasum -a 256 "$1" | awk '{print $1}'; }
else
  die "缺少 sha256sum / shasum"
fi

tmp=$(mktemp -d 2>/dev/null || mktemp -d -t fcmd-install)
trap 'rm -rf "$tmp"' EXIT HUP INT TERM

if [ "$VERSION" = "latest" ]; then
  base="$BASE_URL/latest/download"
else
  base="$BASE_URL/download/$VERSION"
fi

echo "下载校验文件：$base/SHA256SUMS.txt"
fetch "$base/SHA256SUMS.txt" "$tmp/SHA256SUMS.txt" || die "下载 SHA256SUMS.txt 失败"
fetch "$base/SHA256SUMS.txt.minisig" "$tmp/SHA256SUMS.txt.minisig" || die "下载签名失败"

# 先验签，再信任校验文件里的任何内容（I1）。
minisign -V -q -P "$MINISIGN_PUBKEY" -m "$tmp/SHA256SUMS.txt" -x "$tmp/SHA256SUMS.txt.minisig" ||
  die "签名校验失败：拒绝安装"

asset=$(awk '{print $2}' "$tmp/SHA256SUMS.txt" |
  grep -E '^fcmd-[0-9][^[:space:]]*-x86_64-unknown-linux-gnu\.tar\.gz$' |
  head -n 1 || true)
[ -n "$asset" ] || die "SHA256SUMS.txt 里没有 Linux x86_64 二进制归档"

echo "下载二进制：$base/$asset"
fetch "$base/$asset" "$tmp/$asset" || die "下载 $asset 失败"

expected=$(awk -v name="$asset" '$2 == name { print $1 }' "$tmp/SHA256SUMS.txt")
[ -n "$expected" ] || die "校验文件里没有 $asset 的哈希"
actual=$(sha256 "$tmp/$asset")
[ "$expected" = "$actual" ] || die "SHA-256 不匹配：期望 $expected，实际 $actual"

mkdir -p "$tmp/unpack"
tar -xzf "$tmp/$asset" -C "$tmp/unpack"
[ -f "$tmp/unpack/fcmd" ] || die "归档结构不正确：找不到 fcmd 可执行文件"
chmod +x "$tmp/unpack/fcmd"

asset_version=$(printf '%s' "$asset" | sed -n 's/^fcmd-\([^-]*\)-x86_64-unknown-linux-gnu\.tar\.gz$/\1/p')

# 归档是 glibc 构建：musl 系统（Alpine）里连进程都起不来，只会得到一个空版本号。
# 先给可行动的提示，别让人对着「实际 ''」猜。
if [ -e /lib/ld-musl-x86_64.so.1 ]; then
  die "这个归档是 glibc 构建（x86_64-unknown-linux-gnu），当前系统是 musl。Alpine 请用 uvx fcmd 或 musllinux wheel"
fi

: >"$tmp/probe.err"
reported=$("$tmp/unpack/fcmd" --version 2>"$tmp/probe.err" | head -n 1 || true)
if [ "$reported" != "fcmd $asset_version" ]; then
  reason=$(sed -n '1p' "$tmp/probe.err")
  if [ -n "$reason" ]; then
    suffix="（$reason）"
  else
    suffix=""
  fi
  die "二进制自检失败：期望 'fcmd $asset_version'，实际 '$reported'$suffix"
fi

mkdir -p "$INSTALL_DIR"
dest="$INSTALL_DIR/fcmd"
staged="$dest.tmp.$$"
cp "$tmp/unpack/fcmd" "$staged"
chmod 0755 "$staged"
mv -f "$staged" "$dest"

echo "已安装 fcmd $asset_version → $dest"
if [ "$NO_PATH" = 0 ]; then
  case ":$PATH:" in
    *":$INSTALL_DIR:"*) ;;
    *)
      cat <<EOF
提示：$INSTALL_DIR 不在当前 PATH 里。本次会话可用：
  export PATH="$INSTALL_DIR:\$PATH"
需要长期生效时，自行把这一行写进 shell 配置（安装器不修改 rc 文件）。
EOF
      ;;
  esac
fi
echo "卸载：sh install.sh --uninstall --dir \"$INSTALL_DIR\""