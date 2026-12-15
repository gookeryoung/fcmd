#!/bin/sh
# 在 Alpine 上原生构建 musllinux_1_2_x86_64 wheel，并装一遍做冒烟。
#
# 为什么不从 glibc 主机交叉：用 musl-gcc 交叉会把 glibc 的 libgcc_s 依赖带进包
# （readelf 能看到 libc.so.6 / ld-linux-x86-64.so.2），Alpine 上装不上。
# 见 ADR 0011「边界与例外」。所以这条流水线必须跑在 Alpine 镜像里。
#
# Alpine 3.20 仓库里的 Rust 低于 MSRV 1.90，因此用 rustup 固定 1.100.0；
# dist 走 rsproxy 镜像，和 crates 的 source replacement 保持一致，避免国内拉取超时。
set -eu

cd "$(dirname "$0")/../.."

if [ ! -f /etc/alpine-release ]; then
  echo "必须在 Alpine（musl）上构建，当前不是。" >&2
  exit 1
fi

# 每个阶段打完就报一次累计耗时：这条流水线整段是「装工具链 + 两次 release 编译」，
# 卡住时必须能从日志一眼看出卡在哪一步，而不是只看到超时。
start=$(date +%s)
mark() { printf '[%ss] %s\n' "$(( $(date +%s) - start ))" "$*"; }

apk add --no-cache \
  build-base \
  ca-certificates \
  curl \
  patchelf \
  py3-pip \
  python3 \
  python3-dev
mark "apk 依赖就绪"

if ! command -v cargo >/dev/null 2>&1; then
  echo "安装 Rust 1.100.0（musl 工具链，dist: ${RUSTUP_DIST_SERVER:-https://rsproxy.cn}）…"
  RUSTUP_DIST_SERVER=${RUSTUP_DIST_SERVER:-https://rsproxy.cn}
  RUSTUP_UPDATE_ROOT=${RUSTUP_UPDATE_ROOT:-https://rsproxy.cn/rustup}
  export RUSTUP_DIST_SERVER RUSTUP_UPDATE_ROOT
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs |
    sh -s -- -y --profile minimal --default-toolchain 1.100.0
  PATH="$HOME/.cargo/bin:$PATH"
  export PATH
  mark "rustup 装完"
else
  mark "已有 cargo（缓存命中）"
fi
# 覆盖仓库的 rust-toolchain.toml：那里列了 rustfmt / clippy 组件，
# 构建 wheel 用不到，省掉一次组件下载。
RUSTUP_TOOLCHAIN=1.100.0
export RUSTUP_TOOLCHAIN
cargo --version
rustc --version

python3 --version
# --break-system-packages：Alpine 的 Python 标了 EXTERNALLY-MANAGED；
# 这是一次性容器，不需要 venv。
python3 -m pip install --quiet --disable-pip-version-check --break-system-packages 'maturin>=1.9,<2.0'
maturin --version
mark "maturin 就绪"

mkdir -p dist
rm -f dist/*.whl

# 头文件与解释器都来自 apk 的 musl Python：ABI 必须与目标环境一致。
PYO3_PYTHON=/usr/bin/python3
export PYO3_PYTHON
cargo build --release -p fcmd-cli
mark "cargo build --release -p fcmd-cli"
target/release/fcmd release --ci wheel \
  --compatibility musllinux_1_2 \
  --expected musllinux_1_2_x86_64
mark "maturin 构建 musllinux wheel"

# 装一遍再跑：构建成功不等于装得上，标签 / libc 依赖 / RPATH 在这一步才暴露。
python3 -m pip install --quiet --disable-pip-version-check --break-system-packages \
  --force-reinstall --no-deps dist/*.whl
fcmd --version
fcmd tools --json |
  python3 -c 'import json,sys; d=json.load(sys.stdin); assert d["ok"] and d["tool"]=="tools", d'
python3 -m fcmd --version
python3 -c 'import fcmd; print("import fcmd OK", fcmd.__version__)'

echo "musllinux wheel 冒烟通过。"