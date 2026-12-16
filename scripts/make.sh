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
BASELINE=""
RUNS=""
SCENARIOS=""

while [ $# -gt 0 ]; do
  case "$1" in
    --version|-v) VERSION=${2:-}; shift 2 ;;
    --dry-run|-n) DRY_RUN=1; shift ;;
    --force|-f) FORCE=1; shift ;;
    --baseline) BASELINE=${2:-}; shift 2 ;;
    --runs) RUNS=${2:-}; shift 2 ;;
    --scenarios) SCENARIOS=${2:-}; shift 2 ;;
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

# 非 Linux 主机上补查的 Linux 目标：与 CI 的 clippy 同 crate 范围，
# 提前暴露 `cfg(target_os = "linux")` / Unix 分支与测试在 Linux 下的编译与 clippy 问题。
LINUX_CLIPPY_TARGET=x86_64-unknown-linux-gnu
is_linux_host() { [ "$(uname -s)" = "Linux" ]; }
require_linux_target() {
  have rustup || die "缺少 rustup，无法检查 Linux 交叉编译目标 $LINUX_CLIPPY_TARGET"
  if ! rustup target list --installed 2>/dev/null | grep -qx "$LINUX_CLIPPY_TARGET"; then
    die "缺少 Linux 交叉检查目标 $LINUX_CLIPPY_TARGET：先运行 rustup target add $LINUX_CLIPPY_TARGET"
  fi
}

# 找可用的 Python 解释器，结果写进全局数组 PY_CMD：优先 python3 / python，
# 回退 uv 管理的解释器。找不到时返回 1。
PY_CMD=()
resolve_python() {
  if have python3 && python3 -c "import sys; sys.exit(0)" >/dev/null 2>&1; then
    PY_CMD=(python3)
  elif have python && python -c "import sys; sys.exit(0)" >/dev/null 2>&1; then
    PY_CMD=(python)
  elif have uv; then
    PY_CMD=(uv run --no-project python)
  else
    return 1
  fi
}

# 转发到 fcmd CLI：debug 构建（治理门禁等）与 release 构建（分发阶段）各一个入口。
fcmd_run() {
  require cargo
  cargo run --quiet -p fcmd-cli -- "$@"
}

fcmd_ci() {
  require cargo
  cargo run --quiet --release -p fcmd-cli -- release --ci "$@"
}

# ---------------------------------------------------------------- 目标实现

cmd_help() {
  cat <<'EOF'
fcmd 任务入口（make <目标>）

开发
  make preflight          开工体检：工具链 + 脏工作区 + 快速门禁
  make check-fast         内环门禁：文档 / 台账 / 版本 / ADR / 命令 + fmt + clippy（不含测试）
                          非 Linux 主机自动追加 Linux 目标交叉 clippy
  make check              完整门禁：check-fast + cargo test
  make doc-lint           文档门禁：链接 / 锚点 / 表格列数 / 引用 / 体积（fcmd check docs）
  make adr                ADR 一览：只列未落地的期（fcmd adr，首次会编译）
  make adr-check          ADR 落地校验：Status、代码落点、提交号（fcmd adr check；fcmd check adr 等价）
  make constraint-check   硬约束台账校验（fcmd check constraints）
  make fmt                格式化（cargo fmt --all）
  make clippy             单独跑 clippy（-D warnings；非 Linux 主机同时检查 Linux 目标）
  make test               单独跑单测与 CLI E2E
  make doctor             工具链版本一览
  make audit              依赖漏洞审计（RustSec advisory-db）
  make hooks              安装 git 钩子（core.hooksPath=scripts/hooks）
  make gate-report        快速门禁耗时趋势（p50 / p90，最近 5 次）
  make feature-matrix     工具级 feature 矩阵（full / 最小 / 零工具 / 单工具）
  make bench              性能基线：release 二进制跑固定场景（结果写临时文件）
  make bench-compare BASELINE=<file>
                          对比基线（环境元数据必须一致，ADR 0029）

分发（本项目特有的 L3 门禁）
  make wheel              构建 abi3 wheel 到 dist/
  make sdist              构建 sdist 到 dist/ 并校验必需文件齐全
  make wheel-smoke        wheel + uvx / python -m / import 四路冒烟 + 同源对照
  make build              构建独立二进制（target/release/fcmd）
  make binary             构建独立二进制归档（zip / tar.gz，ADR 0014）
  make installer-smoke    安装器冒烟（Linux：正常安装 + 三种拒绝路径）

版本
  make version            校验版本只有一个源（Cargo.toml 的 [workspace.package]；即 fcmd check version）
  make bump               默认升 patch，同步 workspace 版本与 Cargo.lock
  make bump V=0.2.0       指定版本号
  make bump V=0.2.0 DRY=1 预演，不写盘

说明
  治理门禁只有一份实现：文档 / 台账 / ADR 都由 `fcmd check` 跑（ADR 0020）；
  ADR 规则仍住在 crates/fcmd-cli/src/tools/repo/adr/，`fcmd adr check` 是同一份实现的单入口。
  make 目标与 CI 的治理阶段都只做转发，首次调用会编译 fcmd。
  发布流程见 docs/releasing.md；发版由人工执行，agent 不代跑。
EOF
}

cmd_version() {
  fcmd_run check version
}

cmd_bump() {
  local args=()
  [ -n "$VERSION" ] && args+=("$VERSION")
  [ "$DRY_RUN" = 1 ] && args+=(--dry-run)
  [ "$FORCE" = 1 ] && args+=(--force)
  cargo run --quiet --release -p fcmd-cli -- bump "${args[@]}"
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
  if resolve_python; then
    printf '%s    %-6s %s%s\n' "$DIM" "python" "$("${PY_CMD[@]}" --version 2>&1)" "$OFF"
  else
    warn "缺少可用的 Python：PyO3 构建需要 3.10+（或用 uv 提供一个）"
  fi
  if ! is_linux_host; then
    if have rustup && rustup target list --installed 2>/dev/null | grep -qx "$LINUX_CLIPPY_TARGET"; then
      printf '%s    %-6s %s%s\n' "$DIM" "target" "$LINUX_CLIPPY_TARGET" "$OFF"
    else
      warn "缺少 Linux 交叉检查目标：运行 rustup target add $LINUX_CLIPPY_TARGET"
    fi
  fi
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

  _gate_step "check" cargo run --quiet -p fcmd-cli -- check || rc=1
  _gate_step "fmt" cargo fmt --all -- --check || rc=1
  _gate_step "clippy" cmd_clippy_host || rc=1
  if ! is_linux_host; then
    _gate_step "clippy-linux" cmd_clippy_linux || rc=1
  fi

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

cmd_clippy_host() {
  require cargo
  cargo clippy -p fcmd-core -p fcmd-cli --all-targets -- -D warnings
}

cmd_clippy_linux() {
  require cargo
  require_linux_target
  cargo clippy -p fcmd-core -p fcmd-cli --all-targets --target "$LINUX_CLIPPY_TARGET" -- -D warnings
}

cmd_clippy() {
  cmd_clippy_host || return 1
  if ! is_linux_host; then
    cmd_clippy_linux || return 1
  fi
}

cmd_test() {
  require cargo
  cargo test -p fcmd-core -p fcmd-cli
}

cmd_doc_lint() { fcmd_run check docs; }

cmd_constraint_check() { fcmd_run check constraints; }

# ADR 规则只有一份实现：fcmd adr（Rust，ADR 0015）。make 只做转发别名；
# 首次调用会编译 debug 二进制，直接跑 `cargo run -p fcmd-cli -- adr` 等价。
cmd_adr() { fcmd_run adr; }

cmd_adr_check() { fcmd_run adr check; }

cmd_feature_matrix() { sh scripts/ci/check-features.sh; }

cmd_binary() { fcmd_ci binary; }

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
  # 纯 awk：不依赖 Python；解析失败的行直接跳过，行为与旧实现一致。
  awk '
    {
      if (!match($0, /"at":"[^"]*"/)) next
      at = substr($0, RSTART + 6, RLENGTH - 7)
      if (!match($0, /"total_ms":[0-9]+/)) next
      total = substr($0, RSTART + 11, RLENGTH - 11) + 0
      if (match($0, /"steps":"[^"]*"/)) {
        steps = substr($0, RSTART + 9, RLENGTH - 10)
      } else {
        steps = ""
      }
      n += 1
      ats[n] = at
      totals[n] = total
      labels[n] = steps
    }
    END {
      if (n == 0) {
        print "没有可解析的记录"
        exit 0
      }
      for (i = 1; i <= n; i++) sorted[i] = totals[i]
      for (i = 1; i <= n; i++)
        for (j = i + 1; j <= n; j++)
          if (sorted[j] < sorted[i]) {
            tmp = sorted[i]; sorted[i] = sorted[j]; sorted[j] = tmp
          }
      p50 = int(0.5 * n) + 1; if (p50 > n) p50 = n
      p90 = int(0.9 * n) + 1; if (p90 > n) p90 = n
      printf "运行 %d 次  最近 %d ms  p50 %d ms  p90 %d ms  最慢 %d ms\n", n, totals[n], sorted[p50], sorted[p90], sorted[n]
      start = n - 4; if (start < 1) start = 1
      for (i = start; i <= n; i++)
        printf "  %s  %6d ms  %s\n", ats[i], totals[i], labels[i]
    }
  ' "$f"
}

cmd_wheel() {
  require uv
  fcmd_ci wheel
}

cmd_sdist() {
  require uv
  fcmd_ci sdist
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

_bench_run() {
  resolve_python || die "缺少可用的 Python 3.10+（或用 uv 提供一个）"
  "${PY_CMD[@]}" scripts/ci/bench.py "$@"
}

cmd_bench() {
  require cargo
  local -a args=()
  [ -n "$RUNS" ] && args+=(--runs "$RUNS")
  [ -n "$SCENARIOS" ] && args+=(--scenarios "$SCENARIOS")
  local tmp
  tmp=$(mktemp "${TMPDIR:-/tmp}/fcmd-bench-XXXXXX.json")
  _bench_run "${args[@]}" --out "$tmp"
  info "性能基线结果：$tmp"
}

cmd_bench_compare() {
  require cargo
  [ -n "$BASELINE" ] || die "用法：make bench-compare BASELINE=docs/benchmarks/<日期>-<os>-<arch>.json"
  local -a args=(--compare "$BASELINE")
  [ -n "$RUNS" ] && args+=(--runs "$RUNS")
  [ -n "$SCENARIOS" ] && args+=(--scenarios "$SCENARIOS")
  _bench_run "${args[@]}"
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
  bench) cmd_bench ;;
  bench-compare) cmd_bench_compare ;;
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