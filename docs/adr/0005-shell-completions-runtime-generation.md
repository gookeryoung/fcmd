# ADR 0005: Shell 补全在运行时生成，不修改用户 rc

Status: Implemented
Date: 2026-12-14
Related: `crates/fcmd-cli/src/tools/builtin/completions.rs`、`crates/fcmd-cli/src/lib.rs`、[S0001](../specs/0001-cli-contract.md)

## 背景

fcmd 是子命令工具，用户要记 `json` / `wc` / `config` 的参数。补全能显著降低使用成本，
但补全脚本一旦和 clap 命令树分家，就会在每次加参数后悄悄过期。

另一个问题是安装方式：`uvx fcmd` 是临时环境，没有可靠的「安装后钩子」可以写 rc 文件；
Windows 的 PowerShell 配置路径又与 Unix 完全不同。补全必须能在任意时刻按需生成。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | 生成方式 | 用 `clap_complete 4.6` 从同一棵 clap 命令树生成 | 命令树是唯一事实源，加参数不会漂移 | 手写五份补全脚本：必然过期；解析 `--help` 文本：脆弱且慢 | `crates/fcmd-cli/src/tools/builtin/completions.rs` |
| D2 | 输出行为 | 只把脚本写到 stdout，不自动改 `.bashrc` / `$PROFILE` | 改用户 rc 是副作用，需要备份、去重、跨平台路径，且可能破坏用户配置 | 提供 `--install`：要处理五种 shell 的路径与幂等；安装时自动写：用户不知情 | 同上 |
| D3 | 支持的 shell | bash、zsh、fish、PowerShell、elvish | clap_complete 原生支持；覆盖 Win + Linux 主流环境 | 只支持 bash：Windows 用户没有补全；额外支持 nushell：当前无需求 | 同上 |
| D4 | 与 `--json` 的关系 | 文本模式只输出脚本；`--json` 信封里放 `{shell, script}` | 保持「文本可直接 source、JSON 可程序处理」两种用法 | 文本模式加提示语：重定向到文件会污染脚本；JSON 里转义丢失：不能直接落盘 | `crates/fcmd-cli/src/tools/builtin/completions.rs` |
| D5 | 依赖 | 接受 `clap_complete`，与 `toml` 同批引入 | 用户批准；两者合计使 wheel 481→708 KB，启动 108–122 ms | 自己拼脚本：五套语法与转义，维护成本远高于 227 KB | `Cargo.toml` |

## 不变量

- **I1 同源**：补全必须从 `crate::command()` 生成，禁止维护第二份命令/参数表。
- **I2 无副作用**：`fcmd completions <shell>` 只写 stdout，不创建、不修改任何文件。
- **I3 脚本纯净**：文本模式 stdout 只有脚本本身，提示与错误走 stderr。
- **I4 信封一致**：`--json` 失败时仍走标准错误信封，`tool` 为 `completions`。

## 方案

```text
fcmd completions bash        # 直接 source / 重定向
fcmd completions powershell  # Windows 追加到 $PROFILE
fcmd completions zsh --json  # {"ok":true,"tool":"completions","data":{"shell":"zsh","script":"..."}}
```

用户侧一次性动作（文档给示例，工具不代做）：

```bash
# bash
source <(fcmd completions bash)
# 或持久化
fcmd completions bash > ~/.local/share/bash-completion/completions/fcmd
```

```powershell
fcmd completions powershell | Out-String | Invoke-Expression
```

### 兼容与迁移

P0 没有补全，无迁移。新增子命令时不需要改补全代码，重新生成即可。

### 边界与例外

- 补全只覆盖参数名与子命令，不补全文件内容或动态候选值。
- elvish 生成物可用但不作为主推 shell；README 只列 bash / zsh / fish / PowerShell。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| E2E | 五种 shell 都退出 0 且输出非空 | `crates/fcmd-cli/tests/cli_e2e/main.rs` |
| E2E | `--json` 信封含 `shell` 与 `script` | 同上 |
| 契约 | 文本模式 stdout 不含提示语 | 同上 |
| 人工 | bash / PowerShell 各 source 一次，补全可用 | 发版前检查清单 |

## 分期

| 期 | 内容 | 风险 |
|---|---|---|
| **P1** | 五 shell 生成、`--json`、E2E、文档 | 低：clap_complete 成熟，边界清楚 |

## 后果

- **正向**：补全永远跟命令树同步；不碰用户配置；uvx 临时环境也能用。
- **负向**：用户要自己执行一次重定向；wheel 体积增加（与配置系统共同承担）。
- **风险与缓解**：不同 shell 的加载机制不同——文档只给可复制示例，不承诺自动安装。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P1 | 已落地 | `crates/fcmd-cli/src/tools/builtin/completions.rs`、`crates/fcmd-cli/src/lib.rs` | `crates/fcmd-cli/tests/cli_e2e/main.rs` | `83ea27a` |

## 交接（会话结束更新）

- 当前阶段：P1 已完成
- 已完成：五 shell、纯 stdout、`--json` 信封、E2E
- 下一步：若用户要求 `--install`，先补跨平台路径与幂等设计，不在当前实现上直接加
- 已知坑：PowerShell 管道会按行处理，文档用 `Out-String | Invoke-Expression`；不要假设 `~` 在所有 shell 都展开