# ADR 0033: 命令编排增强：步骤间数据传递、条件 / 重试与外部程序执行

Status: Implemented
Date: 2026-12-16
Related: `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs`、`crates/fcmd-cli/src/lib.rs`、`crates/fcmd-core/src/process.rs`、`crates/fcmd-core/src/output.rs`、[ADR 0032](0032-multi-step-commands.md)、[ADR 0031](0031-user-command-library.md)、[ADR 0012](0012-cli-output-contract.md)、[ADR 0019](0019-dry-run-apply-convention.md)、[ADR 0025](0025-reliable-filesystem-and-process.md)、[ADR 0028](0028-error-self-correction.md)、[S0001](../specs/0001-cli-contract.md)、[S0005](../specs/0005-tool-contracts-governance.md)

## 背景

ADR 0032 的 `steps` 只能顺序执行并封装内置 fcmd 工具，且明确不支持步骤间数据传递、条件分支、重试与外部程序执行。真实编排里这三类能力经常一起出现：外部命令产出数据后传给下一步、根据上一步结果跳过或执行某步、对可能瞬时失败的步骤重试。

本 ADR 在 ADR 0032 的严格 schema、进程内转派与单信封 JSON 契约上做加法；不引入 shell、不引入表达式语言、不改变既有单步/多步命令在未使用新字段时的行为。三项能力按依赖分三期落地：先 `exec`，再数据传递，最后条件与重试。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | 步骤来源扩展 `exec` | 每个步骤必须有且只有 `fcmd` 或 `exec` 之一。`exec` 为非空字符串数组，第 1 项是程序名或路径（禁止 `{...}` 占位符），其余为参数；**不经过 shell**，不做通配符、变量展开、管道、重定向或引号拆分；程序按操作系统常规方式解析 PATH。`cwd` 不提供（继承调用目录），环境变量继承当前进程且不提供步骤级覆盖；`stdin` 缺省关闭（null），仅 `exec` 可用且只能引用前置步骤的原始 stdout 字节，`--json`/文本两种输出模式语义一致。`timeout_ms` 仅 `exec` 可用，范围 1..=3_600_000，缺省 300000（与 `fcmd_core::process::DEFAULT_TIMEOUT` 一致）；超时 kill 并回收子进程 | 外部程序能力必须以显式 argv 暴露，不能把 `cmd` 库重新变成 shell；不提供 `cwd` / `env` 覆盖先控制信任面与 schema 规模；沿用既有可靠进程层（ADR 0025）获得超时、非交互 stdin 与完整收集 stdout/stderr | ①`shell: "..."` / `sh -c` / `cmd /C`：注入面、引号和转义方言、Windows/Unix 分歧大，且违反「不启动 shell」；②继承交互式 stdin：可能永久挂起，违反 ADR 0025；③提供任意 `env` 映射：容易把密钥写进命令库并影响子进程安全边界；④自动选择 `cwd` 为命令库目录：与用户预期相反且跨平台路径不稳 | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs`、`crates/fcmd-core/src/process.rs` |
| D2 | 外部程序输出与退出码 | `exec` 步骤捕获 stdout/stderr 原始字节（用于变量/`stdin`）并生成 UTF-8 有损文本用于步骤记录。退出码归一化为 fcmd 退出码：进程退出 0 为成功；非 0 为 `kind="failure"`、退出 1（步骤错误码 `cmd.external-failed`，记录保留原始 `program_exit_code`）；超时为 `kind="failure"`、退出 1（`cmd.external-timeout`，`timed_out:true`、`program_exit_code:null`）；启动失败（不存在/不可执行）为 `kind="precondition"`、退出 3（`cmd.external-spawn-failed`）。原始程序退出码绝不作为 `fcmd` 进程退出码。文本模式仅在步骤最终尝试结束后把 stdout/stderr 原样写到对应流；JSON 模式的步骤记录包含 `stdout`、`stderr`、`program_exit_code`、`timed_out` | H6 的退出码集合固定为 0/1/2/3/4/5/70，外部程序可返回任意码不能泄漏到外层；文本/JSON 两模式对同一外部程序采用同一捕获与成功判定，避免模式分裂；最终尝试才输出避免重试时重复刷屏 | ①直接把外部进程退出码作为 fcmd 退出码：违反 H6 且 1..255 中 2/3/4/5 语义冲突；②文本模式实时透传、JSON 模式捕获：同一命令在两种模式下的失败判定或重试次数可能不同；③把 stdout/stderr 无界塞进 JSON：需要上限，见 D3/I5 | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs`、`crates/fcmd-core/src/process.rs` |
| D3 | 步骤间数据传递模型 | 步骤可声明 `id`：匹配 `^[a-z][a-z0-9_-]{0,31}$`，同一命令内唯一，供后续步骤引用。只有 `exec` 步骤提供数据变量 `{steps.<id>.stdout}` 与 `{steps.<id>.stderr}`（整元素占位符，不能嵌在字符串中）；`fcmd` 步骤不提供 stdout 变量（其文本/JSON 输出依赖外层输出模式，见 D4 与边界）。文本变量为 UTF-8 严格解码并删除末尾所有 CR/LF；非 UTF-8 或超过 1 MiB 的捕获在**引用时**报 `cmd.step-output-invalid`（退出 4，`kind="data"`）；每条 exec 步骤的捕获超过 1 MiB 时记录 `truncated:true`，但不终止子进程。`exec` 可选 `stdin: "{steps.<id>.stdout}"` 传递前置步骤原始 stdout 字节。占位符/`stdin` 只能引用**更早声明的 `exec` 步骤 id**，未知、前向、自引用或指向 `fcmd` 步骤在加载/校验期按 `invalid-schema` 拒绝；引用已跳过或失败的步骤在运行期报 `cmd.step-value-unavailable`（退出 4）。步骤间不自动共享环境变量、不隐式传递输出 | 用显式 id + 整元素占位符把数据流限制在白名单变量里，无字符串插值/模板注入；只给 `exec` 提供 stdout 变量是因为 `fcmd` 步骤在文本/JSON 模式下输出形态不同（ADR 0012），强行捕获会要求重写全部工具的结果与渲染层，见边界；有界捕获防止失控输出撑爆内存与 argv | ①支持 `${var}` 子串插值 / Go template / 表达式语言：需要解析器或新依赖，注入面和转义规则复杂；②所有步骤自动把 stdout 放进环境变量：泄漏到子进程且难以发现；③从 `fcmd` 步骤捕获人类文本或 JSON 信封：同一命令在 `--json` 下行为漂移，要支持必须先做工具结果与渲染分离重构；④自动临时文件传递：引入写盘、清理与权限问题 | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs` |
| D4 | 条件执行 | 步骤可选 `when` 对象，严格四键 `{step, field, op, value}`：`step` 为更早步骤的 `id`；`field` 为 `exit_code`（所有步骤可用，取归一化 fcmd 退出码）或 `stdout` / `stderr`（仅该步骤为 `exec` 可用）；`op` 在 `exit_code` 上只允许 `eq` / `ne`，在 `stdout` / `stderr` 上允许 `eq` / `ne` / `contains` / `starts_with` / `ends_with`；`value` 与字段类型一致（整数或字符串）。仅支持单个条件，不支持 `and` / `or` / 取反组合（后续需要另立 ADR）。条件为假时步骤记为 `status:"skipped"`、`reason:"condition"` 且不执行；引用步骤被跳过时条件为假（继续跳过）；引用步骤以 `allow_failure` 失败时仍可读取其可用字段。`allow_failure: true` 时该步骤失败不终止命令，步骤记录 `status:"failed"` 与 `error`，`summary.failed` 计数，但最终退出码由未豁免的失败步骤决定（没有则 0）。`validate` 静态检查字段、类型、引用存在性与前向性 | 条件语法声明式、无表达式求值/正则依赖，跨平台行为确定；`allow_failure` 配合 `exit_code` 条件才能表达「探测失败则走回退步骤」，否则遇错即停会让条件对失败无意义；跳过状态进入步骤记录与 `summary.skipped`，输出可审计 | ①支持任意表达式 / 正则 / 脚本片段：需要解释器、依赖和更多错误面；②只允许 `exit_code` 条件：无法按外部程序输出分支；③失败步骤一律终止：`exit_code` 条件对失败不可达；④隐瞒被跳过步骤：消费方无法区分「成功跳过」与「未执行」 | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs` |
| D5 | 重试 | 步骤可选 `retry` 对象，只允许 `max_attempts`（1..=10，缺省 2）与 `delay_ms`（0..=30_000，缺省 0）；首次尝试立即执行，失败后等待固定 `delay_ms` 再试，不使用指数退避或随机抖动。除 clap 用法错误（退出 2，属于命令/参数配置错误，重试无意义）与条件跳过外，非 0 退出码与超时均重试；每次重试完整重新执行该步骤（含写盘等副作用会重复），最后一次尝试的结果作为步骤最终结果，前几次输出丢弃；步骤记录增加 `attempts` 整数（未配置 `retry` 时为 1），失败时记录最后一次的 `exit_code` / `error` / 尝试次数。`--dry-run` 只展示配置不执行，也不等待 | 有界次数与延迟避免无限循环/长时间忙等；固定间隔可预测、测试稳定且无需 jitter 依赖；不重试用法错误避免把配置错误放大成重复无效执行；完整重试语义简单，是否幂等由命令作者负责（文档警示） | ①默认无限重试或指数退避 + 随机抖动：行为不可预测、测试慢、容易掩盖真实故障；②只重试特定错误码：需要维护易漏的分类表，用户可用 `when`/`allow_failure` 组合表达；③尝试间缓存失败输出：语义复杂且容易误导 | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs` |
| D6 | 输出与预览契约 | 单步命令输出与 ADR 0032 逐字节一致；多步命令未使用新字段时既有字段值与输出语义保持 ADR 0032 契约，步骤记录按 D5 加法新增 `attempts`（未配置 retry 时为 1）并在同轮更新规格与测试。步骤记录字段按需新增：`id?`、`exec?`（已展开 argv，替代 fcmd 步骤的 `fcmd`，`tool:"exec"`）、`attempts`、`status` 取 `ok` / `failed` / `skipped`（可带 `reason`）、`exec` 成功时 `data` 为 `{stdout, stderr, program_exit_code, timed_out, truncated}`，失败时 `error` 为 `{kind,message,code,hint?,details?}`。外层仍为 ADR 0032 的单个 `tool:"cmd"` 信封；`summary` 增加 `skipped` 计数并把 `allow_failure` 的失败计入 `failed`，整体 `ok:true` 当且仅当没有致命失败。`--dry-run` 的 `steps[]` 包含 `id?`、`fcmd`/`exec`（展开 `{args}`，未解析的 `{steps.*}` 原样保留）、`when?`、`retry?`；`--dry-run` 永不执行外部程序或工具。`cmd show`/`list` 回显新增字段；`validate` 增加对 `id` 重复、引用前向/未知、`when` 键/类型、`retry` 范围、`exec`/`stdin`/`timeout_ms` 适用范围的校验，全部归 `invalid-schema` 或 `cmd.validate-failed`，不新增顶层字段 | 外层信封形状保持 ADR 0032 I5；dry-run 仍满足 ADR 0019 无副作用；静态可检的问题尽量在加载/校验期失败，不把配置错误拖到运行期；`allow_failure` 与 summary 计数保持可观测 | ①把新字段塞进 `data` 顶层新增键：破坏现有键集合与消费方；②dry-run 尝试解析/执行变量：会产生副作用且无法预知结果；③跳过步骤不出现在 `steps[]` 中：索引与 `summary.total` 对不上 | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs`、`docs/specs/0005-tool-contracts-governance.md` |
| D7 | 安全、信任边界与文档 | `exec` 只允许出现在 `$FCMD_HOME` 用户命令库（`commands.yaml` / `commands/<name>.yaml`），继续禁止项目本地自动加载；`cmd path/list/show/validate` 与 `cmd run --dry-run` 永不执行外部程序；`cmd run` 是显式执行动作，不额外增加 `--allow-exec` 开关（`$FCMD_HOME` 可写本身已是用户受信配置边界，且 CLI/agent 需要非交互执行）；`show`/`list` 明确展示 `exec` 步骤供审查；新增错误码 `cmd.external-failed`、`cmd.external-timeout`、`cmd.external-spawn-failed`、`cmd.step-output-invalid`、`cmd.step-value-unavailable`（均带稳定 `kind`/退出码，不新增 H6 退出码）。README 与 S0005 警示：外部程序可能访问网络/文件，fcmd 不新增网络能力或遥测；文档示例只使用安全只读命令 | 继续沿用 ADR 0031 的信任边界与 H9；外部程序能力不能被配置查询/校验或 dry-run 意外触发；不新增开关保持脚本与 agent 可组合；错误自校正（ADR 0028）要求新错误码带 hint | ①项目本地 `.fcmd/commands.yaml` 自动执行：打开仓库即执行不可信外部程序，明确否决；②`--allow-exec`：每次执行都要额外确认，agent 难以组合且容易被脚本绕过；③对子进程做 shell 白名单/参数过滤：规则无法跨平台穷尽，且用户本来就在定义自己的命令；④在 `doctor` 中试跑命令：会产生副作用 | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs`、`docs/specs/0005-tool-contracts-governance.md`、`README.md` |
| D8 | 分期、依赖与验证 | 分三期：P1 外部程序 `exec`（含超时/退出码归一化/有界捕获）；P2 步骤间数据传递（`id`、占位符、`stdin`、引用校验）；P3 条件与重试（`when`、`allow_failure`、`retry`、`attempts`）。每期实现时同轮更新 S0001/S0005/README 与 ADR 0032 边界说明并补测试；新字段在该期落地前由严格 schema 拒绝；不新增第三方依赖，复用 `fcmd_core::process`。测试隔离（H7）：临时 `FCMD_HOME`、不联网、外部程序用跨平台只读测试命令或临时脚本，延迟测试用 `delay_ms: 0`/极小值并验证调用次数 | 先有 `exec` 才能产生数据变量；数据传递稳定后再叠加条件/重试，避免一次性改动输出契约与失败语义过多；每期可独立审查、回滚与发布；复用既有进程层不增加 wheel 体积 | ①一次全部实现：schema / 输出 / 安全面同时变化，审查与排障成本高；②先做重试再做外部程序：重试测试只能用内置工具，无法覆盖超时/非零外部退出码；③新增 `reqwest` / 解释器 / 正则依赖：违背最小依赖与体积约束 | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs`、`crates/fcmd-core/src/process.rs`、`docs/specs/0005-tool-contracts-governance.md`、`README.md`、`crates/fcmd-cli/tests/cli_e2e/main.rs` |

## 不变量

- **I1 向后兼容**：不使用 `id`/`when`/`allow_failure`/`retry`/`exec`/`stdin`/`timeout_ms` 的单步命令输出、JSON 信封与退出码与 ADR 0032 逐字节一致；多步命令既有字段值、信封形状与退出码保持 ADR 0032 契约，步骤记录按 D5 加法新增 `attempts`（未配置 retry 时为 1）并同轮更新规格与测试。
- **I2 严格 schema 与互斥**：每步必须有且只有 `fcmd` 或 `exec` 之一；`id` 唯一；占位符、`stdin`、`when.step` 只能引用更早的、具有 `id` 的步骤；字段键、类型、操作符、范围、适用步骤类型全部在加载/校验期检查，错误一律 `invalid-schema` 或 `unknown-tool`（步骤消息带步骤序号）。
- **I3 无 shell**：`exec` 直接按 argv 启动程序，不经过 shell；不解释通配符、管道、重定向、环境变量或引号；`{args}` 与 `{steps.<id>.*}` 只在**整个 argv 元素**等于占位符时替换，不做子串插值。
- **I4 退出码仍属 H6**：外层 `cmd run` 进程退出码只能是 0/1/2/3/4/5/70；`exec` 的原始退出码只进步骤记录，非 0/超时归一为 `failure`（1），启动失败归一为 `precondition`（3）；clap 用法错误保持 2 且只走 stderr。
- **I5 数据流显式且有界**：步骤间只能通过显式 `id` 引用 `exec` 的 `stdout`/`stderr` 或向 `exec.stdin` 传原始字节；单条流捕获上限 1 MiB，超限记录 `truncated:true` 且禁止该值参与占位符/条件比较（报数据错误），不静默截断后继续；非 UTF-8 文本不能进入 argv 占位符或字符串条件。
- **I6 条件无副作用**：`when` 只读更早步骤的归一化 `exit_code` 或 `exec` 的 UTF-8 文本，不做表达式求值、正则、变量展开或文件读取；条件为假记 `skipped`/`reason:"condition"` 且不执行该步骤；引用已跳过步骤时条件为假。
- **I7 重试有界**：`max_attempts` 1..=10、`delay_ms` 0..=30_000；仅对步骤执行失败（非 clap 用法错误）重试，固定延迟；最终结果只取最后一次尝试；不重试条件跳过。
- **I8 预览与查询零执行**：`--dry-run`、`path`、`list`、`show`、`validate` 永不调用任何内置工具或外部程序、不等待延迟、不写文件；`cmd run` 实际执行才产生副作用。
- **I9 信任边界不变**：外部程序只能来自用户 `$FCMD_HOME` 命令库，不加载项目本地命令库；`exec` 在 `show`/`list` 中可见；不新增网络调用、遥测或 `--allow-exec` 绕过；错误均带稳定 `code` 与 `hint`（ADR 0028），路径与 JSON 路径字段沿用 ADR 0027。

## 方案

### 步骤 schema（在 ADR 0032 上扩展）

```yaml
# $FCMD_HOME/commands/fetch-and-search.yaml
description: 用外部命令输出作为搜索关键字
steps:
  - id: word
    exec: [printf, "%s", "TODO"]
  - id: hits
    fcmd: [search, content, ".", "{steps.word.stdout}"]
  - when:
      step: word
      field: stdout
      op: eq
      value: TODO
    exec: [echo, "matched"]
```

| 字段 | 适用步骤 | 必填 | 类型 / 规则 |
| --- | --- | --- | --- |
| `fcmd` | 所有步骤（与 `exec` 二选一） | 二选一 | 非空字符串数组；首项内置工具或可见别名（不能是 `cmd`）；整元素 `{args}` / `{steps.<id>.stdout}` 占位符 |
| `exec` | 所有步骤（与 `fcmd` 二选一） | 二选一 | 非空字符串数组；首项为程序名或路径且禁止占位符；其余参数支持整元素占位符；不经 shell |
| `id` | 所有步骤 | 否 | `^[a-z][a-z0-9_-]{0,31}$`；同一命令唯一；被引用前必须已声明 |
| `stdin` | 仅 `exec` | 否 | 字符串，值必须恰好为 `{steps.<id>.stdout}`，引用更早的 `exec` 步骤，传原始字节；缺省关闭 stdin |
| `timeout_ms` | 仅 `exec` | 否 | 整数 1..=3_600_000，缺省 300000；超时终止并回收子进程 |
| `when` | 所有步骤 | 否 | 严格对象 `{step, field, op, value}`；`field` 为 `exit_code` 或 `stdout`/`stderr`（后者仅当 `step` 是 `exec`）；`exit_code` 仅 `eq`/`ne` 且 `value` 为整数，其余支持 `eq`/`ne`/`contains`/`starts_with`/`ends_with` 且 `value` 为字符串 |
| `retry` | 所有步骤 | 否 | 严格对象 `{max_attempts?: 1..=10(缺省 2), delay_ms?: 0..=30_000(缺省 0)}`；固定延迟；只接受这两个键 |
| `allow_failure` | 所有步骤 | 否 | 布尔，缺省 false；失败不终止后续步骤，最终是否失败看未豁免步骤 |

- 步骤的键只能是 `fcmd` / `exec` / `id` / `stdin` / `timeout_ms` / `when` / `retry` / `allow_failure`；未知字段、`fcmd` 与 `exec` 并存、`stdin`/`timeout_ms` 用在 `fcmd` 步骤均报 `invalid-schema`。
- `{args}` 在所有步骤中展开为 `--` 后的全部附加参数；`{steps.<id>.stdout}` 为整元素替换，不能写成 `--flag={steps.id.stdout}`。
- 数据传递的文本值定义为先严格 UTF-8 解码，再删除末尾所有 CR/LF；原始字节仅通过 `exec.stdin` 传递。

### 执行、条件与重试

1. 按顺序逐条执行（ADR 0032 顺序不变）。每步先展开占位符并检查引用值可用；解析失败直接按步骤错误处理（`kind="data"`，退出 4），不再启动该步。
2. 若步骤有 `when` 且条件为假：记录 `status:"skipped"`、`reason:"condition"`，不执行，继续下一步。
3. 执行步骤（`fcmd` 进程内转派 / `exec` 经 `fcmd_core::process` 带超时捕获），失败且配置了 `retry` 且退出码不是 clap 用法 2 时按固定延迟重试，最多 `max_attempts` 次；每次尝试重新展开/执行，最后一次尝试决定最终结果与输出。
4. 最终失败：若 `allow_failure:true`，记录 `status:"failed"` 与 `error` 并继续；否则停止，丢弃未执行步骤的输出计划并记为 `skipped`（原因 `upstream-failed`），外层失败信封沿用 ADR 0032（`error.code:"cmd.step-failed"`，`error.kind`/退出码取该步骤归一化结果，`details[]` 带每步记录与 `attempts`）。
5. 全部步骤结束且无致命失败：返回外层成功信封；`summary` 为 `{total, ok, failed, skipped}`，其中 `failed` 可包含 `allow_failure` 的失败；只要没有未豁免失败，外层 `ok:true` 且进程退出 0。

```json
{
  "ok": true,
  "tool": "cmd",
  "version": "0.7.0",
  "data": {
    "action": "run",
    "name": "flow",
    "source": "commands.yaml",
    "steps": [
      {"index": 1, "id": "word", "exec": ["printf", "%s", "TODO"], "tool": "exec", "status": "ok", "attempts": 1, "exit_code": 0, "data": {"stdout": "TODO", "stderr": "", "program_exit_code": 0, "timed_out": false, "truncated": false}},
      {"index": 2, "id": "hits", "fcmd": ["search", "content", ".", "TODO"], "tool": "search", "status": "ok", "attempts": 1, "exit_code": 0, "data": {"hits": []}},
      {"index": 3, "exec": ["echo", "matched"], "tool": "exec", "status": "skipped", "reason": "condition"}
    ],
    "summary": {"total": 3, "ok": 2, "failed": 0, "skipped": 1}
  }
}
```

- 上例仅示意字段形状；`data` 内部字段以对应工具/外部程序的实际契约为准，文档示例不得引用不存在的工具参数。
- `--dry-run` 永不执行步骤：成功 `data` 为 `action:"run"` / `name` / `source` / `dry_run:true` / `steps[]`，每项含 `index`、`fcmd` 或 `exec`（展开 `{args}`，保留 `{steps.*}` 字面）、`id?`、`when?`、`retry?`、`allow_failure?`、`stdin?`、`timeout_ms?`；文本模式逐行打印 `fcmd …` 或 `exec …`。
- `show`/`list` 原样回显步骤字段；`validate` 额外规则：`id` 重复/格式、引用前向或未知、`when` 键/类型/操作符、`retry` 越界、`exec`/`stdin`/`timeout_ms` 误用，统一 `invalid-schema`（明细消息带步骤序号）。

### 边界与例外

- **非目标**：shell 字符串/管道/重定向/通配符、表达式语言/正则、`and`/`or` 条件组合、指数退避/抖动、无限重试、`cwd`/`env` 覆盖、步骤输出自动写文件、项目本地命令库、`--allow-exec` 开关、在 `doctor` 中试跑命令。
- **`fcmd` 步骤不提供 stdout 变量**：内置工具的人类文本与 JSON 信封由不同分支渲染，强行捕获会造成 `--json` / 文本模式下同一命令语义分裂；要支持需先做「工具结果与渲染分离」重构（后续独立 ADR），当前只提供所有步骤都稳定的归一化 `exit_code` 与 `exec` 输出变量。
- **外部程序输出**：记录中的 `stdout`/`stderr` 是 UTF-8 有损文本；原始字节只通过 `stdin` 传递。单流捕获上限 1 MiB，超限后标记 `truncated:true` 并停止追加；截断值不能用于占位符/条件（`cmd.step-output-invalid`，退出 4），避免静默传半截数据。
- **重试副作用**：写盘/外部命令类步骤重试会重复执行副作用，是否幂等由命令作者负责，README 需明确警示；`--dry-run` 不等待也不执行。
- **`{args}` 与步骤变量共存**：同一命令可同时使用；替换顺序为先把每个整元素占位符按当前步骤上下文替换（`{args}` 展开为附加参数列表，可能为一个或多个 argv 元素；`{steps.<id>.stdout}` 始终展开为单个 argv 元素）。
- **错误码**：新增 `cmd.external-failed`（外部程序非 0，`kind="failure"`，退出 1）、`cmd.external-timeout`（超时，`kind="failure"`，退出 1）、`cmd.external-spawn-failed`（启动失败，`kind="precondition"`，退出 3）、`cmd.step-output-invalid`（非 UTF-8/超限/截断值被引用，`kind="data"`，退出 4）、`cmd.step-value-unavailable`（引用未成功步骤的值，`kind="data"`，退出 4）；多步失败外层仍为 `cmd.step-failed`，`kind`/退出码取失败步骤。
- **路径与隔离**：沿用 ADR 0027 折叠分隔符与 ADR 0031/0032 的 `ctx.home` 隔离；全部测试用临时 `FCMD_HOME`，不访问真实 `~/.fcmd`，不联网（H7）。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| 单元 | `exec` 解析与字段互斥、`id` 规则与唯一性、前向/未知/非 exec 引用拒绝、占位符整元素替换、`when` 键/类型/操作符校验、`retry` 范围、`stdin`/`timeout_ms` 适用范围、归一化退出码映射、输出截断与 UTF-8 校验 | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs` |
| CLI E2E | `exec` 成功/非 0/启动失败/超时与原始退出码记录、文本/JSON 输出、`stdin` 字节传递、占位符数据传递、条件跳过与 `allow_failure`、重试次数（`delay_ms:0`）与最终结果、dry-run 零执行、引用错误退出码与 `error.code`、既有单步/多步回归 | `crates/fcmd-cli/tests/cli_e2e/main.rs` |
| 分发 | `tool-cmd` 裁剪与 `full` 构建均通过 feature 矩阵；wheel 与二进制同源 | `make feature-matrix`、`make check` |
| 文档 | S0001 / S0005 / README / ADR 0032 边界同轮更新；`make check-fast` 通过 | `fcmd check` |

## 分期

| 期 | 内容 | 风险 |
|---|---|---|
| **P1** | `exec` 步骤、`timeout_ms`、进程归一化退出码与错误码、输出捕获（含 1 MiB 上限/truncated）、文本/JSON 记录、dry-run/show 适配 | 中：需在 `fcmd_core::process` 上增加有界捕获/超时细节而不改变既有工具行为；外部退出码不能泄漏到 H6 |
| **P2** | 步骤 `id`、`{steps.<id>.stdout}` / `stderr` 占位符、`exec.stdin`、静态引用校验、值不可用/截断错误 | 中：引用作用域与跳过/失败步骤的可用性规则要严密；占位符整元素替换不得引入注入 |
| **P3** | `when` 条件、`allow_failure`、`retry`、`attempts` 记录、跳过原因、summary 计数与失败聚合 | 高：失败/跳过/重试/豁免组合多，需要决策表测试与输出契约同轮更新 |

## 后果

- **正向**：命令库可表达外部程序、步骤间数据传递、条件与重试，覆盖大部分日常编排；仍无 shell、无表达式语言、无新依赖；分阶段落地便于审查和回归；退出码与外层信封保持 H5/H6。
- **负向**：`cmd` schema 显著扩大，校验与执行状态机复杂度上升；`$FCMD_HOME` 可写即等价于可执行外部程序，信任边界依赖用户保护自己的命令库；`fcmd` 步骤暂不能作为数据源，表达力有限。
- **风险与缓解**：外部程序挂死 → 必填超时缺省 300 秒并复用 `process` kill 机制；输出撑爆内存 → 1 MiB 捕获上限与 `truncated` 标记；模式分裂 → `fcmd` 步骤不暴露 stdout 变量，`exec` 两种模式同一捕获路径；重试放大副作用 → 默认不重试（未配置 `retry` 时 1 次），文档与示例警示幂等性；配置错误延迟暴露 → 引用/键/类型在加载期严格校验。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P1 | 已落地 | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs`、`crates/fcmd-core/src/process.rs` | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs` | 6e44dbd |
| P2 | 已落地 | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs` | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs` | 6e44dbd |
| P3 | 已落地 | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs` | `crates/fcmd-cli/src/tools/builtin/cmd/mod.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs` | 6e44dbd |

## 交接（会话结束更新）

- 当前阶段：P1 / P2 / P3 均已落地并提交（ADR Implemented）
- 已完成：`fcmd-core::process::output_limited` 有界捕获与超时；`cmd` 步骤 schema（`id`/`exec`/`stdin`/`timeout_ms`/`when`/`retry`/`allow_failure`）、严格校验、统一执行引擎、`exec` 错误归一化、占位符与条件判断、重试与 `allow_failure`、dry-run/show 适配、单元与 E2E 测试、S0001 / S0005 / README / ADR 0031/0032 边界更新
- 下一步：无；后续若扩展 shell、表达式语言或让 `fcmd` 步骤输出变量，需另立 ADR 并更新边界
- 已知坑：文本模式下配置了 `retry` 的 `fcmd` 步骤，失败尝试的错误会由 `run_embedded` 直接输出、无法丢弃前几次 stderr（JSON 模式无此问题）；`when` 与占位符严格按 UTF-8 解码并去末尾 CR/LF，`stdin` 用原始字节（不要求 UTF-8，但截断仍视为不可引用）；`timeout_ms` 写在 `fcmd` 步骤只报适用范围错误