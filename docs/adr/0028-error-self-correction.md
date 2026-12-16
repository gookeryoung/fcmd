# ADR 0028: 错误自纠：稳定 `error.code` 与可执行 `error.hint`

Status: Implemented
Date: 2026-12-16
Related: `crates/fcmd-core/src/error.rs`、`crates/fcmd-core/src/output.rs`、`crates/fcmd-cli/src/tools/` 各工具模块、[S0001](../specs/0001-cli-contract.md)、[ADR 0012](0012-cli-output-contract.md)、[ADR 0018](0018-check-failed-exit-code.md)

## 背景

当前失败信封只有 `error.kind`、`error.message` 与可选的 `error.details`（见 S0001 与 ADR 0012）。`kind` 与退出码一一对应，适合程序分支，但粒度过粗：`data` 同时覆盖「语法错误」「路径不存在」「缺必填字段」「数字非有限」；`precondition` 同时覆盖「缺工具」「目录不是仓库」「远端不一致」。

`error.message` 允许随文案自由修改，agent 只能通过匹配中文文案猜测下一步该改什么；文案一变，自动修复逻辑就失效。`error.details` 是结构化明细，但它服务于 `adr check` / `release` / `git subrepos` 等多条明细场景，不适合承载「这条错误的稳定分类」与「给人 / agent 的下一步动作」。

本决策在**不改变退出码、不改变 `kind` 语义、不破坏旧信封**的前提下，给错误增加两个可选字段：稳定机器码 `error.code` 与可执行提示 `error.hint`。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
| --- | --- | --- | --- | --- | --- |
| D1 | 稳定机器码 | 新增可选 `error.code` 字符串，形如 `<tool>.<reason>`，由小写 ASCII 字母 / 数字 / 短横线组成，段间用 `.` 分隔（如 `yaml.invalid-syntax`、`search.invalid-regex`、`check.failed`） | 工具命名空间方便按工具筛选与演进；不绑定退出码，同一个 `kind` 可对应多个具体原因；稳定 id 与文案解耦 | ①新增数字错误码：与 `kind` / 退出码形成第三套映射，维护负担大；②直接复用 `kind`：粒度太粗，等于换名；③用英文 / 中文 message 当 code：文案可改，无法稳定；④顶层新增 `error_code`：破坏信封结构且与 `error` 对象拆分 | `crates/fcmd-core/src/error.rs`、S0001 |
| D2 | 可执行提示 | 新增可选 `error.hint` 字符串，写「下一步怎么做」的单句中文提示（如「检查 YAML 缩进或补全括号后重试」「使用 --root 指向仓库根目录」）；不包含密钥、完整文件内容或个人路径；不承诺稳定 id，不参与程序分支 | message 解释发生了什么，hint 回答怎么修；人能直接照做，agent 可呈现给用户或结合 code 决策；不作为 ABI 避免文案冻结 | ①把 hint 写进 message：文案混杂且无法只取提示；②hint 做多行教程：错误输出膨胀；③把修复命令放 hint 让程序执行：有注入与误执行风险，结构化动作应走 `details` 另行提案 | `crates/fcmd-core/src/error.rs`、`crates/fcmd-cli/src/tools/` 各工具模块 |
| D3 | 字段位置与兼容 | 两字段都挂在 `error` 对象内、均为可选；`error` 形状变为 `kind` / `message` / 可选 `code` / 可选 `hint` / 可选 `details`；未设置时省略字段，旧错误信封与旧版逐字节兼容 | 兼容扩展符合 S0001 的追加字段口径；旧消费者忽略未知字段即可；未分类错误不乱造 code | ①所有错误强制填 code，缺省用 `unknown`：噪音大且无法区分未分类；②把字段放顶层：改变信封 ABI 与所有消费者解构；③把 code 放进 `details`：大多数错误没有 details 数组，形状不一致 | `crates/fcmd-core/src/output.rs`、S0001 |
| D4 | 核心 API 与迁移策略 | `FcmdError` 增加链式 `with_code(code)` 与 `with_hint(hint)`（不设默认值）；P0 落地核心结构与序列化测试；P1 迁移高频可纠正错误：`yaml`、`json`、`toml`、`search`、`check`、`adr`、`release`、`config`；后续新错误路径优先带 code | 构造函数保持稳定；迁移可以按工具逐批提交；先覆盖 agent 最常碰到的数据 / 治理错误，收益最大 | ①一次性全仓改完：diff 巨大、容易漏测；②藏在工具各自 envelope：重复实现且格式漂移；③只给新工具用：存量高频错误仍不可自纠 | `crates/fcmd-core/src/error.rs`、`crates/fcmd-cli/src/tools/data/yaml.rs`、`crates/fcmd-cli/src/tools/file/search.rs`、`crates/fcmd-cli/src/tools/repo/check/mod.rs` 等 |
| D5 | 规格与测试约束 | S0001 错误信封表增加 `error.code` 与 `error.hint` 两行并说明可选；单元测试验证有 / 无字段序列化与缺省省略；CLI E2E 对代表工具断言 `error.code` 精确值与 `hint` 非空；`kind` 与退出码测试不动 | H11 要求 CLI 契约变更同轮更新规格与测试；断言稳定字段而不是文案；已有退出码测试继续守住 H6 | ①只断言 hint 文案：文案一改测试就碎；②不测空字段省略：旧信封兼容承诺会漂移；③把 code 写进文档但没有测试：很快与实际工具脱节 | S0001、`crates/fcmd-cli/tests/cli_e2e/main.rs` |

## 不变量

- **I1 向后兼容**：未设置 `code` / `hint` 时 JSON 不出现这两个键，错误信封与旧版逐字节兼容；旧消费者无需改动。
- **I2 code 格式与稳定性**：出现的 `error.code` 必须匹配 `^[a-z][a-z0-9-]*(\.[a-z][a-z0-9-]*)+$`（至少一段工具名 + 一段原因），只增不改；已发布 code 不复用给不同含义。
- **I3 退出码与 kind 不变**：`error.kind` 的取值集合和退出码映射保持 S0001 / H6 原样；`code` 不改变 `kind`。
- **I4 hint 安全性**：`error.hint` 是单句可执行建议，不含密钥、令牌、完整文件内容或个人目录路径；不承诺文案稳定。
- **I5 字段省略**：`Option::is_none` 的 `code` / `hint` 序列化时省略，不使用空字符串占位；字段顺序固定为 `kind`、`message`、`code`、`hint`、`details`（存在时）。

## 方案

### 错误信封形状

```json
{"ok":false,"tool":"yaml","version":"0.6.0","error":{"kind":"data","message":"bad.yaml 不是合法 YAML：…","code":"yaml.invalid-syntax","hint":"检查 YAML 缩进、冒号后空格与括号是否配对后重试"}}
```

- `error.code`：可选，稳定机器码；
- `error.hint`：可选，可执行提示；
- `error.kind` / `error.message` / `error.details` 保持原语义；`message` 仍允许改文案，`details` 仍用于多明细检查（`check_failed` 等）。

### 核心 API

```rust
impl FcmdError {
    pub fn with_code(self, code: impl Into<String>) -> Self;
    pub fn with_hint(self, hint: impl Into<String>) -> Self;
}
```

- 构造器不自动生成 code；调用方显式标注，避免错误归类靠猜；
- 非测试代码继续禁止 `unwrap` / `expect`（AGENTS §5.2）；
- `Printer::error` 把 `code` / `hint` 写入 `ErrorBody`，无值时跳过序列化。

### code 命名约定

| 工具域 | 示例 | 含义 |
| --- | --- | --- |
| `yaml` | `yaml.invalid-syntax`、`yaml.missing-key`、`yaml.non-finite-number` | YAML 语法 / 路径 / 转换错误 |
| `search` | `search.invalid-regex`、`search.path-not-found` | 搜索输入错误 |
| `check` | `check.failed`、`check.missing-ledger` | 治理门禁失败 / 前置缺失 |
| `adr` | `adr.invalid-status`、`adr.missing-dir` | ADR 校验与目录前置 |
| `release` | `release.precondition-failed`、`release.version-downgrade` | 发版预检失败 |
| `config` | `config.invalid-toml`、`config.unknown-key` | 配置读写错误 |

同一个 `kind` 可以对应多个 code；同一个 code 不得跨越不同含义复用。

### 兼容与迁移

- 本决策属于 S2（修改错误信封形状）；`Status=Proposed` 期间不改代码、不改 S0001 信封字段表；
- 评审通过进入实现时，先改 S0001 与 `fcmd-core`，再按 P1 工具清单逐批迁移并补 E2E；
- 回滚：移除 `ErrorBody` 的两个可选字段与 API，工具调用点回退；因为字段可选，旧消费者兼容，回滚无数据结构迁移。

### 边界与例外

- clap 用法错误（退出 2）仍由 clap 输出，不强行注入 `error.code` / `hint`；
- `error.details` 与 `code` / `hint` 可同时出现；明细结构仍按各工具规格，不把明细压平进 message；
- `hint` 不保证语言可翻译或逐字稳定；机器判断只看 `ok` / `kind` / `code` / `details`；
- 不新增退出码，不改变错误输出通道（JSON 到 stdout，人读错误到 stderr）。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| 单元 | `with_code` / `with_hint` 序列化出现；未设置时字段省略；信封字段顺序与旧形状逐字节一致；`kind` 不变 | `crates/fcmd-core/src/error.rs`、`crates/fcmd-core/src/output.rs` |
| CLI E2E | 代表工具（`yaml` / `search` / `check` / `adr` / `release` / `config`）错误信封的 `error.code` 精确值、`hint` 非空、退出码与 `kind` 不变；旧无 code 错误不出现空键 | `crates/fcmd-cli/tests/cli_e2e/main.rs` |
| 文档 | S0001 错误信封字段表与示例更新；各工具规格列出该工具主要 code；`make check-fast` 通过 | `make check-fast` |

## 分期

| 期 | 内容 | 风险 |
| --- | --- | --- |
| **P0** | S0001 契约 + `FcmdError` / `ErrorBody` 可选字段与序列化测试（人工评审后实施） | 低：字段可选，不破坏旧信封 |
| **P1** | 迁移 `yaml` / `json` / `toml` / `search` / `check` / `adr` / `release` / `config` 高频错误并补 E2E；后续新错误默认带 code | 中：涉及工具多，需要逐项确认 code 命名与 hint 内容 |

## 后果

- **正向**：agent 不再靠匹配中文文案区分「语法错 / 缺键 / 缺参数」；失败信封提供稳定分支点与可执行提示；`kind` / 退出码继续承担粗粒度 ABI。
- **负向**：错误信封多出两个可选字段，文档与测试维护面增加；code 命名需要长期守住不重命名 / 不复用。
- **风险与缓解**：code 漂移 → 单测 + E2E 精确断言；hint 泄露隐私 → 代码评审与文档约束，不拼用户文件内容；旧消费者 → 字段省略保持旧形状，按追加字段演进。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
| --- | --- | --- | --- | --- |
| P0 | 已落地 | `crates/fcmd-core/src/error.rs`、`crates/fcmd-core/src/output.rs`、`docs/specs/0001-cli-contract.md` | `crates/fcmd-core/src/error.rs`、`crates/fcmd-core/src/output.rs` | `2b7e1c1` |
| P1 | 已落地 | `crates/fcmd-cli/src/tools/`（yaml / json / toml / search / check / adr / release / config）、`crates/fcmd-core/src/config.rs`、`docs/specs/0003-tool-contracts-text-data.md`、`docs/specs/0004-tool-contracts-dev-files.md`、`docs/specs/0005-tool-contracts-governance.md` | `crates/fcmd-cli/tests/cli_e2e/main.rs`（`error_envelope_code_and_hint_for_key_tools`、`error_envelope_without_code_keeps_old_shape`） | `2b7e1c1` |

## 交接（会话结束更新）

- 当前阶段：已落地（Implemented）；P0 与 P1 全部完成（2026-12-16 用户确认依次完成 0027–0030）
- 已完成：`FcmdError` 增加 `with_code` / `with_hint` 可选字段；`ErrorBody` 按 `kind`、`message`、`code`、`hint`、`details` 顺序序列化、缺省省略；文本模式在错误行后输出 `提示：<hint>`；高频工具迁移 40 余个 code 与对应 hint；S0001 与 S0003 / S0004 / S0005 同轮更新
- 下一步：后续新增错误路径优先调用 `with_code`（命名 `<tool>.<reason>`，发布后只增不改）；需要结构化下一步动作时另走 `details` 提案
- 已知坑：字段必须可选且缺省省略，否则破坏旧错误信封；clap 用法错误不注入该字段；hint 不可写成多行教程或包含敏感信息；`code` 一旦发布不可重命名或改义；`bump` 与 `release` 共用函数中的未分类错误保持无 code