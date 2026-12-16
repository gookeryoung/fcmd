#!/bin/sh
# 在 Linux 上交叉编译 Windows 产物：win_amd64 wheel + x86_64-pc-windows-msvc 二进制归档。
#
# 依据 ADR 0022：
# - 工具链：rust:1.100.0-bookworm 自带 Rust；apt 装 llvm/clang/lld 与 zip；
#   cargo-xwin 下载并解包 MSVC CRT / Windows SDK；maturin 内置 cargo-xwin 交叉编译支持；
#   pyo3 0.30 在 Windows 用 raw-dylib 链接 python3.dll，不需要目标 Python 导入库。
# - 构建入口仍是 `fcmd release --ci wheel/binary --target ...`，不另写一份 maturin 参数。
set -eu

cd "$(dirname "$0")/../.."

start=$(date +%s)
mark() { printf '[%ss] %s\n' "$(( $(date +%s) - start ))" "$*"; }

export DEBIAN_FRONTEND=noninteractive
apt-get update -q
apt-get install -y -q --no-install-recommends \
  ca-certificates \
  clang \
  curl \
  lld \
  llvm \
  zip
mark "apt 依赖就绪"

# Debian 的 LLVM 工具在版本化目录（如 /usr/lib/llvm-14/bin），不一定都在 PATH；
# clang-cl / lld-link 必须能被 cargo-xwin 找到。
for dir in /usr/lib/llvm-*/bin; do
  if [ -d "$dir" ]; then
    PATH="$dir:$PATH"
  fi
done
export PATH

# Debian bookworm 的 clang 包不提供 clang-cl 可执行文件；clang 在 argv[0] 为
# clang-cl 时进入 MSVC 兼容模式，补一个同名链接即可（lld-link 由 lld 包提供）。
if ! command -v clang-cl >/dev/null 2>&1; then
  ln -sf "$(command -v clang)" /usr/local/bin/clang-cl
fi

for tool in clang-cl lld-link; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "缺少交叉编译工具 $tool（apt 装 llvm/clang/lld 后仍找不到）" >&2
    exit 1
  fi
done
mark "LLVM 工具就绪"

rustup target add x86_64-pc-windows-msvc
mark "windows-msvc target 就绪"

# 固定版本，避免 crates.io 上的新版本悄悄改变交叉编译行为。
# 装在独立目录并复用 CNB 卷，后续 tag 不再每次 cargo install。
export PATH="/usr/local/cargo-xwin/bin:$PATH"
if ! command -v cargo-xwin >/dev/null 2>&1; then
  cargo install --locked cargo-xwin --version 0.25.0 --root /usr/local/cargo-xwin
fi
cargo-xwin --version
mark "cargo-xwin 就绪"

if ! command -v uv >/dev/null 2>&1; then
  curl -LsSf https://astral.sh/uv/install.sh | sh
  PATH="$HOME/.local/bin:$PATH"
  export PATH
fi
uv --version
mark "uv 就绪"

# 宿主 fcmd：用来驱动 release --ci 各阶段，也供后续 checksum/sign/wait/verify 复用。
cargo build --release -p fcmd-cli
mark "host fcmd 就绪"

target/release/fcmd release --ci wheel \
  --target x86_64-pc-windows-msvc \
  --expected win_amd64
mark "win_amd64 wheel 构建完成"

target/release/fcmd release --ci binary \
  --target x86_64-pc-windows-msvc
mark "Windows 二进制归档构建完成"

ls -l dist/