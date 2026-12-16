# ADR 0004: 配置文件使用 TOML 与三键扁平 schema

Status: Implemented
Date: 2026-12-14
Related: `crates/fcmd-core/src/config.rs`、`crates/fcmd-cli/src/tools/builtin/config.rs`、[S0001](../specs/0001-cli-contract.md)、[ADR 0001](0001-toolkit-architecture-and-distribution.md)

## 背景

P0 只有 CLI 参数与环境变量。用户经常要固定 `--json` / `--color never` / `--quiet`，
每次敲一遍不现实；S0001 已经预留了 `$FCMD_HOME/config.toml`，需要在 P1 落地。

配置系统的难点不在解析，而在三件事：优先级必须可预测；坏配置不能静默忽略；
`config set` 不能把用户手写的注释和键顺序洗掉。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | 配置格式 | TOML，用 `toml 0.8` 解析 | 项目文档与用户预期都是 TOML；支持注释；Rust 生态成熟 | JSON：不能写注释，手改体验差；YAML：缩进敏感、解析歧义多；自写 parser：维护成本高 | `crates/fcmd-core/src/config.rs` |
| D2 | schema 范围 | 只允许三个顶层扁平键：`output` / `color` / `quiet` | 当前只有这三个全局开关；扁平结构让逐行编辑可行 | 嵌套 `[output]` 表：逐行编辑与错误定位复杂；允许任意键：拼写错误会被静默忽略 | `crates/fcmd-core/src/config.rs` |
| D3 | 未知键与非法值 | `deny_unknown_fields`；未知键按坏配置处理 | 配置拼错时必须报错，否则用户以为生效了 | 忽略未知键：最危险的「看起来成功」 | `crates/fcmd-core/src/config.rs` |
| D4 | 优先级 | CLI > 环境变量 > 配置文件 > 内置默认 | 与常见 CLI 约定一致；临时覆盖不用改文件 | 配置文件高于环境：CI 无法用环境变量压制仓库里的配置 | `crates/fcmd-core/src/context.rs` |
| D5 | 坏配置行为 | 普通命令退出 3；`doctor` / `config` 绕过配置加载仍可运行 | 配置坏了还必须能诊断和修复，不能把用户锁死 | 所有命令都失败：用户只能手删文件；静默用默认值：问题被掩盖 | `crates/fcmd-cli/src/lib.rs` |
| D6 | 编辑方式 | 逐行替换，保留其它行注释与键顺序；被改行的行尾注释会随该行重写；写前重新解析整份文件 | 用户会把配置文件当手写文件维护 | 反序列化后整份重写：注释、空行、键顺序全丢；直接追加：重复键 | `crates/fcmd-core/src/config.rs` |
| D7 | 依赖代价 | 接受 `toml` 带来的体积与启动开销，记录在案 | 配置与补全同批引入后 wheel 481→708 KB（+227 KB，两项合计），uvx 启动 108–122 ms，仍在 120 ms 预算附近 | 为省体积自写 TOML：解析边角多、不可靠 | `Cargo.toml`、`docs/benchmarks/` |

## 不变量

- **I1 只读不写**：除 `config set` / `config unset` 外，任何命令不得写配置文件。
- **I2 写前校验**：`set` 先校验值，再重新解析修改后的全文，两步都过才落盘。
- **I3 显式优先**：CLI 显式给了 `--json` / `--color` / `--quiet`，配置不得覆盖。
- **I4 可诊断**：配置文件损坏时，`doctor` 必须报告具体路径与解析错误，`config` 仍能 `path` / `list`。
- **I5 键名固定**：新增配置键必须同时更新 S0001、本 ADR 与测试，不允许只改代码。

## 方案

```toml
# $FCMD_HOME/config.toml
output = "json"   # text | json
color  = "never"  # auto | always | never
quiet  = false
```

- `Config::load` 在文件不存在时返回默认值；存在但解析失败时返回 `FcmdError::precondition`（退出 3）。
- `Ctx::resolve` 接收 `ColorMode` 与 `Output` 的 `Option`，按 D4 合并；`--color` 改成 `Option<ColorWhen>` 才能区分「没给」和「给了 auto」。
- `config path` 打印实际使用的路径；`config list` 打印路径、是否存在与三个键的生效值（未设置时显示默认）；
  `config get <key>` 未设置退出 3；`config set <key> <value>` 非法值退出 4；`config unset <key>` 幂等。
- 编辑只按顶层 `key = value` 行匹配，不重写表、数组与多行值；这些结构若不被 schema 接受，由最终解析统一报错。

### 兼容与迁移

P0 没有配置文件，无迁移。环境变量 `FCMD_OUTPUT` / `NO_COLOR` 继续有效，且优先于配置文件。

### 边界与例外

- 坏配置时 `doctor` / `config` 使用 `Ctx::without_config`，这是唯一允许绕过配置的路径。
- 配置不参与工具级参数（如 `wc --lines`），只承载全局开关。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| 单元 | 解析、未知键、非法值、逐行编辑保留其它行注释、幂等 unset | `crates/fcmd-core/src/config.rs` |
| 单元 | 优先级合并、`--color always` 在管道下仍生效 | `crates/fcmd-core/src/context.rs` |
| E2E | `config path/list/get/set/unset`、坏配置退出 3、doctor 仍可运行 | `crates/fcmd-cli/tests/cli_e2e/main.rs` |
| 分发 | 配置路径基于 `FCMD_HOME`，不写真实用户目录 | `scripts/ci/wheel-smoke.sh` |

## 分期

| 期 | 内容 | 风险 |
|---|---|---|
| **P1a** | 解析、优先级、`config` 子命令、坏配置例外 | 中：优先级组合多，容易出现「CLI 被配置覆盖」 |
| **P1b** | 文档、E2E、体积与启动实测 | 低：只补验证 |

## 后果

- **正向**：全局开关一次设定；坏配置可诊断；其它行的手写注释不会丢。
- **负向**：多 227 KB wheel 体积；逐行编辑器不支持嵌套结构，将来扩展要重写这部分。
- **风险与缓解**：TOML 边角（多行字符串、日期）可能被误判——编辑器只接受标量行，其余显式报错。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P1a | 已落地 | `crates/fcmd-core/src/config.rs`、`crates/fcmd-core/src/context.rs`、`crates/fcmd-cli/src/tools/builtin/config.rs` | `crates/fcmd-core/src/config.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs` | `83ea27a` |
| P1b | 已落地 | `docs/specs/0001-cli-contract.md`、`README.md` | `crates/fcmd-cli/tests/cli_e2e/main.rs` | `83ea27a` |

## 交接（会话结束更新）

- 当前阶段：P1 已完成
- 已完成：三键 schema、优先级、`config` 五个子命令、坏配置例外、文档与 E2E
- 下一步：若要加嵌套配置，先重新评估编辑器方案，不要在当前逐行实现上硬加
- 已知坑：`get` 未设置是退出 3 而不是空输出；`unset` 必须幂等；测试必须设临时 `FCMD_HOME`，否则会读到开发机真实配置