#!/bin/sh
# 在 Alpine 上原生构建 musllinux_1_2_x86_64 wheel，并装一遍做冒烟。
#
# 为什么不从 glibc 主机交叉：用 musl-gcc 交叉会把 glibc 的 libgcc_s 依赖带进包
# （readelf 能看到 libc.so.6 / ld-linux-x86-64.so.2），Alpine 上装不上。
# 见 ADR 0011「边界与例外」。所以这条流水线必须跑在 Alpine 镜像里。
#
# Alpine 仓库里的 Rust 低于 MSRV，所以工具链不靠 apk：流水线直接跑 rust:1.100.0-alpine，
# 镜像自带 musl 工具链。退化成裸 alpine 时用 rustup 现装 1.100.0，并且按顺序换 dist 源
# （rsproxy 会抖，官方源兜底）——v0.5.0 / v0.5.1 的 musl wheel 都死在
# `dist/channel-rust-1.100.0.toml` 的 504 上，把「装工具链」这一步的失败面压到最小。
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

# rustup 的 dist 服会偶发 5xx，一个源不通就换下一个，每个源再试两遍。
# 顺序是「国内镜像 → 官方源 → 另一家国内镜像」，RUSTUP_DIST_SERVERS 可整体覆盖。
install_rust() {
  dist_servers=${RUSTUP_DIST_SERVERS:-https://rsproxy.cn https://static.rust-lang.org https://mirrors.ustc.edu.cn/rust-static}
  for server in $dist_servers; do
    attempt=1
    while [ "$attempt" -le 2 ]; do
      echo "安装 Rust 1.100.0（dist: $server，第 $attempt 次）…"
      export RUSTUP_DIST_SERVER="$server"
      export RUSTUP_UPDATE_ROOT="$server/rustup"
      export RUSTUP_MAX_RETRIES=2
      installer=$(mktemp)
      # 不能写 `curl … | sh`：ash 没有 pipefail，curl 挂了 sh 空转也会退 0，
      # 结果就是「装了个寂寞」，直到 cargo --version 才炸。先落盘再执行。
      if curl --proto '=https' --tlsv1.2 -sSfL --max-time 600 -o "$installer" https://sh.rustup.rs &&
        sh "$installer" -s -- -y --profile minimal --no-modify-path --default-toolchain 1.100.0; then
        rm -f "$installer"
        PATH="$HOME/.cargo/bin:$PATH"
        export PATH
        return 0
      fi
      rm -f "$installer"
      echo "…$server 装不上，再来一次" >&2
      sleep 5
      attempt=$((attempt + 1))
    done
  done
  echo "所有 rustup dist 源都装不上（RUSTUP_DIST_SERVERS=$dist_servers）" >&2
  return 1
}

if command -v cargo >/dev/null 2>&1; then
  mark "镜像自带 cargo（$(command -v cargo)）"
else
  install_rust
  mark "rustup 装完"
fi
# 覆盖仓库的 rust-toolchain.toml：那里列了 rustfmt / clippy 组件，
# 构建 wheel 用不到，省掉一次组件下载。
RUSTUP_TOOLCHAIN=1.100.0
export RUSTUP_TOOLCHAIN
cargo --version
rustc --version
case "$(cargo --version)" in
  "cargo 1.100."*) ;;
  *)
    echo "需要 cargo 1.100.x 构建 musl wheel，当前 $(cargo --version)" >&2
    exit 1
    ;;
esac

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