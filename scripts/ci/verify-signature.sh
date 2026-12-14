#!/bin/sh
# 校验一份文件的 minisign 分离签名。
#
# 用法：
#   sh scripts/ci/verify-signature.sh <file> <signature> [公钥]
#   公钥可以是 base64 字符串（-P）或公钥文件路径（-p）；缺省读 scripts/minisign.pub。
set -eu

cd "$(dirname "$0")/../.."

file=${1:?用法: verify-signature.sh <file> <signature> [公钥]}
sig=${2:?用法: verify-signature.sh <file> <signature> [公钥]}
pub=${3:-scripts/minisign.pub}

if ! command -v minisign >/dev/null 2>&1; then
  echo "缺少 minisign：Debian/Ubuntu 用 apt install minisign，Alpine 用 apk add minisign。" >&2
  exit 1
fi

if [ -f "$pub" ]; then
  minisign -V -q -p "$pub" -m "$file" -x "$sig"
else
  minisign -V -q -P "$pub" -m "$file" -x "$sig"
fi

echo "签名校验通过：$file"