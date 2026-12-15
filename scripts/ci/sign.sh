#!/bin/sh
# 给发版产物做 minisign 分离签名。
#
# 用法：
#   MINISIGN_SECRET_KEY=<密钥文件路径或密钥内容> sh scripts/ci/sign.sh SHA256SUMS.txt
#   第二个参数可指定签名输出路径，默认 <file>.minisig。
#
# 密钥来自 CNB 密钥仓库 gkzhou/secrets 的 pypi.yml（`MINISIGN_SECRET_KEY`），由
# .cnb.yml 三条发版流水线的 imports 注入；换文件必须同步改 imports。内容既可以是
# 两行密钥文本（untrusted comment + base64），也可以是本机密钥文件路径。
# 私钥不入库（H9）；本脚本只负责签名，不生成、不打印密钥。
set -eu

cd "$(dirname "$0")/../.."

file=${1:?用法: sign.sh <file> [signature]}
sig=${2:-"$file.minisig"}

key=${MINISIGN_SECRET_KEY:-}
if [ -z "$key" ]; then
  echo "缺少 MINISIGN_SECRET_KEY：设置为密钥文件路径或两行密钥内容后再签名。" >&2
  echo "CI 里该变量由 .cnb.yml 的 imports 注入，文件是 gkzhou/secrets 的 pypi.yml。" >&2
  echo "密钥托管见 docs/releasing.md §0。" >&2
  exit 1
fi

if ! command -v minisign >/dev/null 2>&1; then
  echo "缺少 minisign：Debian/Ubuntu 用 apt install minisign，Alpine 用 apk add minisign。" >&2
  exit 1
fi

[ -f "$file" ] || {
  echo "找不到待签名文件：$file" >&2
  exit 1
}

tmp=$(mktemp -d 2>/dev/null || mktemp -d -t fcmd-sign)
trap 'rm -rf "$tmp"' EXIT HUP INT TERM

if [ -f "$key" ]; then
  keyfile=$key
else
  keyfile="$tmp/minisign.key"
  # 密钥仓库里的文本可能带 CRLF；minisign 对行尾敏感。
  printf '%s\n' "$key" | tr -d '\r' >"$keyfile"
  chmod 600 "$keyfile"
fi

minisign -S -s "$keyfile" -m "$file" -x "$sig" -t "fcmd release $(basename "$file")"
echo "已签名：$sig"