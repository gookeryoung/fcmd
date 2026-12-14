# CNB 云原生开发基础镜像。
#
# 固定 Rust 1.100.0（与 rust-toolchain.toml 一致），预装 Python 3 与 uv。
# 不用「一切预装」的重镜像：uv 自己会在首次使用时装解释器，
# 这样升级 Python 不需要重建镜像。
FROM rust:1.100.0-bookworm

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        openssh-server \
        ca-certificates \
        curl \
        git \
        build-essential \
        python3 \
        python3-venv \
    && rm -rf /var/lib/apt/lists/*

# uv 装到 ~/.local/bin，再挪到系统 PATH，保证非登录 shell 也能找到。
RUN curl -LsSf https://astral.sh/uv/install.sh | sh \
    && mv /root/.local/bin/uv /usr/local/bin/uv \
    && mv /root/.local/bin/uvx /usr/local/bin/uvx \
    && uv --version

ENV CARGO_TERM_COLOR=always