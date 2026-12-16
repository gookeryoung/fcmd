# ADR 0030: 环境变量配置工具与 WSL/Windows 共用配置写入

Status: Implemented
Date: 2026-12-16
Related: `crates/fcmd-core/src/fsutil.rs`、`crates/fcmd-core/src/config.rs`、`crates/fcmd-core/src/context.rs`、`crates/fcmd-core/src/textfile.rs`、`crates/fcmd-core/src/dotenv.rs`、`crates/fcmd-cli/src/tools/data/env.rs`、`crates/fcmd-cli/src/tools/builtin/config.rs`、`crates/fcmd-cli/src/registry.rs`、`crates/fcmd-cli/Cargo.toml`、[S0001](../specs/0001-cli-contract.md)、[S0003](../specs/0003-tool-contracts-text-data.md)、[S0005](../specs/0005-tool-contracts-governance.md)、[ADR 0001](0001-toolkit-architecture-and-distribution.md)、[ADR 0004](0004-config-file-toml-schema.md)、[ADR 0005](0005-shell-completions-runtime-generation.md)、[ADR 0019](0019-dry-run-apply-convention.md)、[ADR 0025](0025-reliable-filesystem-and-process.md)

## 背景

在 WSL 下用 `uvx fcmd` 配置环境变量、写配置文件，会遇到两类现有能力覆盖不到的问题。

第一类是**项目环境变量没有工具管**。仓库、CI 配置和本地开发普遍用 `.env` 保存环境变量，目前只能手工编辑或用 sed / grep 拼命令：没有 `--dry-run`、没有稳定的 `--json`、没有“键不存在 / 值非法”的退出码约定，也容易把密钥打到终端与 CI 日志里。

第二类是**写配置与 WSL / Windows 共用文件的口径不完整**。现有写盘能力分成几处：`fcmd config` 用 `crates/fcmd-core/src/config.rs` 的逐行编辑器写 `$FCMD_HOME/config.toml`（三个扁平键，见 ADR 0004），保留注释、BOM 与 CRLF；其余工具（`csv`、`adr`、`release`）走 `crates/fcmd-core/src/fsutil.rs` 的 `write_atomic`（ADR 0025）。但：

- 逐行编辑与 BOM / 换行保留只在 `config.rs` 内部，新加 `.env` 工具很容易再抄一份；
- `write_atomic` 用 `rename` 替换目标，目标若是符号链接，会把链接本身换掉而不是写真实文件；WSL 的 dotfiles / 共享密钥目录里这很常见；
- WSL 缺省用 Linux 的 `$HOME/.fcmd`（`crates/fcmd-core/src/context.rs` 的 `default_home()`），与 Windows 的 `%USERPROFILE%\.fcmd` 是两份独立配置；想共用只能显式设 `FCMD_HOME=/mnt/c/Users/<user>/.fcmd`，此时文件位于 DrvFs，权限与元数据受挂载选项影响，Windows 编辑器还会写出 CRLF 与 BOM；
- `uvx fcmd` 是临时运行形态，没有安装后钩子（ADR 0005 已据此否定了补全写 rc），因此不能也不该替用户改 `~/.bashrc`、`/etc/environment` 或 Windows 注册表。

本 ADR 在不动既有工具行为、不新增退出码与信封字段的前提下，新增 `fcmd env` 管理项目 `.env`，并补齐 WSL / Windows 共用配置文件的写入边界与既有写盘能力的复用。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
| --- | --- | --- | --- | --- | --- |
| D1 | 范围与分类 | 新增 `fcmd env`，分类 `data`、`read_only=false`、feature `tool-env` 加入 `full`；只管理项目 `.env` 文件：缺省当前目录 `.env`，`--file` / `-f` 指定；不写 shell rc、`/etc/environment`、注册表等任何持久环境 | `.env` 在 WSL 与 Windows 侧是同一条文件路径下的普通文件，能用临时目录测试（H7）；与 `toml` / `yaml` 同属数据类工具；fcmd 自身配置已有 `fcmd config` | ①把「持久设置用户环境变量」做进 fcmd（写 `~/.bashrc` / `~/.profile` / `~/.zshrc` / 注册表）：shell 与入口太多，`uvx` 无安装钩子（ADR 0005），写用户目录违背 H7 与 ADR 0001 I7；②把子命令塞进 `config`：`config` 只管 fcmd 自身三键，且坏配置时必须能运行；③提供 `env run` 注入子进程环境：引入子进程执行与跨平台引号问题，本轮不做 | `crates/fcmd-cli/src/tools/data/env.rs`、`crates/fcmd-cli/src/registry.rs`、`crates/fcmd-cli/Cargo.toml`、`crates/fcmd-cli/src/tools/mod.rs`、`crates/fcmd-cli/src/lib.rs` |
| D2 | 子命令与默认输出 | P0 子命令 `list [--show-values]`、`get <KEY>`、`set <KEY> <VALUE> [--stdin] [--dry-run]`、`unset <KEY> [--dry-run]`；`list` 默认只输出键名（`--json` 的 `entries[]` 默认只有 `key`，`--show-values` 才加 `value`）；`get` 输出裸值，文件或键不存在退出 3；`set` 的输出（文本与 JSON）不含 value；`unset` 幂等（`removed:false`）；非法键 / 非法值 / 坏行退出 4；`--stdin` 从标准输入读值；`--dry-run` 只输出计划 | `.env` 常含密钥，默认输出值与 `set` 回显会把值写进 CI 日志与录屏；`--stdin` 避免进入 shell history 与进程列表；退出码沿用 `config` 口径与 H6 | ①`list` 默认打印 `KEY=value`（与 `config list` 一致但泄漏面大）；②`set` 在成功输出或 JSON 里回显 value（日志泄漏）；③`unset` 键不存在时退出 3（脚本要多一次判断，`config unset` 已定幂等）；④文本默认显示值、`--json` 默认隐藏（文本与机器输出不同源） | `crates/fcmd-cli/src/tools/data/env.rs`、S0003 |
| D3 | dotenv 语法与编辑语义 | 手写解析器只支持安全子集：空行、`#` 注释、可选 `export ` 前缀、`KEY=VALUE`、单双引号字符串与基本转义；`${VAR}` 与 `$(...)` 一律按字面读取和保存，不插值、不执行。非法行退出 4 并给行号；重复键读取时后出现者生效，`set` 折叠成一行并保留原 `export ` 前缀，`unset` 删除所有出现；写回按需加引号（含空白、引号、`#`、反斜杠或控制字符），拒绝含换行、回车或 NUL 的值（退出 4）；键名限定 `[A-Za-z_][A-Za-z0-9_]*` | dotenv 没有统一规范，子集可逆且可控；严格报错沿用 ADR 0004 D3「坏配置不静默忽略」 | ①引入 `dotenvy` 等第三方解析库（带变量展开，落盘值会被二次解释，增加依赖与体积）；②跳过不认识的行（用户以为写入成功）；③支持多行值与变量展开（解析边角多，值不再可逆）；④全量反序列化再重写（丢注释与键顺序，ADR 0004 D6 已否决） | `crates/fcmd-core/src/dotenv.rs` |
| D4 | 复用既有写盘与行编辑 | `.env` 写入必须走 `fcmd_core::fsutil::write_atomic`（ADR 0025），并把 `config.rs` 的 BOM / 换行探测与按行拼接抽成 `fcmd_core::textfile`，由 `config` 与 `env` 共用；写前重新解析整份文件（ADR 0004 I2），解析失败不落盘；保留原文件 BOM、CRLF / LF、注释、空行、键顺序；新文件 LF、无 BOM，Unix 新文件 0600（DrvFs 上尽力而为）；`csv` / `adr` / `release` 现有写盘不动 | 仓库已有原子写盘与配置逐行编辑两套基础（ADR 0025 D2、ADR 0004 D6），再复制第三份必然漂移；WSL 与 Windows 共用文件时保留 CRLF / BOM 是刚需 | ①`env` 自己调用 `fs::write`（崩溃留半截文件，违背 ADR 0025）；②统一强制 LF（Windows 侧整文件 diff）；③只复用 `write_atomic`、不抽行编辑（两份 BOM / EOL 逻辑各自演化）；④把 `.env` 改成 TOML / JSON 存储（不兼容现有生态） | `crates/fcmd-core/src/fsutil.rs`、`crates/fcmd-core/src/config.rs`、`crates/fcmd-core/src/textfile.rs`、`crates/fcmd-core/src/dotenv.rs` |
| D5 | 符号链接与 WSL / Windows 路径边界 | 整文件写在替换前解析目标符号链接（最多 8 层，环或无法解析退出 3），在真实目标同目录做临时文件 + 原子替换，不把链接替换成普通文件；`FCMD_HOME` 只认环境变量（WSL 缺省 `$HOME/.fcmd`，Windows 缺省 `%USERPROFILE%\.fcmd`），不自动探测 WSL、不转换 `/mnt/<盘>/...` 与 `C:\...`；共用配置由用户显式设 `FCMD_HOME=/mnt/c/Users/<user>/.fcmd`；DrvFs 上权限复制失败忽略、0600 不保证；不提供跨系统文件锁，并发编辑按最后一次原子替换生效 | WSL 仓库多在 `/mnt/<盘>`，`.env` 或 `config.toml` 常是指向 dotfiles / 密钥目录的符号链接，`rename` 会把链接本身替换掉；路径自动翻译在 Linux 进程里语义错误；文件锁跨 9p / DrvFs 不可靠 | ①自动把 `/mnt/c/...` 翻成 `C:\...`（隐式翻译与引号转义复杂，易写错位置）；②检测到 WSL 就自动把 `FCMD_HOME` 指到挂载盘（隐式改变所有 WSL 用户行为并破坏隔离）；③加锁文件或跨进程事务（复杂度超出需求）；④DrvFs 上降级为非原子写（丢失崩溃保护） | `crates/fcmd-core/src/fsutil.rs`、`crates/fcmd-core/src/context.rs` |
| D6 | 环境变量生效方式（WSL shell） | P1 增加只读 `env export [--shell <SHELL>]`（取值 `bash` / `powershell`，缺省 Windows 为 `powershell`、其他为 `bash`），向 stdout 打印 `export KEY='...'`（POSIX shell）或 `$env:KEY = '...'`（PowerShell）供用户 `eval` / `Invoke-Expression` 当前会话；`--json` 把脚本文本放进 `data.script`（与 `completions` 同形）；fcmd 不写 `~/.bashrc`、`~/.profile`、`~/.zshrc`、`/etc/environment`、Windows 注册表；`FCMD_HOME` / `FCMD_OUTPUT` 等 fcmd 自身变量由用户在自己的 shell 或 `$FCMD_HOME/config.toml` 配置 | ADR 0005 已定 `uvx` 临时环境没有安装钩子、不碰用户 rc；WSL 有 login / non-login、多种 shell 与 VS Code / 容器等入口，没有单一启动文件；改 rc 出错会影响用户全部终端，且无法用 `FCMD_HOME` 隔离测试（H7） | ①`env persist` 自动往 rc 追加（shell 不可判定、风险高）；②调用 `setx.exe` 或改 `/etc/environment`（跨系统副作用且需权限）；③生成 `.envrc` 绑定 direnv（引入外部约定）；④`env run <CMD>` 注入子进程（进程执行与跨平台引号语义另行提案） | `crates/fcmd-cli/src/tools/data/env.rs`、S0003 |
| D7 | 规格、文档与测试 | S0001 命令树加 `env` 行，「写盘与外部命令」补「写前解析符号链接」与 WSL / DrvFs 边界；S0003 写 `env` 契约与 JSON 示例；S0005 的 `config` 小节注明共用写盘 / 行编辑 helper、行为不变；README 加 WSL + `uvx fcmd` 配置示例（独立配置与共享 `FCMD_HOME`、`env set --stdin`、`eval "$(uvx fcmd env export)"`）；测试用临时目录与临时 `FCMD_HOME`，并为 `config` 现有 BOM / CRLF 测试保留字节级断言 | H11 要求公共行为与 CLI 契约同轮更新测试与规格；H7 要求测试隔离；CI runner 没有 WSL 与 `/mnt/<盘>`，WSL 场景只能文档配合手动验收 | ①在 CI 里加 WSL 嵌套 runner（runner 不支持，维护成本高）；②只写单元测试不补 E2E（信封与退出码没有锁）；③只改代码不回填规格（H11 人工项会红） | `docs/specs/0001-cli-contract.md`、`docs/specs/0003-tool-contracts-text-data.md`、`docs/specs/0005-tool-contracts-governance.md`、`README.md`、`crates/fcmd-cli/tests/cli_e2e/main.rs` |

## 不变量

- **I1 只改指定文件**：`env` 只写 `--file` 指定的文件（缺省 `.env`），`config` 只写 `$FCMD_HOME/config.toml`；任何调用不写 shell rc、`/etc/environment`、注册表或其他用户文件。
- **I2 预览零副作用**：`set` / `unset` 的 `--dry-run` 不建文件、不写盘、不改权限；`data` 含 `dry_run:true` 与将改动的 `key` / `changed`（ADR 0019 I2）。
- **I3 原子与格式保留**：整文件写走 `write_atomic`；保留原文件 BOM、CRLF / LF、注释、空行、键顺序；写前重新解析整份文件；失败不留半截目标与临时文件；目标为符号链接时写真实文件而非链接本身。
- **I4 不回显值**：`list` 默认输出、`set` 的输出（文本与 JSON）及错误信息不含值或文件内容；只有 `--show-values`、`get`、`export` 输出值。
- **I5 路径不转换**：不对 WSL / Windows 路径做自动翻译；不自动探测 WSL 改写 `FCMD_HOME`；配置目录只由 `FCMD_HOME` 环境变量或缺省 `~/.fcmd` 决定。
- **I6 退出码与信封不新增**：坏行 / 非法键 / 非法值退出 4、`kind="data"`；`get` 文件或键不存在退出 3、`kind="precondition"`；IO 失败退出 1；信封字段与 H5 / H6 不变。
- **I7 JSON 字段稳定**：各子命令 `data` 字段只增不改；`value` 仅在显式请求时出现。

## 方案

### 命令面

```text
fcmd env [--file <PATH>] list [--show-values] [--json]
fcmd env [--file <PATH>] get <KEY> [--json]
fcmd env [--file <PATH>] set <KEY> <VALUE> [--stdin] [--dry-run] [--json]
fcmd env [--file <PATH>] unset <KEY> [--dry-run] [--json]
fcmd env [--file <PATH>] export [--shell bash|powershell] [--json]   # P1
fcmd env [--file <PATH>] check [--template <PATH>] [--json]          # P1
```

- `-f` / `--file` 是全局参数，缺省 `.env`，放在子命令前后都可以；不接受 `-`（环境变量文件必须落盘）。
- 文本输出：`list` 每行一个键名，`--show-values` 时输出 `KEY=value`；`get` 输出裸值；`set` / `unset` 输出一行结果且不含值；`--dry-run` 输出「将设置 / 将删除 …」。
- 文件不存在：`list` 成功并返回 `exists:false` 与空列表（对齐 `config list`）；`get` 退出 3；`set` 创建文件与缺失的父目录（`write_atomic` 现状）；`unset` 不创建文件并返回 `removed:false`。

### `--json` 形状

| 子命令 | `data` 字段 |
| --- | --- |
| `list` | `action` / `file` / `exists` / `entries`（元素默认只有 `key`，`--show-values` 时多 `value`） |
| `get` | `action` / `file` / `key` / `value` |
| `set` | `action` / `file` / `key` / `changed`（`--dry-run` 时多 `dry_run: true`） |
| `unset` | `action` / `file` / `key` / `removed`（`--dry-run` 时多 `dry_run: true`） |
| `export`（P1） | `action` / `file` / `shell` / `script` |
| `check`（P1） | `action` / `file` / `template` / `missing` / `extra`（缺键退出 5，`error.kind="check_failed"`） |

### WSL + `uvx fcmd` 使用口径

```bash
# 1) fcmd 自身配置：WSL 缺省写 Linux 侧 ~/.fcmd/config.toml，与 Windows 侧独立
uvx fcmd config set output json

# 2) 与 Windows 侧共用配置：显式指向挂载盘（对应 Windows 的 C:\Users\<user>\.fcmd）
export FCMD_HOME=/mnt/c/Users/<user>/.fcmd
uvx fcmd config set color never

# 3) 项目在 /mnt/f/... 时直接编辑项目 .env，保留文件原有 CRLF / BOM
cd /mnt/f/proj
uvx fcmd env set API_BASE http://localhost:8080
printf '%s' "$SECRET" | uvx fcmd env set API_KEY --stdin

# 4) 只对当前会话生效（P1），不改 ~/.bashrc
eval "$(uvx fcmd env export --shell bash)"
```

- 两个 `FCMD_HOME`：WSL 的 `$HOME` 与 Windows 的 `%USERPROFILE%` 不是一个目录（多个 WSL 发行版之间也各自独立），默认两份配置互不可见；`WSLENV` 只控制 Windows 与 WSL 互调进程时的变量传递，不是 fcmd 的持久化机制。
- 同一份共享文件：Windows 编辑器写出的 CRLF + BOM 由 `textfile` / `config` / `dotenv` 原样保留；Linux 侧新建文件缺省 LF + 无 BOM。
- DrvFs（`/mnt/<盘>`）：权限与元数据受挂载选项控制，`0600` 与权限保留尽力而为；Windows 程序占用目标导致替换失败时返回错误并清理临时文件。
- `FCMD_HOME` 不能由 `fcmd config` 持久化（读取配置前就要决定它），只能由用户 shell 环境提供。

### 写盘约定与既有写文件工具（含本 ADR 改动）

| 场景 | 实现入口 | 约定 |
| --- | --- | --- |
| `config set` / `unset` | `fcmd-core/src/config.rs` + `textfile` + `write_atomic` | 逐行编辑，保留注释 / 键序 / BOM / EOL；写前重解析；行为不变，只复用抽取后的 helper |
| `env set` / `unset`（新增） | `fcmd-core/src/dotenv.rs` + `textfile` + `write_atomic` | 同一套格式保留与写前校验；`--dry-run` 不写盘 |
| `csv` 覆盖、`adr` 初始化 / 新建、`release` 状态 / 说明 | 各工具 + `write_atomic` | 整文件原子替换（`csv` 保留已有 CRLF）；行为不变 |
| 所有整文件写 | `fcmd-core/src/fsutil.rs` 的 `write_atomic` | 同目录 `.name.fcmd-tmp-{pid}-{seq}` + `sync_all` + rename；Unix 复制权限；失败清理临时文件；本 ADR 新增：替换前解析符号链接，目标是目录时失败 |
| 文本风格工具 | `fcmd-core/src/textfile.rs` | 探测 BOM 与 CRLF / LF、按原换行拼接、保留结尾换行；供 `config` 与 `dotenv` 共用 |

### 兼容与迁移

- 新工具是纯增量，不改既有工具的参数、信封与退出码；`config` 的外部行为与输出保持逐字节一致，靠现有单元测试与 E2E 回归。
- `write_atomic` 的符号链接目标行为变化：此前替换链接本身，此后写入真实目标；属于缺陷修复，在发布说明中注明，无数据迁移。
- `tool-env` 加入 `full`；`scripts/ci/expected-tools.sh` 从 `Cargo.toml` 推导名单，无需手改。
- 回滚：移除 `env` 模块、`Commands` 变体、注册表条目、feature 与相关规格行；`textfile` helper 可保留或随提交回退。

### 边界与例外

- 只接受 UTF-8（允许 BOM）；值不允许包含 `\r`、`\n`、NUL；不支持多行值、`${VAR}` 插值与命令替换。
- 重复键：读取后出现者生效；`set` 折叠为一行；`unset` 删除全部；不因重复键报错。
- 键名按字节大小写敏感（Linux 语义）；在 `/mnt/c` 上不检测与 Windows 大小写不敏感环境变量的折叠冲突。
- 未提供跨进程文件锁：WSL 与 Windows 同时改同一文件时最后一次原子替换生效，写前读可能被另一方覆盖。
- `export` 只输出当前 shell 语法的脚本文本，不保证覆盖所有 shell 方言；Windows 侧只支持 PowerShell。
- 不提供密钥加密、云同步、`.env.example` 自动生成；`check --template` 是 P1 只读校验。

### 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| 单元 | dotenv 解析（注释 / `export ` 前缀 / 引号 / 转义 / 重复键 / 非法行行号）、写回加引号、拒绝换行与 NUL、BOM + CRLF / LF 保留、符号链接解析与深度上限、`--dry-run` 计划 | `crates/fcmd-core/src/dotenv.rs`、`crates/fcmd-core/src/textfile.rs`、`crates/fcmd-core/src/fsutil.rs` |
| 单元 | 抽取 helper 后 `config` 的 BOM / CRLF / 注释 / 键序 / 幂等 unset 断言保持不变 | `crates/fcmd-core/src/config.rs` |
| 单元 | `list` 脱敏规则、`set` 不回显值、`--stdin` 读值、键名校验 | `crates/fcmd-cli/src/tools/data/env.rs` |
| CLI E2E | `env list` / `get` / `set` / `unset` 文本与 `--json`、退出码 3 / 4、幂等 unset、`--dry-run` 前后文件字节不变、CRLF + BOM 文件往返、临时目录 + 临时 `FCMD_HOME` | `crates/fcmd-cli/tests/cli_e2e/main.rs` |
| 文档 | S0001 命令树与写盘小节、S0003 的 `env` 小节、S0005 的 `config` 说明、README 的 WSL 示例；`make doc-lint`、`make adr-check`、`make constraint-check` | 仓库门禁 |
| 手动（WSL） | 在 WSL 用 `uvx --from ./dist/<wheel> fcmd` 编辑 `/mnt/<盘>` 上 CRLF `.env` 并从 Windows 侧读回；`FCMD_HOME=/mnt/c/...` 下 WSL 与 Windows 二进制互读 `config.toml`；记录结果与版本，不编造 | `docs/development.md` 或发布说明 |

### 分期

| 期 | 内容 | 风险 |
| --- | --- | --- |
| **P0** | 抽 `textfile` helper、`write_atomic` 符号链接处理、`fcmd-core::dotenv`、`fcmd env list/get/set/unset`（`--stdin`、`--dry-run`）、S0001 / S0003 / S0005 / README 更新、单测与 E2E | 中：触及 `config.rs` 与 `write_atomic` 共用路径，需要回归锁住字节一致与失败清理 |
| **P1** | `env export --shell bash` / `powershell`、`env check --template`、WSL 手动验证记录与 README 补充 | 低：只读输出与校验，不涉及写盘 |

### 后果

- **正向**：项目环境变量有统一入口，默认不回显密钥、支持 dry-run 与原子写；WSL 与 Windows 共用 `.env` / `config.toml` 时不会洗掉 CRLF / BOM；写盘与行编辑能力收敛到 `fcmd-core` 一处。
- **负向**：P0 改动共用写盘路径，需要谨慎回归；只支持 dotenv 安全子集，含变量展开或多行值的文件会报错；不提供持久环境变量注入，用户仍需自行把 `eval` 写进自己的 shell 启动文件。
- **风险与缓解**：DrvFs 权限不确定 → 忽略权限错误并在文档写明；Windows 占用导致替换失败 → 返回错误并清理临时文件；符号链接环 → 8 层上限与退出 3；`config` 回归 → 保留现有测试并加字节级断言。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
| --- | --- | --- | --- | --- |
| P0 | 已落地 | `crates/fcmd-core/src/textfile.rs`、`crates/fcmd-core/src/dotenv.rs`、`crates/fcmd-core/src/fsutil.rs`、`crates/fcmd-core/src/config.rs`、`crates/fcmd-cli/src/tools/data/env.rs` | `crates/fcmd-core/src/dotenv.rs`、`crates/fcmd-core/src/textfile.rs`、`crates/fcmd-core/src/fsutil.rs`、`crates/fcmd-core/src/config.rs`、`crates/fcmd-cli/src/tools/data/env.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs`（env 8 项 E2E） | `20f0dea` |
| P1 | 已落地 | `crates/fcmd-cli/src/tools/data/env.rs`（export / check）、`README.md`、`docs/development.md` | `crates/fcmd-cli/tests/cli_e2e/main.rs`（env export / check）、`make check`、`make feature-matrix`、WSL Ubuntu Linux（69 core + 10 env E2E） | `20f0dea` |

## 交接（会话结束更新）

- 当前阶段：已完成（Implemented）
- 已完成：`fcmd-core::textfile` 抽取与 `config` 复用、`dotenv` 安全子集解析与逐行编辑、`write_atomic` 符号链接解析（最多 8 层）与调用点适配、`fcmd env` 的 list / get / set / unset / export / check、规格 S0001 / S0003 / S0005 与 README / 开发文档更新、单元与 CLI E2E 覆盖
- 下一步：无必须改动；在可访问 `/mnt/<盘>` 的 WSL 环境按 `docs/development.md` §10 补做 DrvFs 共享盘与 `uvx` wheel 实机验收记录
- 已知坑：CI 没有 WSL；本机 WSL 的 `/mnt/c` / `/mnt/f` 为空占位目录，DrvFs 验收未执行（已在 `docs/development.md` §10 记录）；`write_atomic` 改为跟随符号链接会影响现有全部写盘调用点，已由 `config` / `csv` / `adr` / `release` 回归覆盖；`FCMD_HOME` 不能通过 `config set` 持久化；不得往任何 shell rc 写内容