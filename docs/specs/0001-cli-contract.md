# S0001 CLI 契约

规格编号：S0001
来源代码：`crates/fcmd-cli/src/lib.rs`、`crates/fcmd-cli/src/tools/repo/adr/mod.rs`、`crates/fcmd-cli/src/tools/repo/check/mod.rs`、`crates/fcmd-cli/src/tools/repo/bump.rs`、`crates/fcmd-cli/src/tools/repo/release/mod.rs`、`crates/fcmd-cli/src/tools/repo/git.rs`、`crates/fcmd-cli/src/tools/repo/toolchain/mod.rs`、`crates/fcmd-core/src/output.rs`、`crates/fcmd-core/src/error.rs`
最后核对：2026-12-17
相关 ADR：[ADR 0001](../adr/0001-toolkit-architecture-and-distribution.md) D1 / D5、[ADR 0004](../adr/0004-config-file-toml-schema.md)、[ADR 0005](../adr/0005-shell-completions-runtime-generation.md)、[ADR 0012](../adr/0012-cli-output-contract.md)、[ADR 0015](../adr/0015-adr-command-and-check.md)、[ADR 0016](../adr/0016-release-command.md)、[ADR 0017](../adr/0017-command-categories.md)、[ADR 0019](../adr/0019-dry-run-apply-convention.md)、[ADR 0018](../adr/0018-check-failed-exit-code.md)、[ADR 0020](../adr/0020-check-command.md)、[ADR 0027](../adr/0027-portable-machine-output.md)、[ADR 0028](../adr/0028-error-self-correction.md)、[ADR 0030](../adr/0030-env-tool-and-wsl-config-writes.md)、[ADR 0031](../adr/0031-user-command-library.md)、[ADR 0032](../adr/0032-multi-step-commands.md)、[ADR 0033](../adr/0033-orchestration-data-conditions-retries-exec.md)、[ADR 0035](../adr/0035-taskk-process-tool-and-system-category.md)、[ADR 0036](../adr/0036-external-command-output-decoding.md)、[ADR 0037](../adr/0037-release-end-to-end-gates.md)、[ADR 0038](../adr/0038-release-installer-assets-and-wslman.md)、[ADR 0039](../adr/0039-configurable-repo-profiles.md)
相关约束：H1、H5、H6、H7

> 这份规格描述**用户能观察到的形状**：有哪些命令、退出码是什么、`--json` 长什么样。
> 改这里等于改对外契约，必须同轮改测试与 ADR 落地状态。

## 命令树

```text
fcmd [全局开关] <工具> [工具参数]
```

| 工具 | 分类 | 作用 | 状态 |
| --- | --- | --- | --- |
| `adr` | 仓库 | ADR 一览、落地校验与起草（`docs/adr`） | P1 |
| `check` | 仓库 | 仓库治理门禁：文档 / 硬约束台账 / 版本单源 / ADR 落地表 / 文档命令引用 | P1 |
| `bump` | 仓库 | 只同步版本落点：workspace 版本与 `Cargo.lock`（默认 patch+1） | P1 |
| `git` | 仓库 | 仓库初始化、暂存提交、子目录批量初始化、清理与推拉 | P1 |
| `release` | 仓库 | 预演 / 端到端发版：版本、说明、门禁、提交、推分支等 CNB 门禁、tag、流水线、PyPI / 安装包附件幂等上传；画像可由 `$FCMD_HOME/profiles/<id>.toml` 配置 | P1 |
| `toolchain` | 仓库 | 外部工具链体检：内置或 `$FCMD_HOME/profiles/<id>.toml` 画像（`--profile ID`）、`toolchain.toml` 清单，逐项校验命令与版本 | P1 |
| `diff` | 文件 | 文本文件 unified diff 与目录差异比较 | P1 |
| `filetime` | 文件 | 读取与设置文件时间戳（modified / accessed / created，`--dry-run` 预演） | P1 |
| `hash` | 文件 | 文件 / 标准输入的 SHA-256 / SHA-512 | P0 |
| `path` | 文件 | 路径拼接、规范化、相对化、拆分与差异比较 | P1 |
| `rename` | 文件 | 批量重命名文件名主干：替换、重排、搬移、插入、大小写、计数器与 JSON 规则流水线 | P1 |
| `search` | 文件 | 按文件名或内容递归搜索目录 | P1 |
| `which` | 文件 | 跨平台查找可执行命令路径 | P1 |
| `code` | 数据 | Base64 / Hex / URL / HTML / ROT13 编解码 | P1 |
| `csv` | 数据 | CSV 预览、JSON 双向转换、列筛选与多文件合并 | P1 |
| `env` | 数据 | 项目 `.env` 环境变量：列出 / 读取 / 设置 / 删除 / 导出当前会话 / 模板校验 | P1 |
| `id` | 数据 | UUID v1/v4、UTC 时间戳与随机字母数字串 | P1 |
| `ini` | 数据 | INI 取值、段 / 键列表与设置（保留注释与格式） | P1 |
| `ip` | 数据 | IP 地址解析、子网计算与格式校验（对标旧版 `iptool`） | P1 |
| `json` | 数据 | 校验、格式化、压缩与点路径查询 JSON（`--get` / `--indent`） | P0 |
| `rand` | 数据 | 强密码、随机整数、自定义字符集字符串与随机字节 | P1 |
| `toml` | 数据 | TOML 取值、顶层键、JSON 格式化与语法校验 | P1 |
| `url` | 数据 | URL 拆分、查询参数读写与基础 URL 提取 | P1 |
| `xml` | 数据 | XML 格式化、压缩、XPath 子集提取与良构校验 | P1 |
| `yaml` | 数据 | YAML 取值、顶层键、JSON 转换与语法校验 | P1 |
| `color` | 计算 | HEX / RGB / HSL 颜色换算 | P1 |
| `conv` | 计算 | 长度、重量、温度与数据大小换算 | P1 |
| `date` | 计算 | ISO 日期加减、工作日、差值与比较 | P1 |
| `math` | 计算 | 安全表达式求值、平方根、幂与阶乘 | P1 |
| `stat` | 计算 | 均值、中位数、百分位、样本方差与标准差 | P1 |
| `time` | 计算 | 当前时间、解析、Unix 时间戳、时区转换与系统时区（默认 +08:00，对标旧版 `timetool`） | P1 |
| `ascii` | 文本 | 字符与 Unicode 码点互查、码点表（对标旧版 `asciitool`） | P1 |
| `case` | 文本 | 命名风格转换：snake / camel / pascal / kebab | P1 |
| `pad` | 文本 | 文本左 / 右 / 居中 / 两端对齐（对标旧版 `padtool`） | P1 |
| `regex` | 文本 | 正则匹配、查找、替换与分割 | P1 |
| `text` | 文本 | 文本文件行排序、去重与大小写转换 | P1 |
| `wc` | 文本 | 行数、词数、字节数 | P0 |
| `taskk` | 系统 | 按命令名模式（前缀 / 通配）、监听端口或 PID 终止进程（`--dry-run` 预演） | P1 |
| `sysinfo` | 系统 | 收集并打印系统信息：操作系统、CPU、内存、交换区、磁盘、开机时间与工作目录（对标旧版 `sysinfo`） | P1 |
| `cmd` | 内置 | 持久化用户命令库：`$FCMD_HOME/commands.yaml` 与 `commands/` 的 path / list / show / validate / run（进程内转派；`exec`/数据传递/条件/重试） | P1 |
| `completions` | 内置 | 生成 shell 补全脚本 | P1 |
| `config` | 内置 | 读写 `$FCMD_HOME/config.toml`；`config profile list/show/init` 管理 `$FCMD_HOME/profiles/` 画像 | P1 |
| `doctor` | 内置 | 环境自检：运行形态、平台、数据目录、配置、仓库画像、解释器 | P0 |
| `info` | 内置 | 全部工具及一句话说明，可按分类筛选（由 clap 树生成） | P0 |
| `tools` | 内置 | 工具名称索引：一个分类一行，可按分类筛选（说明见 `info`） | P0 |
| `schema` | 内置 | 机器可读的工具 schema：参数、默认值、可选值与子命令 | P1 |

`fcmd` 不带子命令时把**名称索引**打印到 **stderr** 并退出 2；`fcmd tools [--category <id>]` 把同一份索引打印到 stdout；
`fcmd info [分类]` 打印带一句话说明的清单（`--json` 时为扁平数组）。名称索引每行一个分类，
名字之间两空格，超过终端宽度（`COLUMNS`，缺省 80）时缩进到名字列续行；分类标签带英文 id
（`仓库[repo]`），`fcmd info <分类>` 与 `fcmd tools --category <id>` 收的都是方括号里的 id，
非法 id 由 clap 报用法错误（退出 2）。点名空分类时文本模式留一行「（该分类暂无工具）」，
`--json` 给空数组。`fcmd schema [工具]` 从同一棵 clap 命令树导出机器可读 schema
（见 S0005），未知工具退出 4、`error.kind="data"`；`schema` 与 `info`、`tools` 一样始终编译。

> 上表是**默认构建**（wheel 与 `cargo build`）的命令集。独立二进制可以用 Cargo feature 裁剪工具（[ADR 0014](../adr/0014-binary-installer-feature-switches-and-sdk.md)）：
> 被裁掉的命令不会出现在 `--help`、`fcmd tools`、`fcmd info` 与 `fcmd schema` 里，`tools`、`info`、`schema` 本身始终存在；
> wheel 始终全量，`uvx fcmd` 的行为不随构建变化。

## 命令分类与颜色

- 分类 id 稳定：`repo` / `file` / `data` / `calc` / `text` / `system` / `image` / `builtin`
  （另有 `other` 只作漏登记兜底，正常构建里不出现）；中文标题只用于人读展示。
- 展示顺序固定：仓库 → 文件 → 数据 → 计算 → 文本 → 系统 → 图像 → 其他 → 内置（内置是元命令，垫底）；
  空分类不渲染，组内按名称排序。
- 颜色只出现在人读文本；`--json` 的任何字节都不含 ANSI。
- 只用基础 ANSI 16 色（仓库绿、文件蓝、数据黄、计算品红、文本青、系统亮青、图像亮品红、内置亮黑），
  颜色跟随终端主题，不用 256 色或 truecolor。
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

## 写盘与外部命令

- 配置、环境变量、INI、CSV、ADR 与 release 状态文件的整文件改写走同目录临时文件 + 同步落盘 + 原子替换；
  失败时清理临时文件，保留目标原有权限、BOM 与换行风格（Windows 目标为目录时直接失败）。
- 整文件写在替换前解析目标路径上的符号链接（最多 8 层）：在真实目标同目录建临时文件并替换，
  保留链接本身；链接成环或无法解析退出 3。`config`、`env` 与 `ini` 共用 `fcmd_core::textfile` 的
  BOM / 换行探测与逐行拼接，`env` 写前重新解析整份文件、坏行不落盘；Unix 上新 `.env` 尽力设为 0600。
- WSL / DrvFs 边界：`FCMD_HOME` 只认环境变量（缺省 `~/.fcmd`），不自动探测 WSL，
  不翻译 `/mnt/<盘>` 与 `C:\` 路径；权限复制与 `0600` 在 DrvFs 上尽力而为，不提供跨系统文件锁。
- CLI 调用的外部命令（git、curl、tar、构建工具等）统一经 `fcmd_core::process`：
  stdin 固定关闭，默认 300 秒超时，超时即终止并返回可读的失败说明，不等待交互输入。
- 外部命令的 stdout / stderr 文本统一按平台感知规则解码（ADR 0036）：合法 UTF-8 原样保留；
  带 UTF-16 BOM 的按 UTF-16 解码；Windows 上其余非 UTF-8 字节按系统 OEM 代码页解码
  （中文 Windows 为 CP936 / GBK，另含常见单字节 DOS OEM 页），不再按 UTF-8 有损替换成 U+FFFD 乱码；
  其他平台或未知代码页退回 UTF-8 有损解码。该规则覆盖错误摘要、`taskk` / `git` / `release` /
  `toolchain` 等命令结果与 `cmd exec` 的步骤记录（`stdout` / `stderr`）；文件读取工具与
  `cmd` 占位符 / 条件的严格 UTF-8 校验不在此列。
- `cmd` 只读、不写命令库，不启动 shell；`cmd run` 的内置 `fcmd` 步骤进程内转派，`exec` 步骤按显式 argv 直接启动外部程序（不经 shell，可限时/重试；步骤间可传 `exec` 输出并条件执行，契约见 S0005）；`path`/`list`/`show`/`validate`/`--dry-run` 永不执行外部程序。

## 变更类工具开关

会改文件 / 仓库状态的工具只用两个词（[ADR 0019](../adr/0019-dry-run-apply-convention.md)）：

| 开关 | 含义 |
| --- | --- |
| `--dry-run` | 只打印计划：不写盘、不联网、不改仓库状态 |
| `--apply` | 从预演转入执行；只给默认预演的工具（`release`） |
| `--preview` | `--dry-run` 的兼容别名，只保留在 `rename`；新工具不再新增别名 |

| 工具 | 默认 | 预览 | 执行 |
| --- | --- | --- | --- |
| `rename` | 执行 | `--dry-run`（别名 `--preview`） | 默认 |
| `bump` | 执行 | `--dry-run` | 默认 |
| `release` | 预演 | 默认即预演；`--apply --dry-run` / `--publish --dry-run` 预览执行步骤 | `--apply`（`--no-publish` 仅本地推送；`--publish` 只补后半场；安装包画像幂等上传附件，异哈希冲突须 `--replace-assets`；`--republish-assets` 校验 `dist/` 后补传 fcmd 缺失附件，`--ci upload-assets` 隐藏复用） |
| `git clean` | 执行 | `--dry-run` | 默认 |
| `env set` / `env unset` | 执行 | `--dry-run` | 默认 |
| `ini set` | 执行 | `--dry-run` | 默认 |
| `filetime set` | 执行 | `--dry-run` | 默认 |
| `taskk` | 执行 | `--dry-run`（只列出将终止的进程，不终止） | 默认 |
| `cmd run` | 执行 | `--dry-run`（只打印展开后的 `fcmd`/`exec` 计划，不转派也不执行外部程序） | 默认 |

- 一义一名：`--dry-run` 不得表示执行，`--apply` 只表示从预演转入执行；
  `--force` 不承担确认语义（`bump --force` 仍是「允许同版本 / 降级」）。
- 预览零副作用：`--dry-run` 下 `data` 必须给出将改动的路径或步骤（`files` / `paths` /
  `steps` / `changes` 至少一项，或明确「无改动」）；`--json` 与 `--dry-run` 同时给只出一个成功信封。
- 新增写盘工具若既无 `--dry-run` 也无「默认预演 + `--apply`」，契约评审不通过（H11）；
  新工具在 S0004 / S0005 的小节里写明自己属于哪一类。

## 退出码

| 码 | 含义 | 典型场景 |
| --- | --- | --- |
| 0 | 成功 | 命令完成 |
| 1 | 运行失败 | 文件读不到、哈希计算 IO 错 |
| 2 | 用法错误 | 未知子命令、缺参数（clap 产出） |
| 3 | 前置条件不满足 | `doctor` 发现目录不可写 |
| 4 | 输入数据不合法 | 没有输入、格式不符 |
| 5 | 检查不通过 | `adr check` / `fcmd check` 跑完了，但结论不合规 |
| 70 | 内部缺陷 | panic 兜底（`catch_unwind`） |

**这张表是 ABI。** 新增码必须写新 ADR 并升 minor。

`adr check` 与 `fcmd check` 发现不合规返回 5、`error.kind="check_failed"`：检查确实执行了，只是结论不通过；
它既不是运行失败（1），也不是输入格式错误（4）。`toolchain` / `doctor` 的失败回答的是「能不能开工」，
仍返回 3（ADR 0018 D2；`check` 的归属见 ADR 0020 I5）。

## JSON 信封

成功：

```json
{"ok":true,"tool":"hash","version":"0.1.0","data":{"algorithm":"sha256","items":[{"source":"-","digest":"ba78…15ad"}]}}
```

失败：

```json
{"ok":false,"tool":"hash","version":"0.1.0","error":{"kind":"failure","message":"无法读取 x.txt：..."}}
```

已分类的错误可带稳定机器码与可执行提示：

```json
{"ok":false,"tool":"yaml","version":"0.1.0","error":{"kind":"data","message":"bad.yaml 不是合法 YAML：…","code":"yaml.invalid-syntax","hint":"检查 YAML 缩进、冒号后空格与括号是否配对后重试"}}
```

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `ok` | bool | 唯一该用来判断成败的字段 |
| `tool` | string | 子命令名，稳定 |
| `version` | string | `fcmd` 版本，与 `--version` 一致 |
| `data` | object | 成功时的载荷，各工具自定义但字段名稳定 |
| `error.kind` | string | `failure` / `precondition` / `data` / `check_failed` / `internal`，与退出码一一对应 |
| `error.message` | string | 允许改文案，不保证稳定 |
| `error.code` | string | 可选；稳定机器码，格式 `<tool>.<reason>`（`^[a-z][a-z0-9-]*(\.[a-z][a-z0-9-]*)+$`），只增不改、不改义；未设置时省略 |
| `error.hint` | string | 可选；单句中文可执行提示，回答「下一步怎么做」，不承诺文案稳定；未设置时省略 |
| `error.details` | array | 可选；结构化明细，目前 `adr check`、`release`、`git subrepos` 与 `cmd validate` 使用，元素字段见各工具小节 |

`error.code` 与 `error.hint` 是兼容扩展（[ADR 0028](../adr/0028-error-self-correction.md)）：两者都挂在 `error` 对象内、均可选，缺省不输出对应键；出现时字段顺序固定为 `kind`、`message`、`code`、`hint`、`details`。不带它们的错误信封与旧版逐字节一致，顶层仍是 `ok` / `tool` / `version` / `error`。clap 用法错误（退出 2）不注入这两个字段；`hint` 不含密钥、完整文件内容或个人目录路径。各工具已发布的 code 列在对应工具规格里。

`error.details` 是兼容扩展（[ADR 0015](../adr/0015-adr-command-and-check.md)、[ADR 0016](../adr/0016-release-command.md)；`git subrepos` 部分失败时也用）：不带它的错误信封与旧版逐字节一致，顶层仍是 `ok` / `tool` / `version` / `error`。

错误信封写到 **stdout**（与 `data` 同一通道），这是为了让 `fcmd ... --json | jq` 在失败时也能解析；
人读的错误写到 stderr；错误带 `hint` 时，文本模式在错误行后另起一行输出 `  提示：<hint>`。

## 路径字段与编码

路径与终端编码的跨平台约定见 [ADR 0027](../adr/0027-portable-machine-output.md)：

- `--json` 中语义为路径的字符串字段统一用 `/` 分隔（Windows 盘符保留为 `C:/...`，UNC 保留为 `//server/share/...`），
  相对路径去掉前导 `./`；不改大小写、不做 `..` 归一化。适用于输入回显（`file` / `source` / `root` / `input` / `output` / `path`）、
  生成结果（`files[]` / `matches[]` / `changes[].from` / `changes[].to` / `checks[].file` /
  `error.details[].file` / `error.details[].path` / `which[].path`）以及 `path` 工具的全部输出字段（含 `parts[]` 与 `anchor`）。
- 自由文本字段（`message` / `detail` / `why` / `hint` / `diff` 正文）不做重写；文本模式的路径展示保持各工具原有的平台习惯（`search` 已用 `/`）。
- `--json`、管道与文件重定向输出一律是 UTF-8 字节、无 BOM；不修改控制台代码页、不调 WinAPI。
  Windows 传统控制台显示中文由用户自行 `chcp 65001`，不影响 JSON 内容。

## 工具契约

每工具的 `data`、错误语义与稳定字段按主题拆到独立规格，避免单文件触达体积上限：

| 规格 | 内容 | 覆盖工具 |
| --- | --- | --- |
| [S0003](0003-tool-contracts-text-data.md) | 文本与数据工具 | `code`、`url`、`xml`、`regex`、`toml`、`yaml`、`env`、`ini`、`path`、`stat`、`wc`、`csv`、`diff`、`id`、`rand`、`date`、`conv`、`color`、`case`、`text`、`math`、`ip` |
| [S0004](0004-tool-contracts-dev-files.md) | 开发与文件工具 | `hash`、`json`、`filetime`、`which`、`search`、`rename`、`git` |
| [S0005](0005-tool-contracts-governance.md) | 治理与发布工具 | `doctor`、`adr`、`check`、`bump`、`release`、`toolchain`、`config`、`cmd`、`completions`、`info`、`tools`、`schema` |
| [S0006](0006-tool-contracts-system.md) | 系统工具 | `sysinfo`、`taskk` |
| [S0007](0007-tool-contracts-text.md) | 文本工具 | `ascii`、`pad` |
| [S0008](0008-tool-contracts-time.md) | 时间工具 | `time` |

新增工具时：在「命令树」表加一行，并把该工具的 `data` / 错误 / 退出码写进对应规格；
信封字段与退出码本身仍以本文件为准。

## 环境变量

| 变量 | 作用 | 优先级 |
| --- | --- | --- |
| `FCMD_HOME` | 数据目录，缺省 `~/.fcmd` | 高于内置默认，低于 CLI 参数 |
| `FCMD_OUTPUT` | `json` 等价于默认 `--json`；`text` 可压过配置文件里的 `json` | 低于显式 `--json` |
| `NO_COLOR` | 非空即禁用颜色 | 低于 `--color always` |
| `CLICOLOR_FORCE` | 非空且非 `0` 时在 `auto` 下强制上色 | 低于 `NO_COLOR`，高于终端判定 |
| `TERM` | 为 `dumb` 时视为不支持颜色 | 参与 `auto` 判定 |

配置优先级：CLI 参数 > 环境变量 > `$FCMD_HOME/config.toml` > 内置默认。
`release` / `toolchain` 的仓库画像另读 `$FCMD_HOME/profiles/<id>.toml`（同名整份覆盖内置画像，ADR 0039），不接受仓库内画像文件。
用户画像可用 `[detect]`（`all` / `any` / `none` / `package_prefix`）自动匹配，命中优先于内置三仓库布局；多个用户画像同时命中退出 3（`profile.ambiguous`），需 `--profile <id>` 显式指定。
`--color` 未显式给出时才读取配置文件里的 `color`；`--quiet` 与配置里的 `quiet` 取或。

## 标准输入

`hash` 在没有 FILE 且 stdin 不是终端时自动读 stdin；显式 `--stdin` 或 `-` 也读。
多个输入时按参数顺序输出，不去重。

## 变更规则

- 新增工具：不改本规格的结构，在「命令树」表加一行，并在 `registry.rs` 选分类；工具级 `data` 写进
  [S0003](0003-tool-contracts-text-data.md) / [S0004](0004-tool-contracts-dev-files.md) /
  [S0005](0005-tool-contracts-governance.md) / [S0006](0006-tool-contracts-system.md) /
  [S0007](0007-tool-contracts-text.md) / [S0008](0008-tool-contracts-time.md) 中对应的一份。
- `data` 内新增字段（如 `tools.category`）属兼容扩展，同轮更新本节与测试。
- 改信封字段、退出码、全局开关：属于 S2，先改本规格 + ADR，再改代码。
- 文案（`error.message`、帮助文本）可自由改，但 `kind` 与退出码不行。