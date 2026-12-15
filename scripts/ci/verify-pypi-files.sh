#!/bin/sh
# 发版回查：PyPI 上这个版本的文件是否覆盖全部平台。
#
# 背景：win_amd64 wheel 只能在维护者 Windows 机器上构建、手动上传；
# CNB 的 tag 流水线全绿不代表 PyPI 文件齐了（v0.4.4 就漏过 win_amd64）。
# 本脚本只读 PyPI 的 JSON API，不上传、不改任何东西。
#
# 用法：
#   sh scripts/ci/verify-pypi-files.sh [版本]
#   版本缺省取 Cargo.toml 里 [workspace.package] 的 version。
set -eu

cd "$(dirname "$0")/../.."

ver=${1:-}
if [ -z "$ver" ]; then
  ver=$(sed -n 's/^version = "\(.*\)".*/\1/p' Cargo.toml | head -n 1 | tr -d '\r')
fi
[ -n "$ver" ] || { echo "缺少版本号：传参或检查 Cargo.toml" >&2; exit 2; }

command -v curl >/dev/null 2>&1 || { echo "缺少 curl" >&2; exit 1; }

json=$(curl -fsS "https://pypi.org/pypi/fcmd/$ver/json") || {
  echo "查不到 fcmd $ver：可能还没发布" >&2
  exit 1
}

missing=0
missing_list=""
check() {
  name=$1
  if ! printf '%s' "$json" | grep -Eq "\"filename\"[[:space:]]*:[[:space:]]*\"$name\""; then
    echo "missing on PyPI: $name" >&2
    missing=1
    missing_list="$missing_list $name"
  fi
}

check "fcmd-$ver-cp310-abi3-manylinux_2_34_x86_64.whl"
check "fcmd-$ver-cp310-abi3-manylinux_2_34_aarch64.whl"
check "fcmd-$ver-cp310-abi3-musllinux_1_2_x86_64.whl"
check "fcmd-$ver-cp310-abi3-win_amd64.whl"
check "fcmd-$ver.tar.gz"

if [ "$missing" -ne 0 ]; then
  echo "PyPI fcmd $ver 缺:$missing_list" >&2
  case " $missing_list " in
    *win_amd64*) echo "win_amd64 只能在 Windows 机器 make wheel 后用 twine 补传（docs/releasing.md §4.1）" >&2 ;;
  esac
  echo "其余文件由对应的 CNB tag 流水线（release-linux / -aarch64 / -musllinux）发布，先确认该流水线是绿的" >&2
  exit 1
fi

echo "PyPI fcmd $ver 文件齐全（4 个 wheel + sdist）"