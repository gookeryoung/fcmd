# ADR 0007: 依赖漏洞审计用 cargo-audit + GitHub 周期任务

Status: Implemented
Date: 2026-12-14
Related: `scripts/make.sh`、`.github/workflows/audit.yml`、[ADR 0002](0002-agent-workflow-and-ci-templates.md)、[S0002](../specs/0002-distribution.md)

## 背景

fcmd 的依赖里包括 PyO3、clap、serde、toml 等会处理外部输入或参与构建的 crate。
P1 引入 `toml` 与 `clap_complete` 后，依赖面扩大，需要一个可重复的漏洞检查，而不是靠偶尔想起来跑一次。

本机直连 GitHub 的 RustSec advisory-db 不稳定（TLS handshake 失败），审计必须支持镜像；
CNB 已经承担日常门禁，不应为审计再装一套工具、再跑一遍重复任务。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | 审计工具 | `cargo audit`（RustSec） | 只做漏洞匹配，配置面小；CI 有官方 action | `cargo-deny`：还能管许可证与重复依赖，但配置复杂，当前只需要漏洞；`cargo outdated`：只报新版本，不报漏洞 | `scripts/make.sh` |
| D2 | 本地入口 | `make audit`，支持 `FCMD_AUDIT_DB_URL` 覆盖库地址 | 国内直连 GitHub 不稳定；镜像只需换 URL | 写死官方 URL：本机跑不通；把镜像地址提交进仓库：对其他网络环境不友好 | `scripts/make.sh` |
| D3 | CI 触发 | GitHub `audit.yml`：Cargo 清单/锁文件/workflow 变更、每周一 03:00 UTC、手动 | 依赖变更立即查；周期查新公告；不阻塞每次 push | 每次 push 都跑：网络抖动会拖慢开发；只在发版前跑：公告可能已经滞后数周 | `.github/workflows/audit.yml` |
| D4 | CNB 是否重复 | 不在 CNB 跑 audit | CNB 已跑构建与测试；审计放 GitHub 避免双份工具安装与双份失败重试 | 两边都跑：同一份 advisory-db 下两次，收益为零 | `.cnb.yml`（不新增 stage） |
| D5 | 漏洞处理 | 人工评估：升级 / 替换 / 记录例外；不自动 ignore | 自动 ignore 会把真实风险变成静默；升级可能破坏 MSRV 或 API | 发现即阻断所有合并：没有修复窗口；自动 `--ignore`：风险被隐藏 | `docs/releasing.md` |

## 不变量

- **I1 可复现**：审计基于 `Cargo.lock`，本地与 CI 使用同一份锁文件。
- **I2 库可替换**：镜像只通过 `FCMD_AUDIT_DB_URL` 注入，不写进任何提交文件。
- **I3 不静默豁免**：任何 `--ignore` 必须在本 ADR 或发布记录里写明理由与到期时间。
- **I4 不阻断日常**：审计失败要报告，但不作为每次 push 的必过门禁；发版前必须为绿。

## 方案

```bash
# 本地
make audit
# 网络不通时
FCMD_AUDIT_DB_URL=https://ghfast.top/https://github.com/RustSec/advisory-db.git make audit
```

```yaml
# .github/workflows/audit.yml（要点）
on:
  push:
    paths: [Cargo.toml, Cargo.lock, .github/workflows/audit.yml]
  pull_request:
    paths: [Cargo.toml, Cargo.lock, .github/workflows/audit.yml]
  schedule:
    - cron: "0 3 * * 1"
  workflow_dispatch:
permissions:
  contents: read
  checks: write   # push / PR：写 Check Run
  issues: write   # schedule：按告警建 Issue
jobs:
  audit:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: rustsec/audit-check@v2.0.0
```

### 兼容与迁移

P1 之前没有审计，无迁移。`make audit` 依赖本机已安装 `cargo-audit`；未安装时给出安装提示并以非零退出。

### 边界与例外

- 审计只覆盖 Rust 依赖；Python 侧只有标准库与 maturin 构建依赖，暂不纳入。
- 不检查许可证兼容性（MIT 项目对依赖许可证的要求另议）。
- 2026-12-14 实测：加载 1643 条公告、扫描 66 个依赖、退出 0；这是一次快照，不是长期承诺。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| 本地 | `make audit` 退出 0 / 非 0 可区分 | `scripts/make.sh` |
| 镜像 | `FCMD_AUDIT_DB_URL` 指向镜像仍能加载 | 本地实测（已通过） |
| CI | 路径触发、周期触发、手动触发 | `.github/workflows/audit.yml` |
| 语法 | workflow YAML 可解析 | `yamllint -d relaxed` |

## 分期

| 期 | 内容 | 风险 |
|---|---|---|
| **P1** | 本地 `make audit`、镜像支持、GitHub 周期任务 | 低：工具成熟，失败不影响日常门禁 |

## 后果

- **正向**：依赖变更与新增公告都能被发现；镜像让国内网络可跑；CNB 不重复。
- **负向**：多一条 GitHub workflow；`cargo-audit` 需要单独安装；周期任务可能因 GitHub 网络失败而红。
- **风险与缓解**：advisory-db 本身可能误报——按 D5 人工评估，不自动豁免。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P1 | 已落地 | `scripts/make.sh`、`.github/workflows/audit.yml` | `make audit` | `f9af2fd` |

## 交接（会话结束更新）

- 当前阶段：P1 已完成
- 已完成：本地审计、镜像变量、GitHub 周期任务、文档口径
- 下一步：发版前把 `make audit` 纳入检查清单；出现漏洞时在本 ADR 追加处理记录
- 已知坑：直连 GitHub 可能 TLS 失败；`cargo search` 因 ustc 镜像报错，不要用它验证 crate 是否存在；GitHub 仓库的 `GITHUB_TOKEN` 默认只读，audit-check 报出告警（如 unmaintained）时会写 Check Run，缺 `checks: write` 会以 `Resource not accessible by integration`（403）失败，周期触发建 Issue 还需 `issues: write`（2026-12-18 修复）