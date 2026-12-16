# S0004 开发与文件工具契约

规格编号：S0004
来源代码：`crates/fcmd-cli/src/tools/file/hash.rs`、`crates/fcmd-cli/src/tools/file/filetime.rs`、`crates/fcmd-cli/src/tools/data/json.rs`、`crates/fcmd-cli/src/tools/file/which.rs`、`crates/fcmd-cli/src/tools/file/search.rs`、`crates/fcmd-cli/src/tools/file/rename/mod.rs`、`crates/fcmd-cli/src/tools/repo/git.rs`
最后核对：2026-12-16
相关 ADR：[ADR 0012](../adr/0012-cli-output-contract.md)、[ADR 0014](../adr/0014-binary-installer-feature-switches-and-sdk.md)、[ADR 0027](../adr/0027-portable-machine-output.md)、[ADR 0028](../adr/0028-error-self-correction.md)
相关约束：H5、H6、H7

> 本规格是 [S0001](0001-cli-contract.md) 的工具级 `data` 契约拆分。
> 命令树、全局开关、退出码与 JSON 信封以 S0001 为准，本文件不重复定义。
> JSON 中语义为路径的字段与输出编码按 S0001「路径字段与编码」执行（`/` 分隔、相对路径去前导 `./`）；文本模式保持平台显示。

### `hash`

```json
{"algorithm":"sha256","items":[{"source":"README.md","digest":"465a…c53d"}]}
```

- `algorithm`：`sha256` 或 `sha512`；
- `source`：文件路径，标准输入为 `-`；
- 文本模式输出与 `sha256sum` 对齐：`<digest>  <source>`。

### `json`

格式化（默认）或压缩（`--compact`）时，`data` 带解析后的文档：

```json
{"source":"a.json","value":{"a":1}}
```

只校验（`--check`）时只报结论，不回传文档：

```json
{"source":"a.json","valid":true}
```

按点路径查询（`--get PATH`）时回传命中值：

```json
{"action":"get","source":"a.json","path":"data.items.0","value":{"name":"a"}}
```

- 输入：一个 FILE，`-` 或省略时读 stdin；stdin 是终端且未给 FILE 时报数据错误（4）；
- JSON 不合法是数据错误（4），`error.message` 带行号与列号；
- 字段顺序不保证与输入一致（serde_json 默认按字典序输出）；
- 文本模式输出格式化结果；`--check` 在文本模式下只打一行成功标记；`--indent N` 控制缩进空格数（`0..=16`，默认 2），与 `--compact` 互斥；
- `--get` 按点路径进入对象 / 数组（数组段必须是非负整数下标）；文本模式标量输出裸值（字符串不带引号，`null` / 布尔 / 数字原样），数组 / 对象输出缩进 JSON（与 `--compact` 同用时压成一行）；路径为空、空段或数组下标非法退出 4（`json.invalid-path`），键不存在、下标越界或中途不是对象 / 数组退出 4（`json.missing-path`）；`--get` 与 `--check` 互斥；
- 错误码：`json.invalid-syntax`（JSON 不合法）、`json.no-input`（终端下未给输入）、`json.invalid-path`（点路径非法）、`json.missing-path`（路径不存在）、`json.read-failed`（读取失败）、`json.write-failed`（写 stdout 失败）。

### `filetime`

子命令：`get <PATH>...` / `set <PATH> --mtime <TIME> [--atime <TIME>] [--dry-run]`。`set` 默认执行，`--dry-run` 只打印计划；`--atime` 省略时与 `--mtime` 相同。

```json
{"action":"get","files":[{"path":"README.md","modified":{"iso":"2026-01-02T03:04:05Z","unix":1767323045},"accessed":{"iso":"2026-01-02T03:04:05Z","unix":1767323045},"created":{"iso":"2026-01-01T00:00:00Z","unix":1767225600}}]}
{"action":"set","path":"README.md","dry_run":true,"mtime":{"iso":"2025-01-02T03:04:05Z","unix":1735787045},"atime":{"iso":"2025-01-02T03:04:05Z","unix":1735787045}}
```

- 时间统一按 UTC ISO 8601（秒级）与 Unix 秒输出；不读取系统时区，平台取不到创建时间时 `created` 输出 `null`；
- `--mtime` / `--atime` 接受 ISO 8601（`YYYY-MM-DD` 或 `YYYY-MM-DD[T ]HH:MM:SS`，可带小数秒并截断、可带 `Z` 或无时区的 UTC，以及 `±HH:MM` / `±HHMM` 偏移）与 `@Unix` 整数秒；
- `get` 只接受已存在的普通文件；文本模式每个文件打印路径与 `modified` / `accessed` / `created` 三行及 Unix 秒；`--json` 的路径按 S0001 机器路径约定；
- `set` 成功时文本模式重新读取并打印文件时间；`--dry-run` 文本输出 `将设置 ...`，JSON 仍给出目标 `mtime` / `atime` 且 `dry_run:true`，不写文件；
- 路径不存在、不是普通文件或时间格式非法退出 4（`filetime.path-not-found` / `filetime.not-a-file` / `filetime.invalid-time`）；读取 / 写入 IO 失败退出 1（`filetime.read-failed` / `filetime.write-failed`）。

### `which`

```json
{"commands":[{"name":"git","path":"C:/Program Files/Git/cmd/git.EXE"}],"missing":[]}
```

- 命令带路径分隔符时直接检查该路径；否则按 `PATH` 查找；
- Windows 无扩展名时按 `PATHEXT` 依次尝试；
- `missing` 非空仍返回 0，便于一次查询多个命令；找不到不是运行失败；
- 文本模式逐行输出 `<name> -> <path>` 或 `<name> -> 未找到`。

### `search`

子命令：`name <PATH> <GLOB>` / `content <PATH> <REGEX>`；`PATH` 可以是目录或单个文件，必须存在，否则退出 4。

```json
{"action":"name","matches":["src/a.py"],"total":1,"returned":1,"truncated":false}
```

- `name` 按文件名做 fnmatch：`*` / `?` / `[abc]` / `[!abc]`；默认 Windows 不区分大小写、
  其他平台区分，`--case-sensitive` 可强制区分；`--include-dirs` 同时返回目录；
- `content` 逐行匹配内容正则（与 `regex` 工具相同的 `regex-lite` 子集），`--ignore-case` 同时让正则与
  glob 过滤忽略大小写；`--extension .py` 与 `--extension py` 等价；
- `content` 过滤：`--glob <GLOB>` 只搜索文件名匹配的文件（含 `/` 时按相对路径匹配）；`--exclude <GLOB>`
  可重复，匹配文件名、任一路径分量或相对路径的条目跳过；`--files-only` 每个命中文件只输出一条路径；
  `-C N` / `--context N` 给每处命中带前后各 N 行，JSON 的命中对象多出 `before` / `after` 数组，
  文本模式上下文行写作 `<path>-<line>-<text>`；`--files-only` 与 `-C` 互斥（用法错误退出 2）；
- `content --json` 的 `data.scanned` 是成功读取并搜索的文件数，`data.skipped` 是因二进制、非 UTF-8
  文本或读取失败跳过的文件数；`--files-only` 时 `matches` 是路径字符串数组并带 `"files_only":true`；
- 二进制文件（前 8192 字节含 NUL）与非 UTF-8 文件整体跳过，不做有损替换，每个文件最多读 100000 行；
- 默认跳过 `.git`、`__pycache__`、`.venv`、`.idea`、`.vscode`、`node_modules`、`dist`、
  `build`、`.pytest_cache`、`.tox`、`.mypy_cache`、`.ruff_cache`、`.pyrefly_cache` 与 `*.egg-info`；
- 不递归进入符号链接目录；JSON 里的路径统一用正斜杠，相对路径去掉前导 `./`（S0001 机器路径约定）；
- `--limit N` 限制返回条数（0 不限），`--count` 只输出总数且不受 limit 影响；
- 文本模式逐行输出路径，或在 content 下输出 `<path>:<line>:<text>`；截断时追加总数提示；
- 路径不存在退出 4，内容正则错误退出 4；
- 错误码：`search.invalid-regex`（内容正则非法）、`search.path-not-found`（搜索路径不存在）、`search.not-file-or-directory`（搜索路径既非文件也非目录）。

### `rename`

子命令：`replace <PATTERN> <REPLACEMENT> <FILE...>` / `insert <TEXT> <FILE...> [--position N]` /
`case <keep|lower|upper|title|sentence> <FILE...>` / `reorder <PATTERN> <TEMPLATE> <FILE...> [--occurrence N] [--ignore-case]` /
`move <PATTERN> <FILE...> [--anchor start|end|before|after|index] [--anchor-text TEXT] [--position N] [--occurrence N] [--ignore-case]` /
`sequence <FILE...> [--anchor start|end] [--text TEXT] [--start N] [--step N] [--digits 1..32]` /
`rules <FILE...> --rules <JSON|@FILE>`。

所有子命令默认执行，`--dry-run` 只打印计划；`--preview` 是 `--dry-run` 的兼容别名，两者等价、同时给不报错（开关口径见 [S0001](0001-cli-contract.md) 的「变更类工具开关」）。除 `rules` 可用 `field=ext` 改写扩展名外，其余子命令只改文件名主干，保留最后一个扩展名。正则使用与 `regex` 相同的 `regex-lite` 子集；`--ignore-case` 为 ASCII 忽略大小写。

```json
{"action":"replace","preview":false,"changes":[{"from":"a.txt","to":"b.txt","status":"renamed","detail":null}],"renamed":1,"skipped":0,"missing":0,"failed":0}
```

- `action` 取 `replace` / `insert` / `case` / `reorder` / `move` / `sequence` / `rules`；`status` 取 `renamed` / `preview` / `skipped` / `missing` / `failed`；`--dry-run` 下 `preview=true`、可执行项的 `changes[].status="preview"`、文件不动；
- 收集候选后做两阶段冲突检测：先按目标路径去重（后者 `skipped` /「目标名称重复」），再反复检查目标占用——只有本批中仍处于可执行状态的源文件才能被其他项当作目标复用；目标被未改名或已跳过的源、其他已存在路径（含符号链接）占用时标记 `skipped` /「目标已存在」，依赖它的项下一轮也跳过；同路径仅大小写变化不算冲突；
- 实际执行采用两阶段改名：先把所有可执行源文件移到同目录临时名，再落到目标名；交换、循环改名与仅大小写改名均可执行；任一步失败会尽力回滚并把已处理项记为 `skipped`；
- `replace` 替换串兼容 `$1` / `$name` 与旧版 `\1` / `\g<name>`；`insert` 的 `--position` 负数从末尾计算，超出范围自动截断；`case` 的 `title` 以非字母字符为词边界（接近 Python `str.title()`），`sentence` 只把首字符转大写、其余保持原样，`keep` 不改动；
- `reorder` 先正则匹配，再把匹配片段按 `TEMPLATE` 重写：`{0}` 是整个匹配，`{1}`… 是编号捕获组，`{name}` 是命名捕获组，`{{` / `}}` 输出字面花括号；未匹配原样保留；模板语法错误或引用不存在的捕获组退出 4；
- `move` 把匹配文本从原位置移除后整体插入锚点（在移除后的剩余主干里定位锚点）；`--anchor` 默认 `start`，`before` / `after` 必须配合 `--anchor-text`，否则退出 4；某文件找不到锚点文本时该文件 `skipped` 并在 `detail` 说明；`--occurrence` 为 1 起的匹配序号，0 表示全部（`reorder` 同义）；`--anchor index` 的 `--position` 负数从末尾计算、超出范围截断；
- `sequence` 先按文件名（小写比较、稳定排序）排列，跳过不存在与非普通文件后从 1 编号（`--start` / `--step` / `--digits` 默认 1 / 1 / 3）；`--anchor start`（默认）生成 `<编号><text><主干>`，`--anchor end` 生成 `<主干><text><编号>`；`--text` 默认空串；
- `rules` 支持内联 JSON 数组或 `{"rules":[...]}`，也可传 `@规则文件.json`；每条规则字段与旧版 `renamer` 对齐：`kind`（`replace` / `reorder` / `move` / `insert` / `case` / `sequence`）、`pattern`、`replacement`、`field`（`stem` 默认 / `ext`）、`ignore_case`、`occurrence`、`anchor`、`anchor_text`、`position`、`mode`（`keep` / `lower` / `upper` / `title` / `sentence`）、`text`、`start`、`step`、`digits`；未知字段、类型不符或规则校验失败退出 4（`rename.invalid-rules`）；
- `rules` 的最终名称去掉首尾空白后不得为空、`.`、`..`、含 `/` 或 `\`、含 `< > : " | ? *` 或控制字符、超过 255 字符，否则该文件 `skipped` 并在 `detail` 说明；规则运行期错误（如找不到锚点文本）同样只跳过该文件；`sequence` 的批内序号按排序后的有效文件计算；
- 新名称为空、为 `.` / `..` 或包含 `/`、`\` 时跳过；重复文件、非普通文件跳过；缺失文件记 `missing`；
- 单文件改名失败或跳过不改变整体退出码，数量在 `failed` / `skipped` / `missing` 中报告；正则非法退出 4（`rename.invalid-regex`），重排模板非法退出 4（`rename.invalid-template`），锚点参数缺失退出 4（`rename.invalid-anchor`）。

### `git`

`git` 管仓库日常：初始化、暂存提交、子目录批量初始化、清理与推拉。默认只操作 `--root` 指定的目录（默认当前目录），不联网；`push` 对每个已配置远端执行 `git push <remote> HEAD --tags`，`pull` 直接执行 `git pull`；网络与凭据都由 git 自己处理。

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
| `push` | `p` | 向所有远端推送当前分支与全部 tags |
| `pull` | `pl` | 拉取当前分支 |

```json
{"ok":true,"tool":"git","version":"0.4.2","data":{"action":"commit","root":"F:/Dev/fcmd","branch":"main","message":"chore: update","steps":[{"name":"add","status":"ok","detail":"已暂存 2 个文件"},{"name":"commit","status":"ok","detail":"[main abc1234] chore: update"}],"summary":{"ok":2,"skipped":0,"failed":0}}}
```

- `--root` 默认 `.`，是全局参数，放在子命令前后都行；工具名也可写 `gitt` / `gittool`；
- `init` / `commit` 都先 `git add .`，默认排除办公文档临时产物（`~$*`、`.~lock.*#`、`*.tmp`），排除不等于删除；暂存区没有内容时提交标 `skipped`、退出 0；
- `commit` / `clean` / `push` / `pull` 要求当前目录已在仓库内（子目录也算），否则退出 3、`error.kind="precondition"`；
- `clean` 默认执行 `git clean -xfd` 并保留 `.vscode` / `.idea` / `.editorconfig` / `.trae` / `.qoder` / `.venv` / `.ruff_cache` / `.tox` / `node_modules`，以及 fcmd 自己的扩展 `_fcmd*.pyd` / `_fcmd*.so` / `_fcmd*.dylib`（editable 安装时它就是正在运行的模块，被映射的 PE 删不掉，会让整条命令以 1 退出）与正在执行的二进制自身（`current_exe` 落在仓库内时，按其相对仓库根的路径再加一条 `-e`；不在仓库内则不加）；`--all` 连这些一起清。清理后的 `git status --porcelain` 进 `changes[]`；
- `clean --dry-run` 用 `git clean -ndx` 预览，排除列表与执行路径同源（`--all` 时不加排除），不删任何文件；`data.dry_run=true` 只在预览时出现，`data.removed` 是本次删除（预览时为将删除）的路径数，`steps[0].detail` 说「将删除 N 个未跟踪路径」，`changes[]` 仍是当前 `git status --porcelain`（不预演删除后的状态）；
- `subrepos` 跳过以 `.` 开头的目录与已是仓库的子目录；某个子目录失败不中断其余目录，成功的照常打印，整体退出 1、`error.kind="failure"`，`error.details[]` 每项 `{"path","status","detail"}`；
- `push` 遍历 `git remote` 列出的全部远端（按名字排序），逐个执行 `git push <remote> HEAD --tags`：当前分支按同名推到远端（不要求先配 upstream 或 `push.default`），并推送全部本地 tags；每个远端对应一条 `steps[]`，`name` 为 `push <remote>`、`status` 为 `ok` / `failed`；某个远端失败不拦其余远端，`summary.failed > 0` 时整体退出 1、`error.kind="failure"`，`error.message` 逐条带失败远端与 git 的 `fatal:` / `error:` 行；没有配置任何远端也退出 1；
- `pull` 直接执行 `git pull`，失败（没有远端、没有 upstream、网络或凭据问题）退出 1，`error.message` 带 git 的 `fatal:` / `error:` 行；分支取自 `symbolic-ref --short HEAD`，detached 时 `branch` 缺省；
- `summary` 与 `steps`（`subrepos` 时为 `repos`）逐项对得上；`skipped` 表示已在仓库、没有可提交内容或没有可初始化的子目录；
- `--root` 不存在或提交信息为空白退出 4；找不到 `git` 可执行文件退出 3。
