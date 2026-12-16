#!/bin/sh
# 完整静态门禁 + 单测，与本地 `make check` 同口径（另加 feature 矩阵），供 tag 发版流水线做最后一道闸。
#
# 排除 fcmd-py：它需要 Python 头文件，由 ci-python / release --ci wheel 单独验证，
# 这里只保证纯 Rust 的两个 crate 干净。
set -eu

cd "$(dirname "$0")/../.."

cargo run --quiet -p fcmd-cli -- check
cargo fmt --all -- --check
cargo clippy -p fcmd-core -p fcmd-cli --all-targets -- -D warnings
cargo test -p fcmd-core -p fcmd-cli
sh scripts/ci/check-features.sh