# S0003 文本与数据工具契约

规格编号：S0003
来源代码：`crates/fcmd-cli/src/tools/data/code.rs`、`crates/fcmd-cli/src/tools/text/regex.rs`、`crates/fcmd-cli/src/tools/data/toml.rs`、`crates/fcmd-cli/src/tools/data/yaml.rs`、`crates/fcmd-cli/src/tools/data/env.rs`、`crates/fcmd-cli/src/tools/file/path.rs`、`crates/fcmd-cli/src/tools/calc/stat.rs`、`crates/fcmd-cli/src/tools/text/wc.rs`、`crates/fcmd-cli/src/tools/data/csv.rs`、`crates/fcmd-cli/src/tools/file/diff.rs`、`crates/fcmd-cli/src/tools/data/id.rs`、`crates/fcmd-cli/src/tools/calc/date.rs`、`crates/fcmd-cli/src/tools/calc/conv.rs`、`crates/fcmd-cli/src/tools/text/case.rs`、`crates/fcmd-cli/src/tools/text/text.rs`、`crates/fcmd-cli/src/tools/calc/math.rs`、`crates/fcmd-cli/src/tools/calc/color.rs`、`crates/fcmd-cli/src/tools/data/ini.rs`、`crates/fcmd-cli/src/tools/data/ip.rs`、`crates/fcmd-cli/src/tools/data/rand.rs`、`crates/fcmd-cli/src/tools/data/url.rs`、`crates/fcmd-cli/src/tools/data/xml/mod.rs`
最后核对：2026-12-16
相关 ADR：[ADR 0012](../adr/0012-cli-output-contract.md)、[ADR 0027](../adr/0027-portable-machine-output.md)、[ADR 0028](../adr/0028-error-self-correction.md)、[ADR 0030](../adr/0030-env-tool-and-wsl-config-writes.md)
相关约束：H5、H6、H7

> 本规格是 [S0001](0001-cli-contract.md) 的工具级 `data` 契约拆分。
> 命令树、全局开关、退出码与 JSON 信封以 S0001 为准，本文件不重复定义。
> JSON 中语义为路径的字段与输出编码按 S0001「路径字段与编码」执行（`/` 分隔、相对路径去前导 `./`）；文本模式保持平台显示。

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

### `url`

子命令：`parse <URL>` / `query <URL> <KEY>` / `addquery <URL> <KEY> <VALUE>` / `baseurl <URL>`。
旧版别名 `urltool` 仍可用。零依赖严格子集：按 RFC 3986 组分切分并保留原始拼写，
不做 WHATWG 规范化、不解析点段；scheme 统一输出小写。

```json
{"action":"parse","scheme":"https","netloc":"example.com","path":"/a","query":"x=1","fragment":"top"}
{"action":"query","key":"x","result":"1"}
{"action":"addquery","key":"y","value":"two","result":"https://example.com/a?x=1&y=two#top"}
{"action":"baseurl","result":"https://example.com"}
```

- `parse`：文本依次输出 `scheme: ...` / `netloc: ...` / `path: ...` / `query: ...` / `fragment: ...` 五行；
  空串或含换行、制表符、NUL 的 URL 退出 4（`url.invalid-url`）；
- `query`：查询串按 `application/x-www-form-urlencoded` 解析（`+` 为空格，`%XX` 按 UTF-8 解码），
  返回第一个同名参数的值；参数不存在时成功、文本输出 `参数不存在: KEY`、JSON `result:null`；
  百分号编码不完整 / 非十六进制 / 解码后非 UTF-8 退出 4（`url.invalid-encoding`）；
- `addquery`：保留原 URL 的 scheme/netloc/path/query/fragment 拼写，按原查询串追加编码后的
  `KEY=VALUE`（重复键追加）；键值编码为 unreserved 字符不转义、空格转 `+`、其他字节转大写 `%XX`；
- `baseurl`：要求 scheme 与 netloc 都存在，返回 `scheme://netloc`（scheme 小写，netloc 保留原大小写）；
  缺 scheme / netloc 分别退出 4（`url.missing-scheme` / `url.missing-netloc`）；
- `--json` 的 `data` 按动作包含 `action` 与上例字段；`parse` 不含 `result`，其余动作的结果在 `result`。

### `xml`

子命令：`pretty <FILE> [--indent N]` / `minify <FILE>` / `extract <FILE> <XPATH>` / `validate <FILE>`。
旧版别名 `xmltool` 仍可用；`FILE` 为 `-` 时读标准输入。

```json
{"action":"pretty","file":"data.xml","indent":2,"result":"<root>\n  <item>1</item>\n</root>"}
{"action":"minify","file":"data.xml","result":"<root><item>1</item></root>"}
{"action":"extract","file":"data.xml","xpath":".//item/@id","result":["a","b"]}
{"action":"validate","file":"data.xml","valid":true}
```

零新增依赖的严格 XML 子集解析器：支持 XML 声明 / 处理指令、注释、CDATA、跳过 DOCTYPE（不展开
自定义实体）、预定义实体与十进制 / 十六进制字符引用、元素 / 属性 / 文本与混合内容；标签按字面
前缀匹配，不做命名空间 URI 解析；重复属性、标签不匹配、未闭合、未知实体、多个根元素或根外非空白
文本均按语法错误处理，错误信息带行列号。

- `pretty`：默认 2 空格缩进，块级元素逐行缩进，文本叶子与混合内容保持内联；文本模式输出格式化后的
  XML，JSON 的 `data` 带 `indent` 与 `result`；
- `minify`：去掉纯空白文本节点并输出单行 XML；空元素输出 `<tag />`；
- `extract`：支持子元素 / 后代路径（`item`、`/root/item`、`.//item`、`//item`）、`*`、位置谓词
  `[N]` / `[last()]`、属性谓词 `[@attr]` / `[@attr='v']` 与 `/@attr` 属性提取；文本提取取元素的直接
  文本并 `trim`（无文本为空串）；属性不存在则跳过；无命中时文本输出 `无命中: XPATH`、JSON `result`
  为空数组且退出 0；
- `validate`：只校验良构性，成功时文本输出 `良构校验通过: FILE`、JSON 为 `valid:true`；
- `extract` 的 XPath 语法错误退出 4（`xml.invalid-xpath`）；XML 语法错误退出 4（`xml.invalid-syntax`）；
  文件读不到或标准输入读取失败退出 1。

### `regex`

子命令：`match` / `fullmatch` / `find` / `replace` / `split`。`TEXT` 省略或传 `-` 时读标准输入；
终端下没有输入退出 4。语法为 Rust `regex-lite` 子集：支持捕获组、命名组、字符类、内联标志与常用量词，
模式内不支持 lookaround 和反向引用（替换串的反向引用见下）。

全局标志（写在子命令前后均可，对全部子命令生效）：`--ignore-case` 忽略大小写；
`--multiline` 让 `^` / `$` 匹配每行首尾；`--dotall` 让 `.` 匹配换行符
（与内联 `(?i)` / `(?m)` / `(?s)` 等价）。

```json
{"action":"match","result":{"match":"user@example","start":0,"end":12,"groups":["user","example"]}}
```

- `match` 只从文本**开头**匹配，不是全文搜索；`groups` 按捕获组顺序，未参与匹配的组为空串；
  `start` / `end` 是字符偏移（不是字节偏移）；未匹配时 `result` 为 `null`；
- `fullmatch` 要求整段文本完整匹配，`action` 为 `"fullmatch"`，`result` 形状与 `match` 相同，
  未匹配时 `result` 为 `null`；
- `find` 返回所有非重叠匹配的完整文本；没有匹配时 `result` 为空数组；
- `replace` 替换所有匹配，替换串用 `$1` / `$name` 引用捕获组，也兼容旧版的 `\1` / `\g<name>`；
- `split` 返回分段数组，保留首尾空段；
- 非法正则退出 4，`error.code` 为 `regex.invalid-pattern`，并带 `hint`。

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
- 文件读不到退出 1，TOML 语法错误退出 4；
- 错误码：`toml.invalid-syntax`（语法错误）、`toml.invalid-key`（空键）、`toml.missing-key`（键不存在或中途不是表）。

### `yaml`

子命令：`get <FILE> <PATH>` / `keys <FILE>` / `to-json <FILE>` / `validate <FILE>`；
`FILE` 为 `-` 时读标准输入。

```json
{"action":"get","file":"deploy.yaml","key":"spec.replicas","value":3}
```

- 只解析单个 UTF-8 YAML 文档（剥离开头 BOM）；空文档解析为 `null`；
- `get` 按点路径进入映射，数字段在数组上作 0 起下标；映射键先按字符串精确匹配，
  再按标量键的字符串形式匹配；路径为空、含空段、下标越界或中途不是映射 / 数组退出 4；
- 映射的标量键（字符串 / 数字 / 布尔 / null）在 JSON 中转为字符串键；转换后冲突或键不是标量退出 4；
- 标签（`!Tag`）保留底层值，不在 JSON 中体现标签；非有限数字（`.nan` / `.inf`）无法表示为 JSON，退出 4；
- `keys` 按文档顺序返回顶层映射键；顶层为 `null` 时为空数组，顶层不是映射退出 4；
- `to-json` 文本模式输出缩进的 JSON；`get` 文本模式对标量输出原值，对数组 / 对象输出缩进 JSON；
- `validate` 只校验语法，成功时 `valid:true`；文件读不到退出 1，YAML 语法错误或多文档输入退出 4；
- 错误码：`yaml.invalid-syntax`（语法错误）、`yaml.invalid-key`（空路径 / 空段 / 非数组下标 / 键非标量）、`yaml.missing-key`（键不存在或中途不可索引）、`yaml.index-out-of-range`（数组下标越界）、`yaml.duplicate-key`（映射键转换后重复）、`yaml.not-mapping`（顶层不是映射）、`yaml.non-finite-number`（非有限数字无法转 JSON）、`yaml.unsupported-number`（不支持的 YAML 数字）。

### `env`

管理项目 `.env` 文件；`-f` / `--file` 是全局参数，缺省 `.env`，放在子命令前后都可以，不接受 `-`。
只写指定的 `.env`，不写 shell rc、`/etc/environment` 或 Windows 注册表。

子命令：`list [--show-values]` / `get <KEY>` / `set <KEY> <VALUE> [--stdin] [--dry-run]` /
`unset <KEY> [--dry-run]` / `export [--shell bash|powershell]` / `check [--template <PATH>]`。

dotenv 安全子集：空行、`#` 注释、可选 `export ` 前缀、`KEY=VALUE`、单双引号与基本转义
（双引号内 `\\` / `\"` / `\'` / `\t`）；`${VAR}` 与 `$(...)` 按字面读取与保存，不插值、不执行。
键名必须匹配 `[A-Za-z_][A-Za-z0-9_]*`，值不能包含换行、回车或 NUL；非法行 / 键 / 值退出 4，
非法行带行号。重复键读取时后出现者生效（`list` / `export` / `check` 按首次出现顺序）；
`set` 折叠为一行并保留首行 `export ` 前缀，`unset` 删除所有出现；写回按需加双引号，
保留原 BOM、CRLF / LF、注释、空行、键顺序与结尾换行；新文件 LF、无 BOM，Unix 新文件尽力设为 0600；
写盘走 `write_atomic` 并跟随符号链接写真实目标。

- `list`：文本每行一个键名，`--show-values` 输出 `KEY=value`；JSON 为 `action` / `file` / `exists` / `entries`，
  条目默认只有 `key`，`--show-values` 才多 `value`；文件不存在也算成功（`exists:false`、空数组）。
- `get`：文本输出裸值；JSON 为 `action` / `file` / `key` / `value`；文件或键不存在退出 3
  （`env.missing-file` / `env.missing-key`）。
- `set`：文本输出 `已设置 KEY` 且不回显值；JSON 为 `action` / `file` / `key` / `changed`
  （`--dry-run` 多 `dry_run:true`）；值未变化时 `changed:false` 且不写盘；父目录或文件不存在时创建；
  `--stdin` 原样读标准输入（不剥尾换行，`echo` 带来的换行按非法值退出 4）。
- `unset`：幂等；JSON 为 `action` / `file` / `key` / `removed`（`--dry-run` 多 `dry_run:true`）；
  文件不存在不创建文件并返回 `removed:false`。
- `export`：只读；缺省 shell 在 Windows 为 `powershell`、其他为 `bash`；输出 `export KEY='...'`
  或 `$env:KEY = '...'`（单引号分别转义为 `'\''` / `''`）；JSON 为 `action` / `file` / `shell` / `script`；
  文件不存在退出 3。
- `check`：只读；无模板只校验语法，JSON 为 `action` / `file` / `template`（`null`）/ `missing` / `extra`；
  有模板时按模板键集合比对，缺键退出 5、`error.kind="check_failed"`、`error.code="env.missing-keys"`，
  `error.details` 与成功 `data` 同形，`extra` 只报告不失败；模板不存在退出 3（`env.template-missing`）。
- `--dry-run` 只输出计划：不建文件、不建父目录、不改权限；`data` 带 `dry_run:true`。
- 错误码：`env.invalid-key` / `env.invalid-value` / `env.invalid-line` / `env.invalid-utf8`（退出 4）；
  `env.missing-file` / `env.missing-key` / `env.template-missing`（退出 3）；
  `env.write-failed` 在符号链接成环或无法解析时退出 3、其他写盘失败退出 1；
  `env.read-failed` 在读取遇到符号链接环时退出 3、其他读取失败退出 1；`env.missing-keys`（退出 5）。

### `ini`

子命令：`get <FILE> <SECTION> <KEY>` / `list <FILE>` / `keys <FILE> <SECTION>` /
`set <FILE> <SECTION> <KEY> <VALUE> [--dry-run]`。旧版别名 `inifile` 仍可用。
读子命令的 `FILE` 可为 `-` 读标准输入；`set` 的 `FILE` 必须落盘，且文件须已存在（不会自动创建）。

INI 严格子集：UTF-8（剥 BOM）；`[section]`、`key=value`（读取兼容 `key: value`）、空行与整行 `;` / `#` 注释；
不做 `%()` 插值、多行值、行尾注释或 `DEFAULT` 继承。段名与键名按原样精确匹配（区分大小写），
解析时裁剪首尾空白；重复键后者生效；重复段头、任何段之前的键值对、缺分隔符、空段名/键名与 NUL
均按非法行退出 4（`ini.invalid-line`，带行号）。值中的 `=` / `:` / `#` / `;` 按字面保留。

```json
{"action":"get","file":"app.ini","section":"server","key":"host","value":"example.com"}
{"action":"set","file":"app.ini","section":"server","key":"port","changed":true}
```

- `get`：文本输出裸值；JSON 为 `action` / `file` / `section` / `key` / `value`；
- `list`：文本每行一个段名；JSON 为 `action` / `file` / `sections`（按文件顺序）；
- `keys`：文本每行一个键名（按首次出现顺序，去重）；JSON 为 `action` / `file` / `section` / `keys`；
- `set`：文本不回显值；JSON 为 `action` / `file` / `section` / `key` / `changed`
  （`--dry-run` 多 `dry_run:true`）；值未变化且无重复键时 `changed:false` 且不改写原行；
  重复键折叠为一行；段内新键插在最后一个非注释键值行之后，段不存在时追加到文件末尾（必要时隔一个空行）；
  保留 BOM、CRLF / LF、注释、空行与既有键顺序；写盘走 `write_atomic` 并跟随符号链接；
- 段名/键名不能带首尾空白，段名不能含 `[` `]`，键名不能含 `=` `:` `[` `]` 或以 `;` / `#` 开头；
  值不能含换行、回车、NUL 或首尾空白（`ini.invalid-name` / `ini.invalid-value`）；非法 UTF-8 退出 4（`ini.invalid-utf8`）；
- 文件不存在（含 `get` / `list` / `keys` / `set`）退出 3（`ini.missing-file`）；段/键不存在退出 3
  （`ini.missing-section` / `ini.missing-key`）；
- `ini.read-failed` / `ini.write-failed` 在符号链接成环或无法解析时退出 3，其他读写失败退出 1。

### `path`

子命令：`show` / `rel` / `join` / `kind` / `norm` / `diff`。

```json
{"action":"show","input":".","absolute":"C:/Dev/fcmd","anchor":"C:/","parent":"C:/Dev","name":"fcmd","stem":"fcmd","suffix":null,"suffixes":[],"parts":["C:/","Dev","fcmd"]}
```

- 规范化只做词法处理：展开 `~`、转绝对路径、消掉 `.` / `..`，不解析符号链接；
- `kind` 只看字面写法，`~` 与相对路径都算相对路径；
- `rel` 要求目标在基准路径下，否则退出 4；同一路径返回 `.`；
- `diff` 按路径组件比较，输出 `common` / `only1` / `only2`；
- `join` 至少一个片段；后一个绝对路径会替换前面的结果；
- `show` 的 `suffix` 带点（如 `.gz`），`suffixes` 为多段扩展名数组；
- `--json` 的路径字段（含 `parts[]`、`anchor` 与 `input`）按机器路径约定用 `/`；文本模式仍按平台显示。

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

### `wc`

```json
{"items":[{"source":"-","lines":2,"words":3,"bytes":16}],"total":{"lines":2,"words":3,"bytes":16}}
```

- 默认三列（行 / 词 / 字节）；`--lines`、`--words`、`--bytes` 选中哪列就只输出哪列；
- 多个文件时文本模式追加一行 `total`；`--json` 始终带 `total`；
- 「词」按 ASCII 空白分隔，UTF-8 多字节字符不会被拆开；
- 文本输出与 `-` 输入的对齐方式：`<8 宽数字>  <source>`。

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

### `rand`

子命令：`password [--length N] [--no-symbols]` / `number <MIN> <MAX>` /
`string [--length N] [--chars CHARS]` / `bytes <LENGTH> [--encoding hex|base64]`。
旧版别名 `randtool` 仍可用；随机源为操作系统熵源（`getrandom`），各长度上限 1,000,000。

```json
{"action":"password","length":16,"symbols":true,"value":"..."}
{"action":"number","min":1,"max":100,"value":42}
```

- `password` 默认长度 16（4..=1,000,000），至少包含小写、大写、数字各一个；默认还包含符号
  `!@#$%^&*()-_=+[]{}<>?`，`--no-symbols` 不含符号；字符位置打乱；
- `number` 返回闭区间 `[MIN, MAX]` 内的均匀整数，支持完整 i64 范围；`MIN > MAX` 退出 4（`rand.invalid-range`）；
- `string` 默认长度 16（1..=1,000,000），`--chars` 为空时使用 ASCII 字母 + 数字，否则按给定字符集
  （支持 Unicode 字符）逐字符采样；`--chars` 非空时 JSON 带 `chars`；
- `bytes` 长度 1..=1,000,000，`--encoding` 默认 `hex`，可选 `base64`；
- 长度非法退出 4（`rand.invalid-length`），熵源失败退出 1（`rand.entropy-failed`）；
- 文本模式只输出值；`--json` 的 `data` 为 `action` 加对应输入字段与 `value`（`password` 带 `length` / `symbols`，
  `number` 带 `min` / `max`，`string` 带 `length` 与可选 `chars`，`bytes` 带 `length` / `encoding`）。

### `date`

子命令：`add DATE DAYS` / `workdays START END` / `diff DATE1 DATE2` / `compare DATE1 DATE2`。
日期必须是严格的 `YYYY-MM-DD`，范围 `0001-01-01..=9999-12-31`；不读系统时区，也不支持节假日表。

```json
{"action":"add","date":"2026-01-15","days":-7,"result":"2026-01-08"}
```

- `add` 可跨月、跨年，`DAYS` 可为负数；结果越界退出 4；
- `workdays` 是闭区间，只排除周六、周日；起止颠倒时自动交换，同日周末为 0；
- `diff` 返回 `date2 - date1` 的天数，可为负数；
- `compare` 返回 `before` / `equal` / `after`；
- 非法日期统一退出 4、`error.kind="data"`；文本模式只输出结果。

### `conv`

子命令：`length VALUE FROM TO` / `weight VALUE FROM TO` / `temp VALUE FROM TO` /
`datasize VALUE FROM TO [--base binary|decimal]`。

```json
{"action":"datasize","value":1.0,"from":"GB","to":"MB","base":"decimal","result":1000.0}
```

- 长度单位：`m` / `km` / `cm` / `mm` / `mile` / `ft` / `in` / `yd`；区分大小写；
- 重量单位：`g` / `kg` / `mg` / `t` / `lb` / `oz`；区分大小写；
- 温度单位：`C` / `F` / `K`，不区分大小写；低于 `-273.15°C` 的输入退出 4；
- 数据大小单位：`B` / `KB` / `MB` / `GB` / `TB` / `PB`，不区分大小写；`--base` 默认 `binary`（1024），
  `decimal` 使用 1000；
- 数值或换算结果不是有限数、单位未知时退出 4、`error.kind="data"`；
- 文本模式只输出结果，整数结果保留 `.0`（如 `1000.0`）；`--json` 的 `data` 含 `action` / `value` / `from` /
  `to` / `result`，`datasize` 另带 `base`。

### `color`

子命令：`hex2rgb <HEX>` / `rgb2hex <R> <G> <B>` / `rgb2hsl <R> <G> <B>` / `hsl2rgb <H> <S> <L>`。
旧版别名 `colortool` 仍可用。

```json
{"action":"hex2rgb","hex":"#ff8800","r":255,"g":136,"b":0}
{"action":"rgb2hsl","r":255,"g":136,"b":0,"h":32.0,"s":100.0,"l":50.0}
```

- HEX 接受 `#RRGGBB` 或 `RRGGBB`，不区分大小写，允许首尾空白；输出规范化小写 `#rrggbb`；
- RGB 分量为整数 0-255；HSL 的 h 为 0-360、s/l 为 0-100，必须为有限数；越界或格式非法退出 4
  （`color.invalid-hex` / `color.invalid-component`）；
- `rgb2hsl` 的 h/s/l 四舍五入到两位小数，灰阶色相为 0；`hsl2rgb` 各分量四舍五入到整数；
- 文本模式：`hex2rgb` / `hsl2rgb` / `rgb2hsl` 以空格分隔输出三个分量，`rgb2hex` 输出 `#rrggbb`；
- `--json` 的 `data` 为 `action` 加对应输入与输出具名字段（`r/g/b`、`h/s/l`、`hex`）。

### `case`

子命令：`snake TEXT` / `camel TEXT` / `pascal TEXT` / `kebab TEXT`。

```json
{"action":"snake","result":"http_server"}
```

- 非 ASCII 字母数字都是分隔符；在「小写/数字 → 大写」和「连续大写 → 大写+小写」处断词，
  因此 `HTTPServer` 转为 `http_server`；
- 空串返回空串；转换本身没有错误分支；
- 文本模式只输出结果；`--json` 的 `data` 为 `action` / `result`。

### `text`

子命令：`sort FILE [--reverse]` / `unique FILE` / `case FILE [--mode MODE]`。
`FILE` 为 `-` 时读标准输入；结果只写 stdout，不修改源文件。行分隔兼容 LF、CRLF、CR，
末尾换行不产生额外空行。

```json
{"action":"sort","source":"notes.txt","reverse":false,"result":"apple\nbanana\ncherry"}
```

- `sort` 按行做字典序排序，`--reverse` 逆序；`unique` 保留首次出现的顺序；
- `case` 的模式为 `upper` / `lower` / `title` / `capitalize` / `swapcase`，默认 `upper`；
- 文件不存在或不是 UTF-8 文本退出 4、`error.kind="data"`；其他读取错误退出 1；
- 文本模式只输出结果；`--json` 的 `data` 含 `action` / `source` / `result`，`sort` 另带 `reverse`，
  `case` 另带 `mode`；
- `count` 不在本工具重复实现，统计行/词/字节请用 `wc`。

### `math`

子命令：`eval EXPR` / `sqrt X` / `pow BASE EXP` / `factorial N`。

```json
{"action":"eval","expr":"1 + 2 * 3","result":7}
{"action":"factorial","value":5,"result":120}
```

- `eval` 只接受数字字面量、括号、`+ - * / // % **` 和一元正负号；`**` 右结合，`//` 与 `%`
  按 Python 的向下取整语义；不接受函数调用、变量、属性访问；
- `eval` 用 `f64` 计算，极大整数会损失精度；除数为 0、语法错误、结果非有限数退出 4；
- `sqrt` 要求非负数；`pow` 要求输入和结果都是有限数；
- `factorial` 只支持 `0..=20`，避免 `u64` 静默溢出；负数、非整数或超过 20 退出 4；
- 文本模式：`eval` 的整数结果不带 `.0`，`sqrt` / `pow` 保留 `.0`，`factorial` 输出整数；
- `--json` 的 `data` 为 `action` 加对应输入字段与 `result`。

### `ip`

子命令：`parse <IP>` / `subnet <IP> <PREFIX>` / `validate <IP>`；旧版别名 `iptool` 仍可用。

```json
{"action":"parse","ip":"192.168.1.10","version":4,"is_private":true,"is_loopback":false,"is_multicast":false,"is_link_local":false,"compressed":"192.168.1.10","exploded":"192.168.1.10"}
{"action":"subnet","ip":"192.168.1.10","prefix":24,"network":"192.168.1.0","netmask":"255.255.255.0","broadcast":"192.168.1.255","prefixlen":24,"num_addresses":"256","host_range":"192.168.1.1 - 192.168.1.254"}
{"action":"validate","ip":"2001:db8::1","valid":true}
```

- `parse` 用 `std::net` 解析 IPv4 / IPv6；`is_private` 对 IPv4 指 RFC 1918 私网，对 IPv6 指 ULA（`fc00::/7`），不含回环与链路本地；`compressed` / `exploded` 分别输出压缩表示与完整 8 组十六进制 IPv6（IPv4 两者相同）；
- `subnet` 按前缀长度归整网络地址（主机位清零）：`netmask` 为点分十进制 / IPv6 十六进制；IPv4 `broadcast` 为广播地址，IPv6 输出 `null`；`num_addresses` 为十进制字符串（IPv6 `/0` 为 2^128）；`host_range` 在 1 个地址时为单地址、2 个地址时为 `network - broadcast`，否则为去掉首尾后的 `first - last`（仅剩一个时输出单地址）；
- `validate` 只输出 `valid` 布尔值，非法地址仍退出 0；`parse` / `subnet` 的非法地址退出 4（`ip.invalid-ip`），前缀不是十进制整数或越界（IPv4 `0..=32` / IPv6 `0..=128`）退出 4（`ip.invalid-prefix`）；
- 文本模式：`parse` / `subnet` 逐行输出字段，`validate` 输出 `有效: IP` 或 `无效: IP`。
