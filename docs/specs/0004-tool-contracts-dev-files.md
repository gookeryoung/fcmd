# S0004 开发与文件工具契约

规格编号：S0004
来源代码：`crates/fcmd-cli/src/tools/hash.rs`、`crates/fcmd-cli/src/tools/json.rs`、`crates/fcmd-cli/src/tools/which.rs`、`crates/fcmd-cli/src/tools/search.rs`、`crates/fcmd-cli/src/tools/rename.rs`、`crates/fcmd-cli/src/tools/git.rs`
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

- 输入：一个 FILE，`-` 或省略时读 stdin；stdin 是终端且未给 FILE 时报数据错误（4）；
- JSON 不合法是数据错误（4），`error.message` 带行号与列号；
- 字段顺序不保证与输入一致（serde_json 默认按字典序输出）；
- 文本模式输出格式化结果；`--check` 在文本模式下只打一行成功标记；
- 错误码：`json.invalid-syntax`（JSON 不合法）、`json.no-input`（终端下未给输入）、`json.read-failed`（读取失败）、`json.write-failed`（写 stdout 失败）。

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
`case <lower|upper|title> <FILE...>`。`replace` 使用与 `regex` 相同的 `regex-lite` 子集；
只改文件名主干，保留最后一个扩展名；默认执行，`--dry-run` 只打印计划。
`--preview` 是 `--dry-run` 的兼容别名，两者等价、同时给不报错（开关口径见
[S0001](0001-cli-contract.md) 的「变更类工具开关」）。

```json
{"action":"replace","preview":false,"changes":[{"from":"a.txt","to":"b.txt","status":"renamed","detail":null}],"renamed":1,"skipped":0,"missing":0,"failed":0}
```

- 目标已存在且不是同一个文件时跳过，不覆盖；`status` 取 `renamed` / `preview` / `skipped` /
  `missing` / `failed`；`--dry-run` 下 `preview=true`、`changes[].status="preview"`、文件不动；
- 替换串同样兼容 `$1` / `$name` 与旧版 `\1` / `\g<name>`；
- 实际执行采用两阶段改名：先把源文件移到同目录临时名，再落到目标名；失败时尽力回滚；
- 新名称为空、为 `.` / `..` 或包含 `/`、`\` 时跳过；重复文件、非普通文件跳过；
- `insert` 的 `--position` 负数从末尾计算，超出范围自动截断；
- `case` 的 `title` 以非字母字符为词边界（接近 Python `str.title()`）；
- 单文件改名失败或跳过不改变整体退出码，数量在 `failed` / `skipped` / `missing` 中报告；
- 替换正则非法退出 4。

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
{"ok":true,"tool":"git","version":"0.4.2","data":{"action":"commit","root":"F:/Dev/fcmd","branch":"main","message":"chore: update","steps":[{"name":"add","status":"ok","detail":"已暂存 2 个文件"},{"name":"commit","status":"ok","detail":"[main abc1234] chore: update"}],"summary":{"ok":2,"skipped":0,"failed":0}}}
```

- `--root` 默认 `.`，是全局参数，放在子命令前后都行；工具名也可写 `gitt` / `gittool`；
- `init` / `commit` 都先 `git add .`，默认排除办公文档临时产物（`~$*`、`.~lock.*#`、`*.tmp`），排除不等于删除；暂存区没有内容时提交标 `skipped`、退出 0；
- `commit` / `clean` / `push` / `pull` 要求当前目录已在仓库内（子目录也算），否则退出 3、`error.kind="precondition"`；
- `clean` 默认执行 `git clean -xfd` 并保留 `.vscode` / `.idea` / `.editorconfig` / `.trae` / `.qoder` / `.venv` / `.ruff_cache` / `.tox` / `node_modules`，以及 fcmd 自己的扩展 `_fcmd*.pyd` / `_fcmd*.so` / `_fcmd*.dylib`（editable 安装时它就是正在运行的模块，被映射的 PE 删不掉，会让整条命令以 1 退出）与正在执行的二进制自身（`current_exe` 落在仓库内时，按其相对仓库根的路径再加一条 `-e`；不在仓库内则不加）；`--all` 连这些一起清。清理后的 `git status --porcelain` 进 `changes[]`；
- `clean --dry-run` 用 `git clean -ndx` 预览，排除列表与执行路径同源（`--all` 时不加排除），不删任何文件；`data.dry_run=true` 只在预览时出现，`data.removed` 是本次删除（预览时为将删除）的路径数，`steps[0].detail` 说「将删除 N 个未跟踪路径」，`changes[]` 仍是当前 `git status --porcelain`（不预演删除后的状态）；
- `subrepos` 跳过以 `.` 开头的目录与已是仓库的子目录；某个子目录失败不中断其余目录，成功的照常打印，整体退出 1、`error.kind="failure"`，`error.details[]` 每项 `{"path","status","detail"}`；
- `push` / `pull` 失败（没有远端、没有 upstream、网络或凭据问题）退出 1，`error.message` 带 git 的最后一行；分支取自 `symbolic-ref --short HEAD`，detached 时 `branch` 缺省；
- `summary` 与 `steps`（`subrepos` 时为 `repos`）逐项对得上；`skipped` 表示已在仓库、没有可提交内容或没有可初始化的子目录；
- `--root` 不存在或提交信息为空白退出 4；找不到 `git` 可执行文件退出 3。
