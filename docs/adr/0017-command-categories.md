# ADR 0017: 命令分类拆成仓库 / 文件 / 数据 / 计算 / 文本

Status: Implemented
Date: 2026-12-15
Related: `crates/fcmd-cli/src/registry.rs`、`crates/fcmd-cli/src/tools/builtin/list.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs`、[S0001](../specs/0001-cli-contract.md)、[S0005](../specs/0005-tool-contracts-governance.md)、[ADR 0012](0012-cli-output-contract.md)

## 背景

`fcmd` 不带子命令时打印分类索引（`crates/fcmd-cli/src/lib.rs:326`），`fcmd tools` 输出同一份
（`crates/fcmd-cli/src/tools/builtin/list.rs:64`）；`--json` 的 `category` 是稳定字段（S0001 第 56 行），
下游按它过滤工具清单。

现在只有四个分类，`dev` 一个装了 17 个工具（`crates/fcmd-cli/src/registry.rs:31`–`75`），
占 27 个子命令的 63%：文本 6 个、内置 4 个、图像 0 个。问题不是「名字不好」，而是
**同一个分类同时承担了四类互不相关的工作**：

| 实际在做的事 | 工具 | 共同点 |
| --- | --- | --- |
| 管仓库 | `adr` `git` `release` `toolchain` | 动的是仓库状态 |
| 动文件 | `path` `search` `rename` `diff` `which` | 动的是文件系统 |
| 转格式 | `json` `toml` `csv` `code` `hash` `id` | 动的是内容表示 |
| 算数值 | `math` `stat` `date` `conv` | 动的是数 |

工具是逐个长出来的（v0.4.3 一轮加了 11 个），每次新工具都「先塞开发」，分类没跟着长。
结果是索引第一屏 17 行、彼此无关的条目排在一起，分组失去了筛选作用；`--json` 的
`category:"dev"` 也无法表达「这是仓库命令还是格式命令」。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
| --- | --- | --- | --- | --- | --- |
| D1 | 拆分方案 | 按「对什么动手」拆成五个工具分类：仓库 / 文件 / 数据 / 计算 / 文本；`image` 保留为空占位，新增 `other` 兜底，`dev` 退场 | 拆完最大分组 6 个（文件），其余 4–5 个，一屏能看完；每个分类有唯一的工作对象，新工具放哪里不需要讨论 | ①只把 `git`/`adr`/`release`/`toolchain` 拎出去、`dev` 留 13 个：问题没解决；②二级分组（`dev/io`、`dev/format`）：`category` 变成路径、索引要引入层级，收益不抵复杂度；③按输入来源分（文件 / stdin / 字面量）：同一工具常三种都吃，分不动 | `crates/fcmd-cli/src/registry.rs` |
| D2 | 分类 id 与标题 | `repo` 仓库 / `file` 文件 / `data` 数据 / `calc` 计算 / `text` 文本 / `image` 图像 / `other` 其他 / `builtin` 内置 | id 是英文短词，与子命令的字符习惯一致；标题统一两字，索引里能对齐 | 拼音 id（`cangku`）不可读；泛化 id（`tools` / `misc`）会变出下一个「开发」；一个工具同时输出新旧两个分类，`--json` 无法判定唯一归属 | `registry.rs` 的 `id()` / `title()` |
| D3 | `dev` 怎么处理 | 直接退场：不再有 `dev` 这个 id，工具全量迁到新分类；`category` 字段的类型、位置与信封都不变 | 保留 `dev` 等于留一个「什么都装」的桶，半年后又会涨回来；分类集合是枚举而非自由字符串，留着没有兼容价值 | 保留 `dev` 作为「未分类」别名：一个工具两个分类，下游要写两套判断；`dev` 只留 1 个工具：为兼容留一个语义空洞 | `registry.rs` |
| D4 | 展示顺序 | 仓库 → 文件 → 数据 → 计算 → 文本 → 图像 → 其他 → 内置 | 按「从项目到内容」走：先管仓库，再动文件，再转格式，再算数值，再处理文本；内置是元命令，沿用 ADR 0012 的口径垫底 | 按工具数量排：每加一个工具就换位置；按 id 字母序：中文标题下看不出规律；把「计算」放最前：最常用的是文件与文本 | `Category::ALL` |
| D5 | 配色 | 仓库绿 32 / 文件蓝 34 / 数据黄 33 / 计算品红 35 / 文本青 36 / 图像亮品红 95 / 其他白 37 / 内置亮黑 90 | 仍是基础 16 色（`crates/fcmd-core/src/style.rs:34`），深浅主题都可读；八组要八个色，30–37 只剩六个可用（30 黑不可读、31 红留给错误），因此启用 90–97 段 | 256 色 / truecolor：SSH、CI、录屏不稳；两组复用同一色：分组靠颜色区分，复用等于没分 | `registry.rs` 的 `style()` |
| D6 | 漏登记兜底 | `Category::of` 未命中时归 `other`，并新增测试断言「没有任何真实工具落在 `other`」 | 索引不能因为漏登记少一行；兜底放进空分类，漏登一眼可见，而不是藏进某个真实分类 | 继续回落 `dev`：`dev` 已退场；回落到 `file`：漏登记看起来完全正常，问题被吃掉；`expect` panic：非测试代码禁用 | `crates/fcmd-cli/src/tools/builtin/list.rs` 的 `entries()` |
| D7 | 文档同步范围 | S0001 命令树表格 + 「命令分类与颜色」小节、S0005 的 `tools` 示例与顺序说明同轮改；ADR 0015 / 0016 正文里的 `Category::Dev` 不回改；ADR 0012 补一行指向本 ADR | 规格书记现状，必须与代码一致（H11）；ADR 记当时决策，回改会让「当时为什么这么定」失真 | 全仓替换历史 ADR 的旧分类名：追溯链被改写；只改代码不改规格：下一个人按 S0001 查分类会查到旧的 | `docs/specs/0001-cli-contract.md`、`docs/specs/0005-tool-contracts-governance.md`、`docs/adr/0012-cli-output-contract.md` |

## 不变量

- **I1 单一来源**：分类只由 `registry.rs` 的 `CATEGORIES` 决定；`fcmd tools`、`fcmd tools --json`
  与裸 `fcmd` 三处同源，不各写一份。
- **I2 id 只增不改**：已发布的分类 id 不改名、不复用；新增分类按 S2 走 ADR。
- **I3 空分类不渲染**：人读索引不打印空分组（`image` 当前就是这种）。
- **I4 内置垫底**：`Category::ALL` 最后一项必须是 `Builtin`。
- **I5 全量登记**：每个子命令都必须有分类，漏登记即测试失败。
- **I6 `other` 不承载工具**：任何真实工具都不得登记为 `Other`，由测试断言。
- **I7 16 色**：分类色只用基础 16 色，不引入 256 色 / truecolor。

## 方案

### 分类表

| id | 标题 | 颜色 | 顺序 | 工具数 | 工作对象 |
| --- | --- | --- | --- | --- | --- |
| `repo` | 仓库 | 32 绿 | 1 | 5 | 仓库本身：ADR、版本号、提交、发版、工具链 |
| `file` | 文件 | 34 蓝 | 2 | 6 | 文件系统对象：路径、查找、改名、差异、摘要 |
| `data` | 数据 | 33 黄 | 3 | 5 | 内容的表示：格式、编码、标识值 |
| `calc` | 计算 | 35 品红 | 4 | 4 | 数值与时间：表达式、统计、日期、单位 |
| `text` | 文本 | 36 青 | 5 | 4 | 文本内容：行、命名、正则、计数 |
| `image` | 图像 | 95 亮品红 | 6 | 0 | 图像处理（暂无工具） |
| `other` | 其他 | 37 白 | 7 | 0 | 兜底，只在漏登记时出现 |
| `builtin` | 内置 | 90 亮黑 | 8 | 5 | fcmd 自身的运转命令 |

### 工具归属

| 分类 | 工具 | 原分类 | 判定理由 |
| --- | --- | --- | --- |
| 仓库 | `adr` | 开发 | 读的是 `docs/adr`，属仓库治理 |
| 仓库 | `bump` | —（本 ADR 之后新增） | 只改版本落点，属仓库生命周期 |
| 仓库 | `git` | 开发 | 直接操作仓库 |
| 仓库 | `release` | 开发 | 发版是仓库生命周期的一步 |
| 仓库 | `toolchain` | 开发 | 按仓库画像体检外部命令 |
| 文件 | `search` | 开发 | 在目录树里找文件 |
| 文件 | `rename` | 开发 | 批量改文件名 |
| 文件 | `path` | 开发 | 路径运算，不读内容 |
| 文件 | `diff` | 开发 | 比较文件与目录 |
| 文件 | `hash` | 开发 | 默认输入是文件与目录批，产出是文件指纹 |
| 文件 | `which` | 开发 | 在 `PATH` 里定位可执行文件 |
| 数据 | `json` | 开发 | 格式校验与重排 |
| 数据 | `toml` | 开发 | 格式取值与校验 |
| 数据 | `csv` | 开发 | 表格数据与 JSON 互转 |
| 数据 | `code` | 文本 | Base64 / Hex / URL / HTML 编码转换 |
| 数据 | `id` | 开发 | 不读输入，产出标识值（UUID / 时间戳 / 随机串） |
| 计算 | `math` | 开发 | 表达式求值 |
| 计算 | `stat` | 文本 | 数值统计 |
| 计算 | `date` | 开发 | 日期算术 |
| 计算 | `conv` | 开发 | 单位换算 |
| 文本 | `text` | 文本 | 行排序 / 去重 / 大小写 |
| 文本 | `case` | 文本 | 命名风格转换 |
| 文本 | `regex` | 文本 | 正则匹配与替换 |
| 文本 | `wc` | 文本 | 行 / 词 / 字节计数 |
| 系统 | `taskk` | —（ADR 0035 新增分类） | 按命令名 / 端口 / PID 终止进程，属系统进程管理 |
| 系统 | `sysinfo` | —（本 ADR 之后新增） | 收集操作系统、CPU、内存、磁盘与开机时间，属只读系统信息 |
| 内置 | `doctor` | 内置 | 环境自检 |
| 内置 | `config` | 内置 | 改 fcmd 自身配置 |
| 内置 | `completions` | 内置 | 生成 fcmd 自己的补全 |
| 内置 | `info` | —（本 ADR 之后新增） | 按分类看带说明的清单 |
| 内置 | `tools` | 内置 | 索引自身 |

这张表是工具归属的唯一出处：本 ADR 之后新增的工具直接登记进来（`bump` → 仓库、`info` → 内置），
改归属必须改这张表。

### 人读效果

```text
fcmd 0.5.0 · Rust + Python 的命令行工具集

仓库
  adr        ADR 一览与落地校验（docs/adr）
  git        Git 仓库：初始化、提交、清理、推送、拉取
  release    发布新版本：预检、版本同步、说明骨架、门禁、提交、tag、推送
  toolchain  外部工具链体检：按仓库画像检查 make 目标需要的命令与版本

文件
  diff       文本文件 unified diff 与目录差异
  hash       计算摘要：文件、目录批量或标准输入
  …
```

补充（`46fccf3` / `690f955`）：索引随后改成「一个分类一行、名称平铺」，说明移到 `fcmd info`，
分组标签带 id（`仓库[repo]`）；分组顺序、配色与 `--json` 形状不变。当前形状以 S0001 为准。

`--json` 的形状不变，只有 `category` 的取值换了：

```json
{"ok":true,"tool":"tools","version":"0.5.0","data":{"tools":[{"name":"adr","category":"repo","about":"ADR 一览与落地校验（docs/adr）"}]}}
```

### 兼容与迁移

- `category` 的值集合从 4 个变 8 个，`dev` 不再出现。字段名、位置、信封字段与退出码全不变——
  这是「值集合变更」，不是字段变更，但确实会打断按 `"dev"` 过滤的脚本。
- 下游迁移：把 `category == "dev"` 换成白名单（`repo` / `file` / `data` / `calc`），或直接按工具名判断。
  发版时按 minor 升到 `0.5.0`，在 `docs/releases/v0.5.0.md` 写明迁移。
- 配置、持久化格式、分发面都不动；wheel 与独立二进制同源，无需额外迁移。
- 回滚：分类只影响展示与 `--json` 的一个字段，回滚等于还原 `registry.rs` 一张表 + S0001 一节。

### 边界与例外

- 单分类目标 4–6 个工具；某类涨到 8 个以上再评估二级拆分，本轮不预分。
- 归属有争议时按「工具的默认输入对象」判：`hash` 默认吃文件 → 文件；`id` 不读输入、只产值 → 数据。
- 新工具先定分类再合入；`other` 不作为过渡站（I5 / I6）。
- `tools --category <id>` 与 `info <分类>` 共用 `Category` 的 `ValueEnum`：值域就是分类 id，
  非法 id 由 clap 报用法错误（退出 2），不另写一套校验；点名空分类时文本留一行「（该分类暂无工具）」、
  `--json` 为空数组——过滤是用户点的名，静默空白看不出是「没工具」还是「命令坏了」。
- Cargo feature 裁剪后某分类为空 → 该分组不渲染，不需要额外分支（`image` 现在就是这条路）。

## 测试清单

- 单元（`crates/fcmd-cli/src/registry.rs`）：id 与标题唯一、`rank` 与 `ALL` 下标一致、`Builtin`
  垫底、每个子命令都有分类、`CATEGORIES` 无过期名称，外加新增的「无工具落在 `Other`」。
- 单元（`crates/fcmd-cli/src/tools/builtin/list.rs`）：分组顺序（仓库 < 文件 < … < 内置）、两格缩进、
  无色模式不带 ANSI、颜色断言（仓库 32 / 文件 34）。
- CLI E2E（`crates/fcmd-cli/tests/cli_e2e/main.rs`）：`tools --json` 抽查 `adr→repo`、`hash→file`、
  `json→data`、`math→calc`、`wc→text`、`doctor→builtin`；裸 `fcmd` 的 stderr 出现「仓库」；
  `tools --color always` 的分组顺序。
- 文档门禁：`make doc-lint` / `make constraint-check` / `make adr-check`。
- 手动：`cargo run -q -p fcmd-cli -- tools` 与 `--json` 各跑一遍，对照本 ADR 的归属表。

## 分期

| 期 | 内容 | 风险 |
| --- | --- | --- |
| **P0** | 分类枚举与登记表替换、展示顺序与配色、`other` 兜底、S0001 / S0005 同步、单测与 E2E | 低 |
| **P1** | `fcmd tools --category <id>` 过滤（脚本按分类取清单）；本轮不做，避免扩大 CLI 面 | 低 |

## 后果

- **正向**：一类一屏，按「要做什么」找工具（管仓库 / 动文件 / 转格式 / 算数值 / 处理文本）；
  `--json` 可按分类过滤；新工具有明确的落点，不再默认堆进一个桶。
- **负向**：`dev` 退场是一次对外的值变更，下游脚本要改一次；`hash`、`id` 这类跨界的工具要靠
  归属表定死，不能用「感觉像哪类」来判断。
- **风险与缓解**：边界漂移 → 归属表写进本 ADR，改归属必须改这张表；分类再膨胀 → 「8 个以上再拆」
  写进边界，先不预分。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
| --- | --- | --- | --- | --- |
| P0 | 已落地 | `crates/fcmd-cli/src/registry.rs`、`crates/fcmd-cli/src/tools/builtin/list.rs` | `crates/fcmd-cli/tests/cli_e2e/main.rs` | `90a27f0` |
| P1 | 已落地 | `crates/fcmd-cli/src/tools/builtin/list.rs`、`crates/fcmd-cli/src/lib.rs` | `crates/fcmd-cli/src/tools/builtin/list.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs` | `48459fa` |

## 交接（会话结束更新）

- 当前阶段：P0 / P1 全部落地，本 ADR 收口。
- 已完成：八个分类的枚举、id、标题与配色、`CATEGORIES` 迁移、展示顺序、`other` 兜底与
  `no_tool_falls_into_other` 断言、S0001 / S0005 / ADR 0012 同步、单测与 E2E 覆盖六个分类的抽样映射；
  后续新增的 `bump`（仓库）与 `info`（内置）已登记进归属表。P1 给 `tools` 加 `--category <id>`
  （值域复用 `Category` 的 `ValueEnum`，与 `info` 的位置参数同一套 id），文本与 `--json` 同源过滤，
  空分类留提示 / 空数组，S0001、S0005 与 README 同轮更新，单测与 E2E 覆盖过滤、空分类、非法 id（退出 2）。
- 下一步：发版时按 minor 升 `0.5.0`，在 `docs/releases/v0.5.0.md` 写 `category` 迁移（`dev` → 新 id）。
- 已知坑：分类 id 是契约，只增不改；`other` 不得承载真实工具（测试会红）；断言分组顺序要用
  「加粗 + 分类色 + 标题」定位分组头，否则会命中工具说明里的同名文字（`diff` 的说明里就有「文本」）；
  `tools --category` 与 `info <分类>` 的可选值都来自 `Category::ALL`，加分类只改 `registry.rs`，
  不要在 clap 参数上另写取值列表。
