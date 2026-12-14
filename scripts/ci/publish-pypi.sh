#!/bin/sh
# 把 dist/ 下的 wheel 与 sdist 发布到 PyPI（只由 tag_push 的发版流水线调用）。
#
# 令牌来源：CNB 密钥仓库 → .cnb.yml 的 imports → 环境变量 PYPI_TOKEN。
# 没有令牌时**跳过而不是失败**：密钥仓库只能由账号本人在 Web 创建（平台禁止 clone/push），
# 配置可能晚于代码；发版本身（CNB Release）不该被这一步拖红。
#
# --check-url 让 PyPI 上已存在的文件自动跳过，于是同一版本可以由不同机器「补发」：
# Linux wheel 由 CNB 发、Windows wheel 由本机发，顺序无关，重跑流水线也不会报错。
set -eu

cd "$(dirname "$0")/../.."

[ -d dist ] || { echo "缺少 dist/" >&2; exit 1; }

files=$(find dist -maxdepth 1 -type f \( -name '*.whl' -o -name '*.tar.gz' \) | sort)
[ -n "$files" ] || { echo "dist/ 里没有可发布产物" >&2; exit 1; }

if [ -z "${PYPI_TOKEN:-}" ]; then
  echo "[跳过] 未注入 PYPI_TOKEN，PyPI 发布未执行。已构建的产物仍会随 CNB Release 发布。"
  echo "        配置方法见 docs/releasing.md §0：密钥仓库建 pypi.yml，再给 release 流水线加 imports。"
  exit 0
fi

if ! command -v uv >/dev/null 2>&1; then
  echo "安装 uv…"
  # python:3.13-slim 里没有 curl，优先用 pip 装（uv 在 PyPI 有 wheel）。
  if command -v pip >/dev/null 2>&1; then
    pip install --quiet --disable-pip-version-check uv
  else
    curl -LsSf https://astral.sh/uv/install.sh | sh
    PATH="$HOME/.local/bin:$PATH"
    export PATH
  fi
fi

uv --version

# 令牌只经环境变量传入，不出现在命令行参数里。
# shellcheck disable=SC2086
UV_PUBLISH_TOKEN="$PYPI_TOKEN" uv publish \
  --check-url "https://pypi.org/simple/fcmd/" \
  $files

echo "PyPI 发布完成：本次提交的文件见上，已存在的文件被跳过。"