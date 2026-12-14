#!/bin/sh
# 构建 sdist（源码分发包）。
#
# PyPI 同时接收 wheel 与 sdist；sdist 也是审阅源码、以及没有匹配 wheel 时的最后退路
# （从 sdist 安装需要 Rust 工具链，不作为推荐安装路径）。
#
# 产物在 dist/，文件名形如 crab_cli-0.1.0.tar.gz。
set -eu

cd "$(dirname "$0")/../.."
mkdir -p dist
# 清掉旧 sdist：版本号变了以后旧包混在 dist 里会被一起上传。
rm -f dist/*.tar.gz

if command -v uv >/dev/null 2>&1; then
  uvx --from 'maturin>=1.9,<2.0' maturin sdist --out dist
else
  maturin sdist --out dist
fi

tarball=$(ls dist/*.tar.gz | head -n 1)

# 结构校验：sdist 缺文件时，在用户机器上构建才会报错，那时已经很难查。
# 这里只查「装出来必需」的文件，不追求覆盖全部源码。
for required in \
  LICENSE \
  README.md \
  pyproject.toml \
  Cargo.toml \
  Cargo.lock \
  python/crab/__init__.py \
  python/crab/__main__.py \
  crates/crab-py/src/lib.rs; do
  if ! tar -tzf "$tarball" | grep -q "/$required$"; then
    echo "sdist 缺少 $required：$tarball" >&2
    exit 1
  fi
done

ls -lh "$tarball"