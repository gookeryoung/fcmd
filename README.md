# fcmd

**一个入口，一组工具。** Rust 实现全部逻辑，Python 只负责分发与编程接口：
`uvx` 一条命令即可调用，也可以装成独立二进制（Windows / Linux x86_64，minisign 验签）。

```bash
uvx fcmd tools
uvx fcmd hash README.md
uvx fcmd doctor --json
uvx fcmd config set output json
uvx fcmd completions bash > fcmd.bash
```

> 发行名、命令名、导入名都是 `fcmd`（原名 `crab` 在 PyPI 上重名，见 ADR 0008），
> 所以 `uvx fcmd` 直接可用，不需要 `--from`。
> 支持 Windows 10+ x64 与 Linux x64（glibc 2.34+），不提供 macOS wheel。

## 安装

```bash
uvx fcmd --version         # 临时调用
uv tool install fcmd       # 长期安装
```

独立二进制不依赖 Python，安装器先验 minisign 签名再解包（详见 [docs/install.md](docs/install.md)）：

```powershell
# Windows（需要 minisign：winget install --id jedisct1.minisign -e）
Invoke-WebRequest https://cnb.cool/gkzhou/fcmd/-/git/raw/main/scripts/install.ps1 -OutFile install.ps1
powershell -ExecutionPolicy Bypass -File .\install.ps1
```

```sh
# Linux（需要 curl / tar / minisign）
curl -fsSLO https://cnb.cool/gkzhou/fcmd/-/git/raw/main/scripts/install.sh
sh install.sh
```

## 现在有什么

| 工具 | 作用 |
| --- | --- |
| `fcmd doctor` | 环境自检：运行形态、平台、数据目录可写性、解释器版本 |
| `fcmd hash` | 文件 / 标准输入的 SHA-256 / SHA-512，`--json` 可批量 |
| `fcmd filetime` | 读取与设置文件时间戳（modified / accessed / created），`set` 支持 `--dry-run` |
| `fcmd json` | 校验、格式化、压缩与点路径查询 JSON（`--get` / `--indent`，文件或标准输入） |
| `fcmd code` | Base64 / Hex / URL / HTML / ROT13 编解码（文本或标准输入） |
| `fcmd url` | URL 拆分、查询参数读取与追加、基础 URL 提取（对标旧版 `urltool`） |
| `fcmd xml` | XML 格式化、压缩、XPath 子集提取与良构校验（对标旧版 `xmltool`） |
| `fcmd ip` | IP 地址解析、子网计算与格式校验（对标旧版 `iptool`） |
| `fcmd regex` | 正则匹配、整串匹配、查找、替换与分割，支持 `--ignore-case` / `--multiline` / `--dotall`（文本或标准输入） |
| `fcmd toml` | TOML 取值、顶层键、JSON 格式化与语法校验 |
| `fcmd yaml` | YAML 取值、顶层键、JSON 转换与语法校验 |
| `fcmd ini` | INI 取值、段 / 键列表与设置：保留注释与格式，`set` 不回显值并支持 `--dry-run`（对标旧版 `inifile`） |
| `fcmd env` | 项目 `.env` 环境变量：列出 / 读取 / 设置 / 删除 / 导出当前会话 / 模板校验；默认不回显值，支持 `--stdin` 与 `--dry-run` |
| `fcmd path` | 路径拼接、规范化、相对化、拆分与差异比较 |
| `fcmd search` | 按文件名 glob 或内容正则递归搜索，默认跳过常见缓存目录 |
| `fcmd rename` | 批量重命名文件名主干：正则替换、捕获组重排、匹配搬移、插入、大小写、计数器与 JSON 规则流水线；`--dry-run`（别名 `--preview`）可预演 |
| `fcmd csv` | CSV 预览、JSON 双向转换、列筛选与多文件合并（对标旧版 `csvtool`） |
| `fcmd diff` | 文本文件 unified diff 与目录差异比较（对标旧版 `textdiff`） |
| `fcmd id` | UUID v1/v4、UTC 时间戳与随机字母数字串（对标旧版 `idtool`） |
| `fcmd rand` | 强密码、闭区间随机整数、自定义字符集随机字符串与随机字节（对标旧版 `randtool`） |
| `fcmd date` | ISO 日期加减、工作日、差值与比较（对标旧版 `calcdate`） |
| `fcmd time` | 当前时间、解析、Unix 时间戳、时区转换与系统时区查询；默认 UTC+8，支持固定偏移与 `--tz system`（对标旧版 `timetool`） |
| `fcmd conv` | 长度、重量、温度与数据大小换算（对标旧版 `convtool`） |
| `fcmd color` | HEX / RGB / HSL 颜色换算（对标旧版 `colortool`） |
| `fcmd ascii` | 字符与 Unicode 码点互查、码点表（对标旧版 `asciitool`） |
| `fcmd case` | snake / camel / pascal / kebab 命名风格转换（对标旧版 `casetool`） |
| `fcmd pad` | 文本左 / 右 / 居中 / 两端对齐（对标旧版 `padtool`） |
| `fcmd text` | 文本文件行排序、去重与大小写转换（对标旧版 `txttool`） |
| `fcmd math` | 安全表达式求值、平方根、幂与阶乘（对标旧版 `mathtool`） |
| `fcmd which` | 跨平台查找可执行命令路径，一次可查多个 |
| `fcmd adr` | ADR 一览、落地校验与起草（任何有 `docs/adr` 的仓库；`--json` 给 agent） |
| `fcmd check` | 仓库治理门禁：文档链接 / 锚点 / 表格 / 引用、硬约束台账、版本单源、ADR 落地表、文档里的命令是否真实存在（默认五项都跑） |
| `fcmd bump` | 同步版本号：workspace 版本与 `Cargo.lock`，默认 patch+1 |
| `fcmd release` | 预演 / 端到端发版：版本、说明、门禁、提交、推分支等 CNB 门禁、tag、流水线、PyPI |
| `fcmd git` | 仓库初始化、暂存提交、子目录批量初始化、清理与推拉（对标旧版 `gittool`） |
| `fcmd toolchain` | 外部工具链体检：内置 fcmd / speeda 画像，或用仓库自带的 `toolchain.toml` 声明要检查什么 |
| `fcmd wc` | 行数、词数、字节数（Windows 原生没有 `wc`） |
| `fcmd taskk` | 按命令名模式（前缀 / 通配）、监听端口或 PID 终止进程，`--dry-run` 可预演 |
| `fcmd sysinfo` | 系统信息：操作系统、CPU、内存、交换区、磁盘、开机时间与工作目录（对标旧版 `sysinfo`） |
| `fcmd stat` | 均值、中位数、百分位、样本方差与标准差（文件或标准输入） |
| `fcmd config` | 读写 `$FCMD_HOME/config.toml`（`output` / `color` / `quiet`） |
| `fcmd cmd` | 持久化用户命令库：管理并执行 `$FCMD_HOME/commands.yaml` 与 `commands/<name>.yaml` 里的内置工具/外部程序编排（`path` / `list` / `show` / `validate` / `run`；数据传递、条件、重试） |
| `fcmd completions` | 生成 bash / zsh / fish / PowerShell / elvish 补全脚本 |
| `fcmd info` | 全部工具及一句话说明，可按分类筛选（`repo` / `file` / `data` / `calc` / `text` / `system` / `builtin`）；`--brief` 只留名称，`--json` 带读写属性、用法与示例 |
| `fcmd tools` | 工具名称索引：一个分类一行，`--category <id>` 只看一类；`--json` 给脚本 |
| `fcmd schema` | 机器可读的工具 schema：参数、默认值、可选值与子命令；`fcmd schema <工具>` 看单个工具 |

不带参数运行 `fcmd` 会打印同一份名称索引（一屏内看完）；说明用 `fcmd info [分类]`，
分组标签里的方括号就是分类 id（`仓库[repo]` → `fcmd info repo`），
终端里默认着色，遵循 `NO_COLOR` 与 `--color`。

> 上表是默认构建（wheel 与 `cargo build`）的全集。独立二进制可以用 Cargo feature 裁剪工具，
> `fcmd tools`、`fcmd info` 与 `--help` 只列编译进来的命令；`tools` 与 `info` 始终存在，wheel 始终全量（ADR 0014）。
>
> Windows 提示（ADR 0027、ADR 0036）：`--json` 里的路径字段统一为正斜杠（如 `C:/Dev/fcmd`），相对路径不带前导 `./`；
> 重定向 / 管道输出始终是不带 BOM 的 UTF-8 字节。旧版控制台显示中文乱码时先执行 `chcp 65001`（或改用 Windows Terminal）；
> fcmd 捕获的外部命令输出（`taskkill` / git / release 等）在 Windows 上按系统 OEM 代码页解码，本地化提示不再乱码。

设计约束只有三条：**一个入口**（不按工具拆 PyPI 包）、**一套退出码**、**每个工具都有 `--json`**。

脚本里也可以用同一份实现：

```python
from fcmd import api

result = api.hash("README.md")
if result.ok:
    print(result.data["items"][0]["digest"])
else:
    print(result.error.kind, result.error.message)
```

## 自定义命令

常用 fcmd 参数组合可以保存成命名预设，之后用 `fcmd cmd run <名字>` 复用。命令库存放在 `$FCMD_HOME`（缺省 `~/.fcmd`）：

- 单文件 `$FCMD_HOME/commands.yaml`：顶层 `commands:` 下按命令名列出 `description`（可选）与命令体；
- 目录 `$FCMD_HOME/commands/<名字>.yaml`：一命令一文件，文件正文同样是 `description` 与命令体；
- 命令体需且只能有 `fcmd`（单步）或 `steps`（多步顺序执行）之一；`steps` 每项必须有且仅有一个 `fcmd` 或 `exec`，可选 `id`（供后续步骤引用）、`when`、`retry`、`allow_failure`；仅 `exec` 可用 `stdin` 与 `timeout_ms`；
- `fcmd` 第 1 项是内置工具名或可见别名（不能是 `cmd`）；`exec` 是程序名/路径加参数的显式 argv，**不经 shell**（不做通配符、重定向或引号拆分），继承当前目录与环境变量；整元素 `{args}` 会替换成 `--` 后的全部参数（多步中每个步骤都会展开）；
- 步骤间数据：`id` 后的 `exec` 可被后续步骤用整元素 `{steps.<id>.stdout}` / `{steps.<id>.stderr}` 引用（不能嵌入字符串；严格 UTF-8 并删除末尾 CR/LF），`exec.stdin` 可传前置步骤原始 stdout；只能引用更早的 `exec` 步骤，`fcmd` 步骤不提供 stdout 变量；单流捕获上限 1 MiB，超限标记 `truncated:true` 且禁止被引用；
- 条件与重试：`when` 按前置步骤的归一化 `exit_code` 或 `exec` 的 `stdout`/`stderr` 比较（单条件）；`allow_failure: true` 允许该步失败后继续；`retry` 以固定间隔重试（`max_attempts` 1..=10，`delay_ms` 0..=30000）；外部程序非 0/超时归一为退出码 1，启动失败为 3，原始退出码只进步骤记录；
- 命令名只能是小写字母、数字、`_`、`-`（以字母开头，最长 32 字符），不能与内置工具、别名或 `help` 重名；两处同名会报错而不是覆盖。

```bash
# ~/.fcmd/commands/json.yaml 或 commands.yaml 里 commands.json 的值
# description: 格式化 JSON 文件
# fcmd: [json, --indent, "2", "{args}"]

# 多步：先校验再读取字段；JSON 模式下输出一个 tool:"cmd" 的聚合信封（steps[]）
# steps:
#   - fcmd: [json, --check, "{args}"]
#   - fcmd: [json, --get, "a", "{args}"]

# 编排示例：外部程序产出关键字，条件执行并允许单步失败（请按平台替换命令）
# steps:
#   - id: word
#     exec: [printf, "%s", "TODO"]
#   - id: hits
#     fcmd: [search, content, ".", "{steps.word.stdout}"]
#   - fcmd: [wc, README.md]
#     when: {step: word, field: stdout, op: eq, value: TODO}

uvx fcmd cmd list
uvx fcmd cmd validate
uvx fcmd cmd run json -- data.json     # 等价于 fcmd json --indent 2 data.json
uvx fcmd cmd run json --dry-run -- data.json
```

`fcmd cmd` 只读命令库，`cmd run` 的内置 `fcmd` 步骤进程内转派，`exec` 步骤按显式 argv 启动外部程序；单步命令的输出、JSON 信封与退出码和直接执行展开后的命令一致，多步命令在 JSON 模式下输出单个 `tool:"cmd"` 聚合信封（`steps[]` / `summary`，失败时 `error.details[]` 带每步状态与 `attempts`）；
命令库损坏不影响其它工具（`cmd path` 仍可用）。完整契约见 `docs/specs/0005-tool-contracts-governance.md`、ADR 0031、ADR 0032 与 ADR 0033。

> 安全提示：`exec` 只来自 `$FCMD_HOME` 用户命令库，fcmd 不提供沙箱，外部程序可能访问文件与网络；`path`/`list`/`show`/`validate`/`--dry-run` 永不执行外部程序。配置 `retry` 的写盘或外部命令步骤会重复执行副作用，请自行保证幂等。

## WSL 与 `uvx fcmd` 配置

```bash
# fcmd 自身配置：WSL 缺省写 Linux 侧 ~/.fcmd/config.toml，与 Windows 侧独立
uvx fcmd config set output json

# 与 Windows 共用配置：显式指向挂载盘（对应 C:\Users\<user>\.fcmd）
export FCMD_HOME=/mnt/c/Users/<user>/.fcmd
uvx fcmd config set color never

# 项目在 /mnt/f/... 时直接改项目 .env；保留原有 CRLF / BOM / 注释 / 键顺序
cd /mnt/f/proj
uvx fcmd env set API_BASE http://localhost:8080
printf '%s' "$SECRET" | uvx fcmd env set API_KEY --stdin

# 只对当前 shell 会话生效（不写 ~/.bashrc）
eval "$(uvx fcmd env export --shell bash)"
```

- `FCMD_HOME` 只认环境变量（缺省 `~/.fcmd`），fcmd 不自动探测 WSL，也不翻译 `/mnt/<盘>` 与 `C:\`
  路径；两个系统默认各有一份独立配置，共用时必须显式设置同一个 `FCMD_HOME`。
- `env` 只改项目 `.env`，不写 shell rc、`/etc/environment` 或 Windows 注册表；`--stdin` 不剥尾换行，
  请用 `printf '%s'` 避免 `echo` 追加换行。
- DrvFs 上的权限复制与 `0600` 尽力而为；`.env` 或 `config.toml` 是符号链接时写真实目标并保留链接本身。

## 开发

```bash
make preflight       # 开工体检
make check-fast      # 内环门禁：文档 / 台账 / ADR + fmt + clippy（非 Linux 主机含 Linux 目标交叉检查）
make check           # 完整门禁：加 cargo test
make adr             # ADR 未落地项一览（只读；由 fcmd adr 提供）
make feature-matrix  # full / 最小 / 零工具 / 单工具四种构建
make wheel           # 构建 wheel（PyO3）
make sdist           # 构建 sdist（源码包，校验文件齐全）
make wheel-smoke     # 构建 + uvx 安装 + SDK 测试 + 同源对照
make binary          # 独立二进制归档（zip / tar.gz）
make installer-smoke # 安装器冒烟（Linux）
make audit           # 依赖漏洞审计（RustSec）
```

架构与决策见 `docs/adr/0001-toolkit-architecture-and-distribution.md`，
CLI 契约见 `docs/specs/0001-cli-contract.md`，环境与命令见 `docs/development.md`。

## 目录

```text
crates/fcmd-core/   共享运行时：上下文、输出信封、退出码
crates/fcmd-cli/    clap 解析 + 工具注册表 + 各工具实现
crates/fcmd-py/     PyO3 薄壳（无业务逻辑），产出 wheel 内的 _fcmd 扩展
python/fcmd/        Python 包：console script、python -m fcmd 与 api SDK
python/tests/       fcmd.api 的契约测试（stdlib unittest）
scripts/            CI 脚本、安装器、git 钩子（治理门禁在 fcmd check）
docs/               ADR / 规格书 / 开发、安装与发布指南
```

## 许可

MIT，见 [LICENSE](LICENSE)。