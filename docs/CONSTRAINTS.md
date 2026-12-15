# 硬约束台账（CONSTRAINTS）

> 全仓硬约束的**唯一编号源**：`AGENTS.md`、`docs/adr/*`、`.agents/skills/*` 引用约束一律写 `H#`，
> 台账外只允许「一句话摘要 + H#」，不复制完整口径。
> `fcmd check constraints` 校验本台账（列头、编号唯一、校验命令存在），并入 `make check-fast`；
> `make constraint-check` 只是它的转发别名（ADR 0020）。
> 变更规则：H 条目的新增 / 修改 / 删除属口径变更，**须人工确认**，不得由 agent 自行放宽；
> 删除后编号不复用，在文末「已删除」记一行。
>
> 只登记**已被违反过、或违反代价极高**的约束。想加一条之前先问：它挡住过一次真实事故吗？

## 使用方式

- **开工前对表**：设计若触碰任一 H#，先核对口径再动手。
- **提交前自查**：「校验」列写 `make` 命令的，跑绿；写 `人工:` 的，在收工汇报里标注并等确认。
- **冲突处理**：两条约束冲突从严；硬约束与 ADR 冲突时先改 ADR 与本台账，再写码。

## 分发与形态

| # | 约束 | 校验 | 来源 |
|---|---|---|---|
| H1 | 只有一个 CLI 入口 `fcmd` 与一个 PyPI 发行包 `fcmd`；不得为单个工具新增发行包或第二个 console script | `人工:审查 pyproject.toml 的 [project.scripts]` | ADR 0001 D1 / D3、ADR 0008 |
| H2 | wheel 必须自包含：`uvx --from <wheel> fcmd` 在没装 Rust 工具链的机器上可用，不依赖系统 Python 包 | `make wheel-smoke` | ADR 0001 D2 |
| H3 | wheel 形态与独立二进制必须同源：同一命令的 stdout（除 doctor 的 runtime 行与 Python 形态的解释器检查行）与退出码一致 | `make wheel-smoke` | ADR 0001 D2、ADR 0013 I2 |
| H4 | 工具实现只在 Rust：`python/` 与 `crates/fcmd-py` 不得出现参数解析、业务分支或输出格式 | `人工:审查 diff` | ADR 0001 D4 |

## 契约与稳定

| # | 约束 | 校验 | 来源 |
|---|---|---|---|
| H5 | 每个工具都支持 `--json`；信封字段固定为 `ok` / `tool` / `version` / `data` 或 `error` | `make check` | S0001 / ADR 0012 |
| H6 | 退出码语义不得改：0 成功 / 1 失败 / 2 用法 / 3 前置条件 / 4 数据 / 5 检查不通过 / 70 内部 | `make check` | S0001 / ADR 0012 / ADR 0018 |
| H7 | 测试隔离：通过 `FCMD_HOME` 指向临时目录，不读写真实 `~/.fcmd`，不联网 | `人工:审查 tests` | ADR 0001 I6 |

## 工程门禁

| # | 约束 | 校验 | 来源 |
|---|---|---|---|
| H8 | `cargo fmt --check` 与 `cargo clippy -- -D warnings` 是门禁；禁止 `#[ignore]`、注释断言、放宽阈值 | `make check-fast` | `AGENTS.md` §5 |
| H9 | 不在仓库写密钥 / 令牌 / 个人路径；PyPI 发布用 OIDC 或仓库 Secret | `人工:审查 diff` | ADR 0009 I2 / AGENTS.md §5.6 |
| H10 | 版本只有一个源（`Cargo.toml` 的 `[workspace.package]`）；crate 与 pyproject 禁止手写版本号 | `make version` | S0002 / ADR 0013 |
| H11 | 公共行为、CLI 契约、分发方式变更须同轮更新测试、S0001 / S0002 与 ADR 落地状态 | `人工:审查 diff` | `AGENTS.md` §5 |
| H12 | 保持 MSRV 1.90：不使用更新的 std / 依赖 API（CI 只在 1.100 验证，靠 review 把住） | `人工:审查 diff` | `AGENTS.md` §5 |

## 已删除

| # | 原因 | 日期 |
|---|---|---|
| — | 暂无 | — |