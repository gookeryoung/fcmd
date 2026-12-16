#!/bin/sh
# 完整静态门禁 + 单测 + feature 矩阵，供 tag 发版流水线做最后一道闸。
#
# 前四步（check / fmt / clippy / test）与本地 `make check` 同口径：直接转发到
# scripts/make.sh，避免两处命令各写一遍后漂移。make.sh 需要 bash（数组语法），
# CNB 的 rust 镜像自带；这里用 bash 显式调，不依赖 `make`。
#
# 排除 fcmd-py：它需要 Python 头文件，由 ci-python / release --ci wheel 单独验证，
# 这里只保证纯 Rust 的两个 crate 干净。
set -eu

cd "$(dirname "$0")/../.."

bash scripts/make.sh check
sh scripts/ci/check-features.sh