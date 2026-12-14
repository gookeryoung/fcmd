#!/bin/sh
# 构建独立二进制归档（ADR 0014 P0）。
#
# 产物：
#   Windows  fcmd-<version>-x86_64-pc-windows-msvc.zip
#   Linux    fcmd-<version>-x86_64-unknown-linux-gnu.tar.gz
# 归档根目录只有 fcmd[.exe]、README.md、LICENSE（解包即可用，不再套一层目录）。
#
# P0 只覆盖这两个平台与 x86_64；macOS / aarch64 安装器后续再说（ADR 0014 边界）。
set -eu

cd "$(dirname "$0")/../.."

cargo build --release -p fcmd-cli
target_dir=${CARGO_TARGET_DIR:-target}

triple=$(rustc -vV | sed -n 's/^host: //p')
version=$(sed -n '/^\[workspace\.package\]/,/^\[/p' Cargo.toml |
  sed -n 's/^version[[:space:]]*=[[:space:]]*"\(.*\)"/\1/p' | head -n 1)
[ -n "$version" ] || { echo "无法从 Cargo.toml 读出版本号" >&2; exit 1; }

case "$triple" in
  x86_64-pc-windows-msvc) exe=.exe ;;
  x86_64-unknown-linux-gnu) exe= ;;
  *)
    echo "P0 只支持 x86_64-pc-windows-msvc / x86_64-unknown-linux-gnu，当前 host：$triple" >&2
    exit 1
    ;;
esac

bin="$target_dir/release/fcmd$exe"
[ -f "$bin" ] || { echo "找不到 $bin，先检查 cargo build 是否成功" >&2; exit 1; }

stage="dist/.binary/fcmd-$version-$triple"
rm -rf "$stage"
mkdir -p "$stage"
cp "$bin" "$stage/"
cp README.md LICENSE "$stage/"

case "$triple" in
  *windows*)
    out="dist/fcmd-$version-$triple.zip"
    rm -f "$out"
    # Git Bash 下把 POSIX 路径转成 Windows 路径，Compress-Archive 才认。
    if command -v cygpath >/dev/null 2>&1; then
      win_stage=$(cygpath -w "$stage")
      win_out=$(cygpath -w "$out")
    else
      win_stage=$stage
      win_out=$out
    fi
    powershell.exe -NoProfile -Command \
      "Compress-Archive -Path '$win_stage\\*' -DestinationPath '$win_out' -Force"
    ;;
  *)
    out="dist/fcmd-$version-$triple.tar.gz"
    rm -f "$out"
    tar -czf "$out" -C "$stage" .
    ;;
esac

rm -rf dist/.binary
[ -f "$out" ] || { echo "归档没有生成：$out" >&2; exit 1; }
echo "二进制归档：$out"