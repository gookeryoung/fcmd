# S0001 CLI 契约

规格编号：S0001
来源代码：`crates/fcmd-cli/src/lib.rs`、`crates/fcmd-core/src/output.rs`、`crates/fcmd-core/src/error.rs`
最后核对：2026-12-14
相关 ADR：[ADR 0001](../adr/0001-toolkit-architecture-and-distribution.md) D1 / D5、[ADR 0004](../adr/0004-config-file-toml-schema.md)、[ADR 0005](../adr/0005-shell-completions-runtime-generation.md)、[ADR 0012](../adr/0012-cli-output-contract.md)
相关约束：H1、H5、H6、H7

> 这份规格描述**用户能观察到的形状**：有哪些命令、退出码是什么、`--json` 长什么样。
> 改这里等于改对外契约，必须同轮改测试与 ADR 落地状态。

## 命令树

```text
fcmd [全局开关] <工具> [工具参数]
```

| 工具 | 作用 | 状态 |
| --- | --- | --- |
| `doctor` | 环境自检：运行形态、平台、数据目录、解释器 | P0 |
| `hash` | 文件 / 标准输入的 SHA-256 / SHA-512 | P0 |
| `json` | 校验、格式化、压缩 JSON | P0 |
| `wc` | 行数、词数、字节数 | P0 |
| `config` | 读写 `$FCMD_HOME/config.toml` | P1 |
| `completions` | 生成 shell 补全脚本 | P1 |
| `tools` | 列出全部工具及一句话说明（由 clap 树生成） | P0 |

`fcmd` 不带子命令时打印帮助并退出 2（`arg_required_else_help`）。

## 全局开关

| 开关 | 作用 | 默认 |
| --- | --- | --- |
| `--json` | 以 JSON 信封输出 | 关 |
| `-q, --quiet` | 只输出错误（`--json` 下错误仍走信封） | 关 |
| `-v, --verbose` | 增加诊断输出，可重复 | 0 |
| `--color` | 颜色策略：`auto` / `always` / `never` | `auto`（可被配置文件覆盖） |

`auto` 同时要求「stdout 是终端」且「未设置 `NO_COLOR`」；`always` 忽略这两个条件（`--quiet` 仍然不输出装饰）。

## 退出码

| 码 | 含义 | 典型场景 |
| --- | --- | --- |
| 0 | 成功 | 命令完成 |
| 1 | 运行失败 | 文件读不到、哈希计算 IO 错 |
| 2 | 用法错误 | 未知子命令、缺参数（clap 产出） |
| 3 | 前置条件不满足 | `doctor` 发现目录不可写 |
| 4 | 输入数据不合法 | 没有输入、格式不符 |
| 70 | 内部缺陷 | panic 兜底（`catch_unwind`） |

**这张表是 ABI。** 新增码必须写新 ADR 并升 minor。

## JSON 信封

成功：

```json
{"ok":true,"tool":"hash","version":"0.1.0","data":{"algorithm":"sha256","items":[{"source":"-","digest":"ba78…15ad"}]}}
```

失败：

```json
{"ok":false,"tool":"hash","version":"0.1.0","error":{"kind":"failure","message":"无法读取 x.txt：..."}}
```

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `ok` | bool | 唯一该用来判断成败的字段 |
| `tool` | string | 子命令名，稳定 |
| `version` | string | `fcmd` 版本，与 `--version` 一致 |
| `data` | object | 成功时的载荷，各工具自定义但字段名稳定 |
| `error.kind` | string | `failure` / `precondition` / `data` / `internal`，与退出码一一对应 |
| `error.message` | string | 允许改文案，不保证稳定 |

错误信封写到 **stdout**（与 `data` 同一通道），这是为了让 `fcmd ... --json | jq` 在失败时也能解析；
人读的错误写到 stderr。

## 各工具的 `data`

### `hash`

```json
{"algorithm":"sha256","items":[{"source":"README.md","digest":"465a…c53d"}]}
```

- `algorithm`：`sha256` 或 `sha512`；
- `source`：文件路径，标准输入为 `-`；
- 文本模式输出与 `sha256sum` 对齐：`<digest>  <source>`。

### `doctor`

```json
{"runtime":"python","version":"0.1.0","checks":[{"name":"home","ok":true,"detail":"C:\\Users\\x\\.fcmd（可写）"}],"failed":0}
```

- `runtime`：`native` 或 `python`；
- `checks` 含 `config` 项：配置文件不可解析时 `ok:false`，但 `doctor` 本身仍能运行；
- `failed`：未通过项数量；`--advisory` 时不改变退出码。

### `json`

格式化（默认）或压缩（`--compact`）时，`data` 带解析后的文档：

```json
{"source":"a.json","value":{"a":1}}
```

只校验（`--check`）时只报结论，不回传文档：

```json
{"source":"a.json","valid":true}
```

- 输入：一个 FILE，`-` 或省略时读 stdin；stdin 是终端且未给 FILE 时报数据错误（4）；
- JSON 不合法是数据错误（4），`error.message` 带行号与列号；
- 字段顺序不保证与输入一致（serde_json 默认按字典序输出）；
- 文本模式输出格式化结果；`--check` 在文本模式下只打一行成功标记。

### `wc`

```json
{"items":[{"source":"-","lines":2,"words":3,"bytes":16}],"total":{"lines":2,"words":3,"bytes":16}}
```

- 默认三列（行 / 词 / 字节）；`--lines`、`--words`、`--bytes` 选中哪列就只输出哪列；
- 多个文件时文本模式追加一行 `total`；`--json` 始终带 `total`；
- 「词」按 ASCII 空白分隔，UTF-8 多字节字符不会被拆开；
- 文本输出与 `-` 输入的对齐方式：`<8 宽数字>  <source>`。

### `config`

`config` 管理 `$FCMD_HOME/config.toml`，子命令：`path` / `list` / `get <key>` / `set <key> <value>` / `unset <key>`。
键只有三个：`output`（`text` / `json`）、`color`（`auto` / `always` / `never`）、`quiet`（`true` / `false`）。

```json
{"path":"C:\\Users\\x\\.fcmd\\config.toml","exists":true,"values":{"output":"json","color":"never"}}
```

- `get` 在键未设置时退出 3；`unset` 对不存在的键返回 `removed:false` 且退出 0（幂等）；
- `set` 的取值非法退出 4；写入前会重新解析整份文件，注释与键顺序保留；
- 配置文件解析失败时，除 `doctor` / `config` 外的命令退出 3，并在 `--json` 下给出 `kind:"precondition"`；
- `doctor` / `config` 自身不读配置默认值（否则坏配置会让修复入口也起不来），需要 JSON 时显式 `--json`。

### `completions`

```json
{"shell":"bash","script":"_fcmd() { ... }"}
```

- 参数是 `bash` / `zsh` / `fish` / `powershell` / `elvish`；
- 文本模式把脚本原样写到 stdout，不修改任何 rc 文件；`--json` 把脚本放进信封。

## 环境变量

| 变量 | 作用 | 优先级 |
| --- | --- | --- |
| `FCMD_HOME` | 数据目录，缺省 `~/.fcmd` | 高于内置默认，低于 CLI 参数 |
| `FCMD_OUTPUT` | `json` 等价于默认 `--json`；`text` 可压过配置文件里的 `json` | 低于显式 `--json` |
| `NO_COLOR` | 非空即禁用颜色 | 低于 `--color always` |

配置优先级：CLI 参数 > 环境变量 > `$FCMD_HOME/config.toml` > 内置默认。
`--color` 未显式给出时才读取配置文件里的 `color`；`--quiet` 与配置里的 `quiet` 取或。

## 标准输入

`hash` 在没有 FILE 且 stdin 不是终端时自动读 stdin；显式 `--stdin` 或 `-` 也读。
多个输入时按参数顺序输出，不去重。

## 变更规则

- 新增工具：不改本规格的结构，只在「命令树」表加一行。
- 改信封字段、退出码、全局开关：属于 S2，先改本规格 + ADR，再改代码。
- 文案（`error.message`、帮助文本）可自由改，但 `kind` 与退出码不行。