#!/usr/bin/env bash
# fcmd 本地任务入口：Makefile 只做目标映射，实际逻辑都在这里。
# 兼容 Windows（Git Bash）与 Linux（CI 直接跑同一份）。
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT=$(pwd)

CMD=${1:-help}
shift || true
VERSION=""
DRY_RUN=0
FORCE=0

while [ $# -gt 0 ]; do
  case "$1" in
    --version|-v) VERSION=${2:-}; shift 2 ;;
    --dry-run|-n) DRY_RUN=1; shift ;;
    --force|-f) FORCE=1; shift ;;
    *) echo "未知参数: $1" >&2; exit 2 ;;
  esac
done

BOLD=$'\033[1m'; CYAN=$'\033[36m'; YELLOW=$'\033[33m'; RED=$'\033[31m'; GREEN=$'\033[32m'; DIM=$'\033[2m'; OFF=$'\033[0m'
step() { printf '\n%s==> %s%s\n' "$CYAN" "$*" "$OFF"; }
info() { printf '%s    %s%s\n' "$DIM" "$*" "$OFF"; }
warn() { printf '%s[warn] %s%s\n' "$YELLOW" "$*" "$OFF" >&2; }
die() { printf '%s[错误] %s%s\n' "$RED" "$*" "$OFF" >&2; exit 1; }
have() { command -v "$1" >/dev/null 2>&1; }

require() {
  for tool in "$@"; do
    have "$tool" || die "缺少命令 $tool"
  done
}

# 解释器解析：优先系统 python3，其次 python，最后交给 uv。
# Windows 上 python 常常不在 PATH，uv 是项目本来就要求的工具（uvx 分发）。
# 注意：Windows 的 App Execution Alias 会放一个假 python3.exe 在 PATH 里，
# 一跑就提示去 Microsoft Store 并返回非零——所以必须**实际执行一次**才算数。
PYTHON_BIN=""
python_usable() { "$@" -c "import sys; sys.exit(0)" >/dev/null 2>&1; }
resolve_python() {
  [ -n "$PYTHON_BIN" ] && return 0
  if have python3 && python_usable python3; then
    PYTHON_BIN=python3
  elif have python && python_usable python; then
    PYTHON_BIN=python
  elif have uv; then
    PYTHON_BIN="uv run --no-project python"
  else
    die "缺少可用的 Python 3.9+（或用 uv 提供一个）"
  fi
}

run_py() {
  resolve_python
  # $PYTHON_BIN 可能含空格（uv run --no-project python），故意不加引号。
  $PYTHON_BIN "$@"
}

# 列出本次改动涉及的路径（已跟踪 + 未跟踪），用于让门禁按路径跳过无判别力的步骤。
changed_paths() {
  { git diff --name-only; git diff --cached --name-only; git ls-files --others --exclude-standard; } 2>/dev/null | sort -u
}

# ---------------------------------------------------------------- 目标实现

cmd_help() {
  cat <<'EOF'
fcmd 任务入口（make <目标>）

开发
  make preflight          开工体检：工具链 + 脏工作区 + 快速门禁
  make check-fast         秒级门禁：台账 + 文档 + ADR + fmt + clippy（不含测试）
  make check              完整门禁：check-fast + cargo test
  make doc-lint           文档门禁：链接 / 锚点 / 表格列数 / 引用 / 体积
  make adr                ADR 一览：只列未落地的期（fcmd adr，首次会编译）
  make adr-check          ADR 落地校验：Status、代码落点、提交号（fcmd adr check）
  make constraint-check   硬约束台账校验（docs/CONSTRAINTS.md）
  make fmt                格式化（cargo fmt --all）
  make clippy             单独跑 clippy（-D warnings）
  make test               单独跑单测与 CLI E2E
  make doctor             工具链版本一览
  make audit              依赖漏洞审计（RustSec advisory-db）
  make hooks              安装 git 钩子（core.hooksPath=scripts/hooks）
  make gate-report        快速门禁耗时趋势（p50 / p90，最近 5 次）
  make feature-matrix     工具级 feature 矩阵（full / 最小 / 零工具 / 单工具）

分发（本项目特有的 L3 门禁）
  make wheel              构建 abi3 wheel 到 dist/
  make sdist              构建 sdist 到 dist/ 并校验必需文件齐全
  make wheel-smoke        wheel + uvx / python -m / import 四路冒烟 + 同源对照
  make build              构建独立二进制（target/release/fcmd）
  make binary             构建独立二进制归档（zip / tar.gz，ADR 0014）
  make installer-smoke    安装器冒烟（Linux：正常安装 + 三种拒绝路径）

版本
  make version            校验版本只有一个源（Cargo.toml 的 [workspace.package]）
  make bump               默认升 patch，只改版本文件
  make bump V=0.2.0       指定版本号
  make bump V=0.2.0 DRY=1 预演，不写盘

说明
  治理门禁里台账 / 文档是纯 stdlib 的 Python 脚本（scripts/check_*.py）；
  ADR 校验由 `fcmd adr check` 提供（Rust，首次会编译），不再有第二份脚本。
  发布流程见 docs/releasing.md；发版由人工执行，agent 不代跑。
EOF
}

cmd_version() {
  run_py scripts/verify_version.py
}

cmd_bump() {
  local args=()
  if [ -n "$VERSION" ]; then
    args+=("$VERSION")
  else
    args+=("$(next_patch_version)")
    info "未指定版本，默认升 patch：$(current_version) -> ${args[0]}"
  fi
  [ "$DRY_RUN" = 1 ] && args+=(--dry-run)
  [ "$FORCE" = 1 ] && args+=(--force)
  run_py scripts/bump_version.py "${args[@]}"
}

current_version() {
  sed -n '/^\[workspace\.package\]/,/^\[/p' Cargo.toml | sed -n 's/^version[[:space:]]*=[[:space:]]*"\(.*\)"/\1/p' | head -n 1
}

next_patch_version() {
  local cur; cur=$(current_version)
  [ -n "$cur" ] || die "无法从 Cargo.toml 读出版本号"
  echo "$cur" | awk -F. '{ printf "%s.%s.%d", $1, $2, $3 + 1 }'
}

cmd_doctor() {
  step "工具链"
  local missing=0
  for pair in "cargo:cargo --version" "rustc:rustc --version" "git:git --version"; do
    local tool=${pair%%:*}; local version_cmd=${pair#*:}
    if have "$tool"; then
      printf '%s    %-6s %s%s\n' "$DIM" "$tool" "$($version_cmd 2>&1 | head -n 1)" "$OFF"
    else
      printf '%s    %-6s 缺失%s\n' "$RED" "$tool" "$OFF"
      missing=1
    fi
  done
  if have uv; then
    printf '%s    %-6s %s%s\n' "$DIM" "uv" "$(uv --version 2>&1)"
  else
    warn "缺少 uv：无法验证 uvx 分发路径（make wheel 会失败）"
  fi
  resolve_python
  printf '%s    %-6s %s%s\n' "$DIM" "python" "$($PYTHON_BIN --version 2>&1)"
  [ "$missing" = 0 ] || return 3
  return 0
}

# 跑一个门禁步骤：成功只记耗时，失败才把输出原样倒出来。
# 成功时一行汇总，避免把真正的失败挤出屏幕；失败时只展开那一步。
_gate_step() {
  local name=$1; shift
  local out rc start end ms
  start=$(date +%s%N)
  out=$("$@" 2>&1); rc=$?
  end=$(date +%s%N)
  ms=$(( (end - start) / 1000000 ))
  if [ "$rc" -ne 0 ]; then
    printf '\n%s==> 失败：%s（%d ms）%s\n' "$CYAN" "$name" "$ms" "$OFF" >&2
    printf '%s\n' "$out"
    return "$rc"
  fi
  GATE_TIMINGS="${GATE_TIMINGS}${name} ${ms}ms  "
  return 0
}

cmd_check_fast() {
  local rc=0 start end
  start=$(date +%s%N)
  GATE_TIMINGS=""
  require cargo || return 1
  resolve_python

  _gate_step "constraints" run_py scripts/check_constraints.py || rc=1
  _gate_step "docs" run_py scripts/check_docs.py || rc=1
  _gate_step "adr" cargo run --quiet -p fcmd-cli -- adr check || rc=1
  _gate_step "fmt" cargo fmt --all -- --check || rc=1
  _gate_step "clippy" cargo clippy -p fcmd-core -p fcmd-cli --all-targets -- -D warnings || rc=1

  end=$(date +%s%N)
  local total=$(( (end - start) / 1000000 ))
  _gate_record "$total"

  if [ "$rc" -ne 0 ]; then
    printf 'GATE FAIL  %d ms  %s\n' "$total" "$GATE_TIMINGS" >&2
    printf '只修根因；不要绕开检查。\n' >&2
    return 1
  fi
  printf '%sGATE ok%s  %d ms  %s\n' "$GREEN" "$OFF" "$total" "$GATE_TIMINGS"
  return 0
}

cmd_check() {
  # check-fast 在 if 上下文里会关掉 set -e，失败直接退出即可。
  if ! cmd_check_fast; then
    die "快速门禁未通过，先修它再跑完整门禁"
  fi
  local failed=0
  step "cargo test"
  local out
  out=$(cargo test -p fcmd-core -p fcmd-cli 2>&1) || failed=1
  printf '%s\n' "$out" | grep -E "^(test result|error|FAILED)" || true
  if [ "$failed" -ne 0 ]; then
    printf '%s\n' "$out" | tail -n 40
    die "测试未通过。只修根因；不要绕开检查。"
  fi
  info "通过。改了 pyproject / fcmd-py / python 时另跑 make wheel-smoke。"
}

cmd_fmt() { require cargo; cargo fmt --all; info "已格式化"; }

cmd_clippy() {
  require cargo
  cargo clippy -p fcmd-core -p fcmd-cli --all-targets -- -D warnings
}

cmd_test() {
  require cargo
  cargo test -p fcmd-core -p fcmd-cli
}

cmd_doc_lint() { run_py scripts/check_docs.py; }

cmd_constraint_check() { run_py scripts/check_constraints.py; }

# ADR 规则只有一份实现：fcmd adr（Rust，ADR 0015）。make 只做转发别名；
# 首次调用会编译 debug 二进制，直接跑 `cargo run -p fcmd-cli -- adr` 等价。
cmd_adr() { require cargo; cargo run --quiet -p fcmd-cli -- adr; }

cmd_adr_check() { require cargo; cargo run --quiet -p fcmd-cli -- adr check; }

cmd_feature_matrix() { sh scripts/ci/check-features.sh; }

cmd_binary() { require cargo; cargo run --quiet --release -p fcmd-cli -- release --ci binary; }

cmd_installer_smoke() { sh scripts/ci/installer-smoke.sh; }

cmd_audit() {
  require cargo
  have cargo-audit || die "缺少 cargo-audit：cargo install cargo-audit --locked"
  # 国内网络直连 GitHub 常被重置；允许用 FCMD_AUDIT_DB_URL 指向镜像。
  if [ -n "${FCMD_AUDIT_DB_URL:-}" ]; then
    info "advisory-db：$FCMD_AUDIT_DB_URL"
    cargo audit --url "$FCMD_AUDIT_DB_URL"
  else
    cargo audit
  fi
}

cmd_hooks() {
  [ -d scripts/hooks ] || die "找不到 scripts/hooks"
  chmod +x scripts/hooks/* 2>/dev/null || true
  git config core.hooksPath scripts/hooks
  info "已设置 core.hooksPath=scripts/hooks"
  info "提交时会跑：治理门禁（台账 + 文档）与 cargo fmt --check"
  info "卸载：git config --unset core.hooksPath"
}

_gate_record() {
  local total=$1
  mkdir -p .dev 2>/dev/null || return 0
  printf '{"at":"%s","total_ms":%s,"steps":"%s"}\n' \
    "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$total" "$GATE_TIMINGS" >> .dev/gate-timings.jsonl 2>/dev/null || true
}

cmd_gate_report() {
  local f=".dev/gate-timings.jsonl"
  [ -f "$f" ] || { info "还没有记录（先跑一次 make check-fast）。"; return 0; }
  run_py - "$f" <<'PY'
import json
import sys

rows = []
for line in open(sys.argv[1], encoding="utf-8"):
    line = line.strip()
    if not line:
        continue
    try:
        rows.append(json.loads(line))
    except json.JSONDecodeError:
        continue

if not rows:
    print("没有可解析的记录")
    raise SystemExit(0)

times = sorted(row["total_ms"] for row in rows)


def percentile(q: float) -> int:
    return times[min(len(times) - 1, int(q * len(times)))]


print(
    f"运行 {len(rows)} 次  最近 {rows[-1]['total_ms']} ms  "
    f"p50 {percentile(0.5)} ms  p90 {percentile(0.9)} ms  最慢 {times[-1]} ms"
)
for row in rows[-5:]:
    print(f"  {row['at']}  {row['total_ms']:>6} ms  {row['steps']}")
PY
}

cmd_wheel() {
  require uv
  cargo run --quiet --release -p fcmd-cli -- release --ci wheel
}

cmd_sdist() {
  require uv
  cargo run --quiet --release -p fcmd-cli -- release --ci sdist
}

cmd_wheel_smoke() {
  cmd_wheel
  sh scripts/ci/wheel-smoke.sh
}

cmd_build() {
  require cargo
  cargo build --release -p fcmd-cli
  info "二进制在 cargo 的 target 目录（默认 target/release/fcmd，Windows 为 fcmd.exe）"
}

cmd_preflight() {
  local failed=0

  step "1/4 工具链"
  cmd_doctor || failed=1

  step "2/4 工作区"
  local dirty
  dirty=$(git status --porcelain 2>/dev/null | wc -l | tr -d ' ')
  if [ "$dirty" = "0" ]; then
    info "干净"
  else
    warn "有 $dirty 处未提交改动（开工前确认它们属于谁）"
    git status --porcelain | head -n 5
  fi

  step "3/4 快速门禁"
  if cmd_check_fast; then
    info "基线绿"
  else
    warn "快速门禁是红的：先把基线修绿，再开始新改动"
    failed=1
  fi

  step "4/4 结论"
  if [ "$failed" -ne 0 ]; then
    printf '%sPREFLIGHT FAIL%s 先处理上面标出的项\n' "$RED" "$OFF" >&2
    return 1
  fi
  printf '%sPREFLIGHT OK%s 可以开工\n' "$GREEN" "$OFF"
}

cmd_clean() {
  rm -rf dist .dev
  info "已删除 dist/ 与 .dev/（target/ 与 .venv/ 保留，用 cargo clean / 手动删）"
}

case "$CMD" in
  help) cmd_help ;;
  version) cmd_version ;;
  bump) cmd_bump ;;
  doctor) cmd_doctor ;;
  audit) cmd_audit ;;
  preflight) cmd_preflight ;;
  check) cmd_check ;;
  check-fast) cmd_check_fast ;;
  fmt) cmd_fmt ;;
  clippy) cmd_clippy ;;
  test) cmd_test ;;
  doc-lint) cmd_doc_lint ;;
  constraint-check) cmd_constraint_check ;;
  adr) cmd_adr ;;
  adr-check) cmd_adr_check ;;
  hooks) cmd_hooks ;;
  gate-report) cmd_gate_report ;;
  feature-matrix) cmd_feature_matrix ;;
  binary) cmd_binary ;;
  installer-smoke) cmd_installer_smoke ;;
  wheel) cmd_wheel ;;
  sdist) cmd_sdist ;;
  wheel-smoke) cmd_wheel_smoke ;;
  b|build) cmd_build ;;
  clean) cmd_clean ;;
  *)
    echo "未知目标：$CMD" >&2
    cmd_help >&2
    exit 2
    ;;
esac