# S0001 CLI 契约

规格编号：S0001
来源代码：`crates/fcmd-cli/src/lib.rs`、`crates/fcmd-cli/src/tools/adr.rs`、`crates/fcmd-cli/src/tools/release.rs`、`crates/fcmd-cli/src/tools/git.rs`、`crates/fcmd-cli/src/tools/toolchain.rs`、`crates/fcmd-core/src/output.rs`、`crates/fcmd-core/src/error.rs`
最后核对：2026-12-15
相关 ADR：[ADR 0001](../adr/0001-toolkit-architecture-and-distribution.md) D1 / D5、[ADR 0004](../adr/0004-config-file-toml-schema.md)、[ADR 0005](../adr/0005-shell-completions-runtime-generation.md)、[ADR 0012](../adr/0012-cli-output-contract.md)、[ADR 0015](../adr/0015-adr-command-and-check.md)、[ADR 0016](../adr/0016-release-command.md)
相关约束：H1、H5、H6、H7

> 这份规格描述**用户能观察到的形状**：有哪些命令、退出码是什么、`--json` 长什么样。
> 改这里等于改对外契约，必须同轮改测试与 ADR 落地状态。

## 命令树

```text
fcmd [全局开关] <工具> [工具参数]
```

| 工具 | 分类 | 作用 | 状态 |
| --- | --- | --- | --- |
| `doctor` | 内置 | 环境自检：运行形态、平台、数据目录、解释器 | P0 |
| `hash` | 开发 | 文件 / 标准输入的 SHA-256 / SHA-512 | P0 |
| `json` | 开发 | 校验、格式化、压缩 JSON | P0 |
| `code` | 文本 | Base64 / Hex / URL / HTML / ROT13 编解码 | P1 |
| `regex` | 文本 | 正则匹配、查找、替换与分割 | P1 |
| `toml` | 开发 | TOML 取值、顶层键、JSON 格式化与语法校验 | P1 |
| `adr` | 开发 | ADR 一览与落地校验（`docs/adr`） | P1 |
| `release` | 开发 | 预演 / 执行发版：版本、说明、门禁、提交、tag、推送 | P1 |
| `git` | 开发 | 仓库初始化、暂存提交、子目录批量初始化、清理与推拉 | P1 |
| `toolchain` | 开发 | 外部工具链体检：内置画像或 `toolchain.toml` 清单，逐项校验命令与版本 | P1 |
| `path` | 开发 | 路径拼接、规范化、相对化、拆分与差异比较 | P1 |
| `search` | 开发 | 按文件名或内容递归搜索目录 | P1 |
| `rename` | 开发 | 批量重命名文件名主干：替换、插入、大小写 | P1 |
| `csv` | 开发 | CSV 预览、JSON 双向转换、列筛选与多文件合并 | P1 |
| `diff` | 开发 | 文本文件 unified diff 与目录差异比较 | P1 |
| `id` | 开发 | UUID v1/v4、UTC 时间戳与随机字母数字串 | P1 |
| `which` | 开发 | 跨平台查找可执行命令路径 | P1 |
| `wc` | 文本 | 行数、词数、字节数 | P0 |
| `stat` | 文本 | 均值、中位数、百分位、样本方差与标准差 | P1 |
| `config` | 内置 | 读写 `$FCMD_HOME/config.toml` | P1 |
| `completions` | 内置 | 生成 shell 补全脚本 | P1 |
| `tools` | 内置 | 列出全部工具及一句话说明（由 clap 树生成） | P0 |

`fcmd` 不带子命令时把分类索引打印到 **stderr** 并退出 2；`fcmd tools` 把同一份索引打印到 stdout（`--json` 时为扁平数组）。

> 上表是**默认构建**（wheel 与 `cargo build`）的命令集。独立二进制可以用 Cargo feature 裁剪工具（[ADR 0014](../adr/0014-binary-installer-feature-switches-and-sdk.md)）：
> 被裁掉的命令不会出现在 `--help` 与 `fcmd tools` 里，`tools` 本身始终存在；wheel 始终全量，
> `uvx fcmd` 的行为不随构建变化。

## 命令分类与颜色

- 分类 id 稳定：`builtin` / `dev` / `text` / `image`；中文标题只用于人读展示。
- 展示顺序固定：开发 → 文本 → 图像 → 内置（内置是元命令，垫底）；空分类不渲染，组内按名称排序。
- 颜色只出现在人读文本；`--json` 的任何字节都不含 ANSI。
- 只用基础 ANSI 16 色（开发蓝、文本黄、图像品红、内置青），颜色跟随终端主题，不用 256 色或 truecolor。
- `auto` 判定顺序：`NO_COLOR`（非空即禁用）→ `CLICOLOR_FORCE`（非空且非 `0` 强制）→ `TERM=dumb` / stdout 非终端（无色）。
- `--color always|never` 通过解析前预扫描生效，因此 `fcmd --help`、用法错误与工具输出用同一套策略；配置文件里的 `color` 只作用于 fcmd 自己的输出，不参与预扫描（解析前不读配置，坏配置也要能看到帮助）。
- Windows 旧控制台由 `anstream` 做 ANSI → Win32 转换，用户不需要额外设置。

## 全局开关

| 开关 | 作用 | 默认 |
| --- | --- | --- |
| `--json` | 以 JSON 信封输出 | 关 |
| `-q, --quiet` | 只输出错误（`--json` 下错误仍走信封） | 关 |
| `-v, --verbose` | 增加诊断输出，可重复 | 0 |
| `--color` | 颜色策略：`auto` / `always` / `never` | `auto`（可被配置文件覆盖） |

`auto` 的完整判定见上一节（`NO_COLOR` / `CLICOLOR_FORCE` / `TERM` / 终端）；`always` 忽略这些条件（`--quiet` 仍然不输出装饰）。`--color` 也作用于 clap 生成的帮助与用法错误。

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

`adr check` 发现 ADR 不合规按「输入数据不合法」返回 4：它不是运行失败（1），也不是用法错误（2）。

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
| `error.details` | array | 可选；结构化明细，目前 `adr check`、`release` 与 `git subrepos` 使用，元素字段见各工具小节 |

`error.details` 是兼容扩展（[ADR 0015](../adr/0015-adr-command-and-check.md)、[ADR 0016](../adr/0016-release-command.md)；`git subrepos` 部分失败时也用）：不带它的错误信封与旧版逐字节一致，顶层仍是 `ok` / `tool` / `version` / `error`。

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

### `code`

子命令：`base64` / `hex` / `url` / `html` / `rot13`。默认编码，`--decode` 解码；
`TEXT` 省略或传 `-` 时读标准输入。

```json
{"action":"base64","decode":false,"result":"YWJj"}
```

- 解码结果必须是 UTF-8，否则退出 4；
- Base64 使用标准字母表与填充；Hex 忽略空白；
- URL 只做百分号编解码（`+` 不转空格）；HTML 处理常见实体与数字实体；
- ROT13 只转换 ASCII 字母；
- 非法编码退出 4，标准输入读取失败退出 1。

### `regex`

子命令：`match` / `find` / `replace` / `split`。`TEXT` 省略或传 `-` 时读标准输入；
终端下没有输入退出 4。语法为 Rust `regex-lite` 子集：支持捕获组、命名组、字符类与常用量词，
模式内不支持 lookaround 和反向引用（替换串的反向引用见下）。

```json
{"action":"match","result":{"match":"user@example","start":0,"end":12,"groups":["user","example"]}}
```

- `match` 只从文本**开头**匹配，不是全文搜索；`groups` 按捕获组顺序，未参与匹配的组为空串；
  `start` / `end` 是字符偏移（不是字节偏移）；未匹配时 `result` 为 `null`；
- `find` 返回所有非重叠匹配的完整文本；没有匹配时 `result` 为空数组；
- `replace` 替换所有匹配，替换串用 `$1` / `$name` 引用捕获组，也兼容旧版的 `\1` / `\g<name>`；
- `split` 返回分段数组，保留首尾空段；
- 非法正则退出 4。

### `toml`

子命令：`get <FILE> <KEY>` / `keys <FILE>` / `format <FILE>` / `validate <FILE>`；
`FILE` 为 `-` 时读标准输入。

```json
{"action":"get","file":"pyproject.toml","key":"project.name","value":"fcmd"}
```

- `get` 按点路径进入表；键不存在或中途不是表退出 4；
- `format` 输出整份文档的 JSON 缩进结果，不重排 TOML，也不把注释带进输出；
- TOML 日期时间在 JSON 中输出为字符串（如 `1979-05-27T07:32:00Z`），不暴露库内部结构；
- `validate` 只校验语法，成功时 `valid:true`；
- 文件读不到退出 1，TOML 语法错误退出 4。

### `path`

子命令：`show` / `rel` / `join` / `kind` / `norm` / `diff`。

```json
{"action":"show","input":".","absolute":"C:\\Dev\\fcmd","anchor":"C:\\","parent":"C:\\Dev","name":"fcmd","stem":"fcmd","suffix":null,"suffixes":[],"parts":["C:\\","Dev","fcmd"]}
```

- 规范化只做词法处理：展开 `~`、转绝对路径、消掉 `.` / `..`，不解析符号链接；
- `kind` 只看字面写法，`~` 与相对路径都算相对路径；
- `rel` 要求目标在基准路径下，否则退出 4；同一路径返回 `.`；
- `diff` 按路径组件比较，输出 `common` / `only1` / `only2`；
- `join` 至少一个片段；后一个绝对路径会替换前面的结果；
- `show` 的 `suffix` 带点（如 `.gz`），`suffixes` 为多段扩展名数组。

### `stat`

子命令：`mean` / `median` / `percentile` / `stddev` / `variance` / `summarize`；
每个子命令接受 `[FILE]`，`-` 读标准输入；省略 `FILE` 时若有管道输入则读标准输入。

```json
{"action":"mean","count":3,"result":2.0}
```

- 输入每行一个数字，空行与 `#` 注释行忽略；解析失败退出 4；
- `percentile --p 0..100` 使用线性插值；超出范围退出 4；
- `stddev` / `variance` 为样本统计量（除以 `n-1`），少于 2 个点退出 4；
- `summarize` 输出 `count/sum/mean/median/min/max/stddev/variance`，单点样本的离散度记为 0。

### `which`

```json
{"commands":[{"name":"git","path":"C:\\Program Files\\Git\\cmd\\git.EXE"}],"missing":[]}
```

- 命令带路径分隔符时直接检查该路径；否则按 `PATH` 查找；
- Windows 无扩展名时按 `PATHEXT` 依次尝试；
- `missing` 非空仍返回 0，便于一次查询多个命令；找不到不是运行失败；
- 文本模式逐行输出 `<name> -> <path>` 或 `<name> -> 未找到`。

### `search`

子命令：`name <DIR> <GLOB>` / `content <DIR> <REGEX>`；`DIR` 必须存在，否则退出 4。

```json
{"action":"name","matches":["src/a.py"],"total":1,"returned":1,"truncated":false}
```

- `name` 按文件名做 fnmatch：`*` / `?` / `[abc]` / `[!abc]`；默认 Windows 不区分大小写、
  其他平台区分，`--case-sensitive` 可强制区分；`--include-dirs` 同时返回目录；
- `content` 逐行匹配内容正则（与 `regex` 工具相同的 `regex-lite` 子集）；`--extension .py` 与 `--extension py` 等价；
  二进制文件（前 8192 字节含 NUL）跳过，每个文件最多读 100000 行；
- 默认跳过 `.git`、`__pycache__`、`.venv`、`.idea`、`.vscode`、`node_modules`、`dist`、
  `build`、`.pytest_cache`、`.tox`、`.mypy_cache`、`.ruff_cache`、`.pyrefly_cache` 与 `*.egg-info`；
- 不递归进入符号链接目录；
- `--limit N` 限制返回条数（0 不限），`--count` 只输出总数且不受 limit 影响；
- 文本模式逐行输出路径，或在 content 下输出 `<path>:<line>:<text>`；截断时追加总数提示；
- 目录不存在退出 4，内容正则错误退出 4。

### `rename`

子命令：`replace <PATTERN> <REPLACEMENT> <FILE...>` / `insert <TEXT> <FILE...> [--position N]` /
`case <lower|upper|title> <FILE...>`。`replace` 使用与 `regex` 相同的 `regex-lite` 子集；
只改文件名主干，保留最后一个扩展名；默认执行，`--preview` 只打印计划。

```json
{"action":"replace","preview":false,"changes":[{"from":"a.txt","to":"b.txt","status":"renamed","detail":null}],"renamed":1,"skipped":0,"missing":0,"failed":0}
```

- 目标已存在且不是同一个文件时跳过，不覆盖；`status` 取 `renamed` / `preview` / `skipped` /
  `missing` / `failed`；
- 替换串同样兼容 `$1` / `$name` 与旧版 `\1` / `\g<name>`；
- 实际执行采用两阶段改名：先把源文件移到同目录临时名，再落到目标名；失败时尽力回滚；
- 新名称为空、为 `.` / `..` 或包含 `/`、`\` 时跳过；重复文件、非普通文件跳过；
- `insert` 的 `--position` 负数从末尾计算，超出范围自动截断；
- `case` 的 `title` 以非字母字符为词边界（接近 Python `str.title()`）；
- 单文件改名失败或跳过不改变整体退出码，数量在 `failed` / `skipped` / `missing` 中报告；
- 替换正则非法退出 4。

### `csv`

子命令：`show FILE` / `to-json FILE` / `from-json FILE` / `select FILE COLUMN...` /
`merge FILE FILE...`。读取按 RFC 4180 处理引号、转义引号与字段内换行；空行是空记录。
写入统一使用 `\n`，字段仅在包含逗号、双引号或换行时加引号；父目录自动创建。

```json
{"action":"show","file":"a.csv","rows":5,"total_rows":2,"returned":2,"truncated":false,"columns":["name","age"],"data":[["Alice","30"],["Bob","25"]]}
```

`show`：

- `--rows N` 是请求预览的行数（默认 5），`total_rows` 是数据行总数，`returned` 是实际返回行数；
  `truncated` 表示还有未显示的数据行；
- `--no-header` 时首行不当作表头，`columns` 为空数组，`data` 从第一行开始。

`to-json`：

```json
{"action":"to-json","file":"a.csv","count":2,"rows":[{"name":"Alice","age":"30"}]}
```

- 表头是对象键；数据行不足列数时按空字符串补齐，因此每行对象字段齐全；
- 文本模式直接输出 JSON 数组，`--indent 0..=16` 控制缩进（默认 2）；
- 对象字段顺序与表头一致。

`from-json`：

```json
{"action":"from-json","file":"a.json","output":"a.csv","header":["name","age"],"rows":[["Alice","30"]],"count":1}
```

- 顶层必须是数组，元素必须是对象；否则退出 4；
- 表头按键在对象中第一次出现的顺序合并；某行缺少某键时该列留空；
- 值转字符串：字符串原样，数字用 JSON 表示，布尔为 `true` / `false`，`null` 与缺失为空串，
  数组 / 对象用紧凑 JSON 表示；
- 默认输出到源文件同名的 `.csv`，`--output` 可改路径。

`select`：

```json
{"action":"select","file":"a.csv","output":null,"header":["age"],"rows":[["30"]],"count":1}
```

- 列按命令行给出的顺序输出；列名不存在退出 4；
- 不给 `--output` 时打印表格（`--json` 时 `rows` 全量返回）；给 `--output` 时写 CSV，`output` 为路径。

`merge`：

```json
{"action":"merge","files":["a.csv","b.csv"],"mode":"union","output":null,"header":["name","age","city"],"rows":[["Alice","30",""]],"count":1}
```

- 至少 2 个文件；`union` 按首次出现顺序合并表头，`intersection` 保留第一个文件的顺序与所有文件共有列；
- 每个文件的每一行都保留，缺少的列补空串；文本模式打印表格或写 `--output`。

### `diff`

子命令：`file FILE1 FILE2 [--context N]` / `dir DIR1 DIR2 [--pattern GLOB] [--no-recursive]`。

```json
{"equal":false,"diff":"--- a.txt\n+++ b.txt\n@@ -1 +1 @@\n-old\n+new\n","added":1,"removed":1,"hunks":1}
```

`file`：

- 使用 Myers 行差分输出 unified diff；`--context` 默认 3，`0` 表示只输出变更行；
- 比较前把 CRLF / CR 统一成 LF，并去掉 UTF-8 BOM；行尾是否带换行参与比较，
  缺失换行的最后一行在 diff 中标记 `\ No newline at end of file`；
- 前 1024 字节含 NUL 的文件判为二进制，退出 4；文件不存在、不是普通文件也退出 4；
- `equal=true` 时 `diff` 为空串；`added` / `removed` 是新增 / 删除行数，`hunks` 是 hunk 数；
- 颜色由全局 `--color` 控制：文本模式 `-` 红、`+` 绿、`@@` 青；`--json` 的 `diff` 永不含 ANSI。

`dir`：

```json
{"equal":false,"only_left":["only.txt"],"only_right":[],"different":["same-name.txt"],"errors":[]}
```

- 按相对路径集合比较；`only_left` / `only_right` / `different` / `errors` 都按路径排序；
- `--pattern` 是文件名 fnmatch（默认 `*`），只比较匹配的文件；默认递归子目录，`--no-recursive` 只看当前层；
- 不递归进入符号链接目录；读取失败的文件放进 `errors`，不中断其余比较；
- 目录不存在退出 4；目录完全一致时 `equal=true` 且四个数组都为空。

### `id`

子命令：`uuid [--version 1|4]` / `timestamp [--fmt iso|unix]` / `random [--length N]`。

```json
{"action":"uuid","version":4,"value":"6f1c2a4e-9d38-4b7a-8c21-5e6f7a8b9c0d"}
```

- `uuid` 默认 v4；v1 使用当前时间、随机 clock sequence 与随机 node，
  v4 与随机串使用操作系统熵源；
- `timestamp` 默认 `iso`，输出 UTC ISO 8601（形如 `2026-12-15T04:45:38Z`）；
  `unix` 输出秒级 Unix 时间戳字符串；
- `random` 默认长度 16，字符集为 ASCII 字母与数字；长度必须大于 0 且不超过 1,000,000，否则退出 4；
- 文本模式只输出值本身；`--json` 的 `data` 字段为 `action` / `version`（仅 uuid）/ `format`（仅 timestamp）/
  `length`（仅 random）/ `value`。

### `adr`

`adr` 管理 `docs/adr`：默认是只读视图，`check` 子命令做落地校验。只读文件系统，不调 git、不联网。

```json
{"ok":true,"tool":"adr","version":"0.5.0","data":{"adr_dir":"docs/adr","summary":{"adrs":15,"phases":24,"landed":18,"dropped":0,"in_progress":0,"not_started":6},"adrs":[{"file":"0011-release-only-on-cnb.md","number":"0011","title":"发版只走 CNB…","status":"Accepted","counts":{"landed":3,"dropped":0,"in_progress":1,"not_started":0},"phases":[{"id":"P1","state":"in_progress","code":"crates/fcmd-py","test":"—","commit":"—"}]}],"skipped":[]}}
```

- `--root` 默认 `.`，`--dir` 默认 `<root>/docs/adr`；代码落点相对 `--root` 解析，`\` 归一成 `/`；
- 视图的 `--json` 始终全量（`--all` 只影响文本）；`state` 是稳定 id：`landed` / `dropped` / `in_progress` / `not_started`；
- 校验通过时 `data` 为 `{"adr_dir":…,"checked":{"adrs":15,"phases":24,"landed":18},"problems":[],"warnings":[…]}`；
- 校验不通过时退出 4、`error.kind="data"`，`error.details[]` 每项为 `{"level":"error|warn","rule":"…","file":"docs/adr/…","phase":"P1","message":"…"}`；`phase` 只在该条明确对应某期时出现，`rule` 稳定、文案可变；
- `rule` 取值：`file-name` / `number-duplicate` / `title-number-mismatch` / `status-missing` / `status-invalid` / `status-retired` / `landing-missing` / `landing-header` / `landing-empty` / `state-invalid` / `code-path-absent` / `code-path-missing` / `commit-empty` / `implemented-in-progress` / `handover-missing` / `handover-field` / `accepted-all-landed` / `proposed-has-landed`；
- 目录不存在退出 3；只有警告退出 0；单份格式异常在视图里只跳过，并提示跑 `check`；
- 文本模式下校验明细走 stderr、摘要走 stdout，`--quiet` 仍能看到明细。

### `release`

`release` 是发版工具：默认只读预演；`--apply` 按顺序跑完全部步骤（版本同步 → 说明骨架 → 门禁 → 提交 → tag → 推送），没有中间档位。当前识别 fcmd 与 speeda 两种仓库布局（[ADR 0016](../adr/0016-release-command.md)）。

```text
fcmd release [--root DIR] [--version X.Y.Z] [--apply] [--remote NAME] [--no-gates]
```

```json
{"ok":true,"tool":"release","version":"0.4.2","data":{"project":"fcmd","root":".","stage":"plan","version":{"from":"0.4.2","to":"0.4.3","tag":"v0.4.3"},"checks":[{"id":"version","level":"ok","message":"版本落点一致：0.4.2 → 0.4.3"}],"steps":[{"id":"bump","status":"planned","detail":"Cargo.toml、Cargo.lock"}],"files":[],"next":["fcmd release --apply"]}}
```

- `--root` 默认 `.`；`--version` 默认当前版本 patch+1，`--apply` 之后沿用 `.git/fcmd-release` 里的同一版本；`--remote` 默认优先 `cnb`，其次 `origin`，再次唯一远端；
- `data.stage` 稳定取值 `plan` / `apply`；`step.status` 取 `planned` / `done` / `skipped` / `failed`；
- `data.version` 为 `{from,to,tag}`；`data.files` 是本次写过的路径；`data.next` 是下一步可执行命令；
- `checks[].id` 稳定：`project` / `branch` / `worktree` / `version` / `tag` / `notes` / `readme` / `tag-flow` / `remote` / `gates`；`level` 取 `ok` / `warn` / `error`；
- `steps[].id` 稳定：`bump` / `notes` / `gates` / `commit` / `tag` / `push`；
- 预检有 error 时退出 3、`error.kind="precondition"`，`error.details[]` 每项 `{"id":"version","level":"error","message":"…"}`，`id` 与 `checks[].id` 一致；
- 降级（目标版本低于当前）退出 4；`--no-gates` 跳过 fmt / clippy / test；非 `main` 分支与未填写的说明骨架只 warn；
- `--apply` 会 tag 与推送，因此会先 `git fetch` 判远端是否落后；预演不联网；
- speeda 的 `tag` / `push` 步骤固定为 `skipped`：本命令只到提交，tag 由 `make release` 在 OCI 制品校验后打；
- 文本模式：预检用 `✓` / `!` 标记，步骤与下一步分节输出。

### `toolchain`

`toolchain` 体检「这台机器能不能跑这个仓库的 make 目标」：默认只读、不装任何东西、不执行项目脚本。内置 fcmd 与 speeda 两种画像，其它项目用仓库根目录的 `toolchain.toml` 自己声明。

```text
fcmd toolchain [--root DIR] [--profile auto|fcmd|speeda] [--manifest FILE] [--scope core|build|release|all] [--advisory]
```

```json
{"ok":true,"tool":"toolchain","version":"0.4.2","data":{"profile":"speeda","title":"Tauri 桌面 + OCI Windows 制品","root":"F:\\Dev\\speeda","scope":"all","os":"windows","checks":[{"id":"bash","status":"ok","version":"5.2.37","detail":"C:\\Program Files\\Git\\bin\\bash.exe","why":"Makefile 的入口（Git Bash）"}],"summary":{"ok":18,"warn":0,"fail":0,"skipped":2}}}
```

- `--root` 默认 `.`；`--profile` 默认 `auto`，按目录识别：有 `apps/desktop/src-tauri/tauri.conf.json` + `crates/core` 是 speeda，有 `crates/fcmd-core` + `pyproject.toml` 是 fcmd（与 `release` 同一口径）；
- 清单来源的优先级：`--manifest FILE` > `--profile` > 已知仓库布局 > `<root>/toolchain.toml`；四者都没有则退出 3，提示用 `--profile` 或 `--manifest`；
- 走清单时 `profile` 为 `"manifest"`，并多一个 `manifest` 字段给清单绝对路径；内置画像不带这个字段；
- `--scope` 默认 `all`，`core` ⊂ `build` ⊂ `release`：`core` 是内环门禁（fmt / clippy / test），`build` 加打包工具，`release` 加发版工具；
- `checks[].id` 稳定（`bash` / `make` / `git` / `cargo` / `msvc` / `oras` …），`status` 取 `ok` / `warn` / `fail`；`version` 可能缺省；`detail` 是路径或说明；`fix` 只在非 ok 时出现，给一条装法；
- `summary` 与 `checks` 逐项对得上；`skipped` 是因范围或平台没检查的项（如 Windows 上跳过 `tar` / `cc`）；
- 有 `fail` 时退出 3、`error.kind="precondition"`，`error.details[]` 每项 `{"id","detail","fix","why"}`；`--advisory` 只报告、退出 0，用于 CI 体检；
- 可选项（WebView2、NSIS 缓存、前端依赖、令牌、git 远端）缺失只 warn，不影响退出码；版本低于下限、或与仓库钉住的版本不一致（如 `rust-toolchain.toml`）会点名；
- `--json` 失败时只出错误信封，不先打一份 `data`：一次调用一个 JSON。

#### `toolchain.toml`

```toml
[[tool]]
id = "bash"            # 必填：命令名，也是 which / 环境变量名
min = "5.0"            # 可选：版本下限，只用于命令检查
scope = "core"         # 可选：core / build / release，默认 core
optional = false       # 可选：缺了只 warn
os = "unix"            # 可选：any / windows / unix，默认 any
why = "Makefile 的入口" # 可选：缺这项时的影响
fix = "装 Git Bash"     # 可选：装法提示

[[tool]]
id = "CNB_TOKEN"       # 只报「已设置 / 未设置」，不回显值
env = true
optional = true

[[tool]]
id = "ui-deps"         # 目录存在性检查
dir = "apps/desktop/node_modules"
scope = "build"
```

- 顶层只认 `[[tool]]`；每个条目允许 `id` / `min` / `scope` / `optional` / `why` / `fix` / `os` / `env` / `dir`，多写字段按数据错误拒绝（防拼错静默失效）；
- 检查形态三选一：默认查命令，`env = true` 查环境变量，`dir = "…"` 查目录（相对 `--root`）；
- 校验：`id` 非空且不重复、`scope` / `os` 取值合法、`env` 与 `dir` 互斥、`min` 只能配命令检查、清单不能为空；不合规退出 4、`error.kind="data"`，并在 `message` 里点到具体条目；
- `why` / `fix` 可以省略，省略时分别补「`{id}` 是项目声明的外部依赖」和「装好 `{id}` 后重试（按项目文档）」，保证每条检查都有解释。

### `git`

`git` 管仓库日常：初始化、暂存提交、子目录批量初始化、清理与推拉。默认只操作 `--root` 指定的目录（默认当前目录），不联网；`push` / `pull` 直接交给本机 git，网络与凭据由 git 自己处理。

```text
fcmd git [--root DIR] <init|commit|subrepos|clean|push|pull> [参数]
```

子命令与旧版 `gittool` 对齐，旧短名保留为可见别名：

| 子命令 | 旧别名 | 作用 |
| --- | --- | --- |
| `init` | `i` | 初始化仓库并提交；已是仓库时只提交 |
| `commit` | `a` | 暂存全部更改并提交（要求已是仓库） |
| `subrepos` | `isub` | 为当前目录下每个非隐藏子目录初始化仓库并提交 |
| `clean` | `c` | 清理未跟踪文件并打印状态；`--all` 对应旧版 `ca` |
| `push` | `p` | 推送当前分支 |
| `pull` | `pl` | 拉取当前分支 |

```json
{"ok":true,"tool":"git","version":"0.4.2","data":{"action":"commit","root":"F:\\Dev\\fcmd","branch":"main","message":"chore: update","steps":[{"name":"add","status":"ok","detail":"已暂存 2 个文件"},{"name":"commit","status":"ok","detail":"[main abc1234] chore: update"}],"summary":{"ok":2,"skipped":0,"failed":0}}}
```

- `--root` 默认 `.`，是全局参数，放在子命令前后都行；工具名也可写 `gitt` / `gittool`；
- `init` / `commit` 都先 `git add .`，默认排除办公文档临时产物（`~$*`、`.~lock.*#`、`*.tmp`），排除不等于删除；暂存区没有内容时提交标 `skipped`、退出 0；
- `commit` / `clean` / `push` / `pull` 要求当前目录已在仓库内（子目录也算），否则退出 3、`error.kind="precondition"`；
- `clean` 默认执行 `git clean -xfd` 并保留 `.vscode` / `.idea` / `.editorconfig` / `.trae` / `.qoder` / `.venv` / `.ruff_cache` / `.tox` / `node_modules`；`--all` 连这些目录一起清。清理后的 `git status --porcelain` 进 `changes[]`；
- `subrepos` 跳过以 `.` 开头的目录与已是仓库的子目录；某个子目录失败不中断其余目录，成功的照常打印，整体退出 1、`error.kind="failure"`，`error.details[]` 每项 `{"path","status","detail"}`；
- `push` / `pull` 失败（没有远端、没有 upstream、网络或凭据问题）退出 1，`error.message` 带 git 的最后一行；分支取自 `symbolic-ref --short HEAD`，detached 时 `branch` 缺省；
- `summary` 与 `steps`（`subrepos` 时为 `repos`）逐项对得上；`skipped` 表示已在仓库、没有可提交内容或没有可初始化的子目录；
- `--root` 不存在或提交信息为空白退出 4；找不到 `git` 可执行文件退出 3。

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

### `tools`

```json
{"tools":[{"name":"hash","category":"dev","about":"计算摘要：文件、目录批量或标准输入"}]}
```

- 数组顺序与文本索引一致：先按分类（开发 → 文本 → 图像 → 内置），组内按名称；
- `category` 是稳定 id（`builtin` / `dev` / `text` / `image`），中文标题只用于文本模式；
- 新增字段按兼容扩展处理，不改变信封与退出码。

## 环境变量

| 变量 | 作用 | 优先级 |
| --- | --- | --- |
| `FCMD_HOME` | 数据目录，缺省 `~/.fcmd` | 高于内置默认，低于 CLI 参数 |
| `FCMD_OUTPUT` | `json` 等价于默认 `--json`；`text` 可压过配置文件里的 `json` | 低于显式 `--json` |
| `NO_COLOR` | 非空即禁用颜色 | 低于 `--color always` |
| `CLICOLOR_FORCE` | 非空且非 `0` 时在 `auto` 下强制上色 | 低于 `NO_COLOR`，高于终端判定 |
| `TERM` | 为 `dumb` 时视为不支持颜色 | 参与 `auto` 判定 |

配置优先级：CLI 参数 > 环境变量 > `$FCMD_HOME/config.toml` > 内置默认。
`--color` 未显式给出时才读取配置文件里的 `color`；`--quiet` 与配置里的 `quiet` 取或。

## 标准输入

`hash` 在没有 FILE 且 stdin 不是终端时自动读 stdin；显式 `--stdin` 或 `-` 也读。
多个输入时按参数顺序输出，不去重。

## 变更规则

- 新增工具：不改本规格的结构，在「命令树」表加一行，并在 `registry.rs` 选分类。
- `data` 内新增字段（如 `tools.category`）属兼容扩展，同轮更新本节与测试。
- 改信封字段、退出码、全局开关：属于 S2，先改本规格 + ADR，再改代码。
- 文案（`error.message`、帮助文本）可自由改，但 `kind` 与退出码不行。