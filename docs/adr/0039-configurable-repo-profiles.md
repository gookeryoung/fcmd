# ADR 0039: 仓库画像外置到 $FCMD_HOME/profiles 配置

Status: Implemented
Date: 2026-12-17
Related: `crates/fcmd-cli/src/tools/repo_profile.rs`、`crates/fcmd-cli/src/tools/repo/release/{version,mod,status}.rs`、`crates/fcmd-cli/src/tools/repo/toolchain/{mod,profiles,manifest}.rs`、[ADR 0004](0004-config-file-toml-schema.md)、[ADR 0038](0038-release-installer-assets-and-wslman.md)、[S0001](../specs/0001-cli-contract.md)、[S0005](../specs/0005-tool-contracts-governance.md)

## 背景

ADR 0038 让 `release` 支持 wslman 安装包画像后，仓库画像虽然已经抽成 `ProfileDef` / `RepoProfile`，但配置数据仍写死在 Rust 源码里：

- **release 画像整份硬编码**：`ProfileDef` 与 `InstallerDef` 的字段全是 `&'static str` / `&'static [..]`（`crates/fcmd-cli/src/tools/repo/release/version.rs:5-36`），三份画像 `FCMD` / `SPEEDA` / `WSLMAN` 是常量（`version.rs:71-216`），`detect_profile` 再按 `RepoProfile` 枚举写死分发（`version.rs:218-228`）。wslman 的门禁 context、产物模板、体积上限、打包 / 自检脚本命令都在 `version.rs:179-215`，改一个安装包名或脚本路径就要改 fcmd 源码并重新发版。
- **画像识别写死三种布局**：`RepoProfile` 是只有三个变体的枚举（`crates/fcmd-cli/src/tools/repo_profile.rs:10-17`），`detect` 里写死路径与包名前缀判断（`repo_profile.rs:41-69`）；新增仓库只能加枚举分支。
- **toolchain 画像同样硬编码**：`SPEEDA_SPECS` / `FCMD_SPECS` / `WSLMAN_SPECS` 是 Rust 常量（`crates/fcmd-cli/src/tools/repo/toolchain/profiles.rs`），`--profile` 是固定枚举（`toolchain/mod.rs:63-73`），`resolve` 写死 `Profile::Fcmd/Speeda/Wslman` 分发（`toolchain/mod.rs:542-555`）。仓库自带的 `toolchain.toml` 只能声明 `cmd` / `env` / `dir` 三类检查，覆盖不了内置画像里的 `bash`、`cargo-clippy`、`msvc`、`webview2`、`nsis-cache` 等检查。
- **仍有按画像 id 的分支**：`release/mod.rs:1312-1343` 的 `next_steps` 直接 `match (profile.id, stage)` 给 speeda / wslman 写专属提示，新增画像又会漏。
- **配置系统的边界**：ADR 0004 D2 把 `$FCMD_HOME/config.toml` 限定为三个顶层扁平键，D6 的逐行编辑器不支持嵌套表与数组；把整份画像塞进 `config.toml` 需要重写编辑与校验路径，且会让全局开关文件膨胀。

目标：画像中的配置数据（版本落点、本地门禁命令、CNB 门禁 context、安装包目录 / 清单 / 体积上限 / 产物模板 / 打包与自检钩子、工具链检查清单、收尾提示）不再硬编码在 Rust 中；用户可以把这些内容放进 `~/.fcmd`（`$FCMD_HOME`）下的配置文件，覆盖或新增画像，同时保持零配置时 fcmd / speeda / wslman 的行为不变。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | 配置落点 | 画像放在 `$FCMD_HOME/profiles/<id>.toml`（默认 `~/.fcmd/profiles/`），与 `config.toml` 分开；`config.toml` 保持 ADR 0004 的三键扁平 schema 不变 | 画像包含嵌套表与数组（版本落点、命令数组、安装包段），独立文件可手写、可备份、可单文件覆盖；不触碰 ADR 0004 的逐行编辑器；仍在 `~/.fcmd` 配置目录内 | 嵌套 `[profiles.<id>]` 写进 `config.toml`：逐行编辑器无法安全处理表 / 数组，且改全局开关要重写大文件；画像写进仓库内：每台机器的门禁 / 脚本差异不该进项目仓库（仓库已有 `toolchain.toml` 保持原职责） | `crates/fcmd-cli/src/tools/repo_profile.rs` |
| D2 | 单一 schema 与内置默认 | 定义一份 owned 的 `ProfileDoc` TOML schema；内置 fcmd / speeda / wslman 改成内嵌 TOML 资源（`include_str!`），与用户文件走同一解析、校验与运行期模型；Rust 只保留通用加载 / 执行逻辑 | 内置画像也是数据，新增字段只改 schema 与 TOML；内置与用户覆盖不会出现两套解析口径；`toml` / `serde` 已是现有依赖，不新增依赖 | 保留三份 Rust 常量并只给用户加覆盖：仍有两套结构，字段漂移测试成本高；把所有画像删掉强制用户自备：破坏零配置体验 | `crates/fcmd-cli/src/tools/repo_profile.rs`、`crates/fcmd-cli/src/tools/repo/release/version.rs` |
| D3 | 覆盖语义 | 文件名（去 `.toml`）即画像 id；用户文件与内置同 id 时整份替换内置画像，不做字段级合并 | 整份替换结果可预测、可直接复制内置文件修改；字段级合并会让「删掉一个门禁」无法表达 | 字段级 merge：删除 / 清空数组语义含糊；追加合并：无法覆盖错误默认值 | `crates/fcmd-cli/src/tools/repo_profile.rs` |
| D4 | release 数据模型 | `[release]` 承载 `readme` / `tag_supported` / `publishes_pypi` / `gates` / `push_gates` / `tag_gates` / `next_steps`；`[[release.target]]` 用 `kind`（取值 workspace / package / json / lock-packages / version-tag）；`[release.installer]` 承载现有 `InstallerDef` 全部字段（`dir` / `manifest` / `max_size` / `max_size_contains` / `files` / `package` / `artifacts`） | 与现有 `ProfileDef` / `TargetDef` / `InstallerDef` 一一对应；`next_steps` 移出 `match profile.id`，可选 `{notes_rel}` 占位；未知字段仍 `deny_unknown_fields` | 把字段拆成更多自由脚本：把校验逻辑推迟到运行期，丢失现有结构化校验；保留 `next_steps` 按 id 分支：新画像仍要改 Rust | `crates/fcmd-cli/src/tools/repo/release/version.rs`、`crates/fcmd-cli/src/tools/repo/release/mod.rs` |
| D5 | toolchain 数据模型 | 画像文件顶层 `[[tool]]` 复用 `toolchain.toml` 字段（`id` / `min` / `scope` / `optional` / `why` / `fix` / `os` / `env` / `dir`），新增 `kind`（取值 cmd / bash / cargo-clippy / powershell / python / env / git-remote / msvc / webview2 / sevenzip / nsis-cache / dir / oras），缺省 `cmd`；一份画像可只写 `[release]` 或只写 `[[tool]]`，消费方缺对应段时报 `profile.unsupported`（退 3） | 内置检查全部可外置；旧 `toolchain.toml` 继续合法；`scope` 缺省 core、`os` 缺省 any 保持现有默认 | 新建一套 toolchain schema：与 `toolchain.toml` 重复；把特殊检查（MSVC / WebView2 / NSIS）去掉：现有三仓库体检能力回退 | `crates/fcmd-cli/src/tools/repo/toolchain/{mod,manifest,profiles}.rs` |
| D6 | 选择与优先级 | 显式 `--profile <id>` > 内置自动识别（fcmd / speeda / wslman，按 D3 同 id 会加载用户覆盖）> 仓库 `<root>/toolchain.toml`（仅 toolchain）；`release` 新增可选 `--profile`；`toolchain --profile` 由固定枚举改为字符串，保留 `auto` 语义。P0 自定义画像用 `--profile` 指定；P1 增加声明式 `detect` 让自定义画像可自动识别 | 不改内置自动识别即可让用户覆盖 wslman 等已有画像；自定义画像显式选择无歧义；`--profile <内置名>` 旧用法保持兼容 | P0 就做通用 detect DSL：规则优先级与冲突处理复杂，先把数据外置切干净；保留 `toolchain --profile` 枚举：新 id 无法选择 | `crates/fcmd-cli/src/tools/repo/release/mod.rs`、`crates/fcmd-cli/src/tools/repo/toolchain/mod.rs`、`crates/fcmd-cli/src/tools/repo_profile.rs` |
| D7 | 错误与隔离 | 画像文件解析 / 校验失败、未知画像 id、画像缺消费段一律退 3，错误码分别为 `profile.invalid`、`profile.unknown`、`profile.unsupported`，`profile.invalid` 消息带文件路径与具体字段；用户文件坏了不得静默回退内置；加载只读 `ctx.home/profiles`，不回显文件全文；测试用临时 `FCMD_HOME` | 沿用 ADR 0004 D3/D5 的「坏配置必须显式报错」；H7 要求不读写真实 `~/.fcmd`；避免把用户文件内容打到日志 | 忽略坏画像只用内置：用户以为覆盖生效；退 4：同为配置数据错误，与 `config.invalid-toml` 保持退 3 一致 | `crates/fcmd-cli/src/tools/repo_profile.rs` |
| D8 | 诊断与契约同步 | P0 在 `docs/releasing.md` / release skill 记录目录与示例；P1 增加 `fcmd config profile list` / `show <id>` / `init <id>`（`init` 把内置画像导出到 `~/.fcmd/profiles/<id>.toml` 供修改）。同轮更新 S0001 / S0005；`config.toml` 契约不变，S0002 不变 | 用户需要可发现入口才能从硬编码迁移到配置；导出内置文件时可保留注释；新增子命令属于 CLI 契约，按 H11 同轮落文档 | 只能手抄示例：可用性差、易拼错字段；让 `release` 自带 `--print-profile`：职责分散在多个工具 | `crates/fcmd-cli/src/tools/builtin/config.rs`、`docs/specs/0001-cli-contract.md`、`docs/specs/0005-tool-contracts-governance.md` |

## 不变量

- **I1 零配置兼容**：`$FCMD_HOME/profiles/` 不存在或为空时，`fcmd` / `speeda` / `wslman` 三个内置画像解析出的版本落点、门禁、安装包配置、toolchain 检查项与 ADR 0038 落地后的行为完全一致。
- **I2 画像数据不在 Rust 分支里**：release / toolchain 不再按画像 id 硬编码配置字段或收尾提示；Rust 只保留 schema、校验与通用执行逻辑，内置画像也由同一份 TOML schema 加载。
- **I3 同名整份覆盖**：用户 `$FCMD_HOME/profiles/<id>.toml` 与内置同 id 时替换整份内置画像，不发生隐式字段合并。
- **I4 坏配置显式失败**：未知字段、非法 `kind`、缺失必填字段等一律退 3（`profile.invalid`）并带文件路径；不得静默忽略或回退内置；未知 id 退 3（`profile.unknown`）；画像缺消费段退 3（`profile.unsupported`）。
- **I5 `config.toml` 契约不变**：画像不写入 `config.toml`，ADR 0004 的三键扁平 schema 与逐行编辑器不变。
- **I6 测试隔离**：画像加载只从 `ctx.home/profiles` 读取；单元与 E2E 使用临时 `FCMD_HOME`，不读写真实 `~/.fcmd`。
- **I7 命令是参数数组**：`gates` / `package` / `artifacts` / `push_gates` / `tag_gates` 只接受 argv 数组，不经过 shell 解释；空数组与空字符串在校验期拒绝。

## 方案

### 目录与加载

```text
$FCMD_HOME/                  # 缺省 ~/.fcmd
├── config.toml              # 保持 ADR 0004：output / color / quiet 三键
└── profiles/
    ├── fcmd.toml            # 可选：覆盖内置 fcmd
    ├── speeda.toml          # 可选：覆盖内置 speeda
    ├── wslman.toml          # 可选：覆盖内置 wslman
    └── <id>.toml            # 新增自定义画像，需 --profile <id>（P0）
```

- 内置 TOML 放在 `crates/fcmd-cli/src/tools/repo/profiles/`（`fcmd.toml` / `speeda.toml` / `wslman.toml`），编译期 `include_str!` 嵌入；运行期扫描 `ctx.home/profiles/*.toml`，按文件名 stem 得到 id 并覆盖同 id 内置画像。
- 画像是用户机器上的配置，不写入项目仓库；仓库自带的 `toolchain.toml` 仍按原优先级工作。
- 加载错误全部带 `<路径>: <字段/原因>`；`profiles/` 目录不存在视为空，不报错。

### 画像 schema 示例（wslman）

```toml
# ~/.fcmd/profiles/wslman.toml（文件名即画像 id）
schema_version = 2                # 当前 schema；缺省按 1（P2 起支持 2）
# repos = ["~/Dev/wslman"]        # 可选（需 schema_version = 2）：按仓库路径映射，优先于 [detect]
title = "Tauri 桌面 + Windows 安装包（NSIS / 便携 zip）"

[release]
readme = ""                      # 缺省 / 空串表示不检查 README
tag_supported = true
publishes_pypi = false
gates = [
  ["cargo", "fmt", "--all", "--", "--check"],
  ["cargo", "clippy", "--workspace", "--all-targets", "--", "-D", "warnings"],
  ["cargo", "test", "--workspace"],
]
push_gates = [
  "governance · 文档 / ADR / 约束",
  "rust · fmt / clippy / test",
  "ui · svelte-check / build / 体积",
  "audit · 依赖漏洞（OSV）",
]
tag_gates = ["release-check · 只读"]

[[release.target]]
kind = "workspace"
path = "Cargo.toml"

[[release.target]]
kind = "package"
path = "apps/desktop/src-tauri/Cargo.toml"

[[release.target]]
kind = "json"
path = "apps/desktop/package.json"

[[release.target]]
kind = "json"
path = "apps/desktop/src-tauri/tauri.conf.json"

[[release.target]]
kind = "lock-packages"
path = "Cargo.lock"
names = ["wslman-cli", "wslman-core"]

[[release.target]]
kind = "lock-packages"
path = "apps/desktop/src-tauri/Cargo.lock"
names = ["wslman-core", "wslman-desktop"]

[release.installer]
dir = "release"
manifest = "SHA256SUMS{arch_suffix}.txt"
max_size = 10485760
max_size_contains = "-setup"
files = [
  "WSLMan_{version}_{arch}-setup.exe",
  "WSLMan_{version}_{arch}-portable.zip",
]
package = ["pwsh", "-NoProfile", "-File", "scripts/package.ps1"]
artifacts = ["pwsh", "-NoProfile", "-File", "scripts/verify-artifacts.ps1"]

[release.next_steps]
plan = ["fcmd release --root <wslman> --apply"]
publish = [
  "若 {notes_rel} 有改动，按发布说明补一次提交",
  "fcmd release --root <wslman> --status 复核 Release 安装包附件",
]
apply = [
  "若 {notes_rel} 还是草稿或骨架，按需补写后再提交",
  "安装 / 卸载冒烟仍是人工卡点（docs/releasing.md §5）",
  "fcmd release --root <wslman> --status 复核 Release 安装包附件",
]

[[tool]]
id = "cargo"
kind = "cmd"
scope = "core"
optional = false
os = "any"
min = "1.90"
pin = "1.100.0"
why = "workspace 构建 / fmt / clippy / test"
fix = "bash scripts/install-rust.sh（或 rustup）"

[[tool]]
id = "msvc"
kind = "msvc"
scope = "build"
optional = false
os = "windows"
why = "Rust msvc target 的链接器"
fix = "winget install --id Microsoft.VisualStudio.2022.BuildTools -e"
```

- `[[release.target]]` 的 `kind` 与现有 `TargetDef` 一一对应：`workspace`（`[workspace.package]`）、`package`（`[package]`）、`json`（`version` 字段）、`lock-packages`（`path` + `names` + `optional`，缺省 false）、`version-tag`（`v<version>` 文本替换）。
- `[release.installer]` 全部现有字段一一保留，体积上限单位是字节；`files` 与 `manifest` 支持 `{version}` / `{arch}` / `{arch_suffix}`（x64 后缀为空，其余 `-<arch>`，见 ADR 0038 P2）。
- `[release.next_steps]` 三键均可省略；占位 `{notes_rel}` 替换为当前发布说明相对路径；省略时使用通用兜底提示（不再按画像 id 分支）。
- `[[tool]]` 缺省 `kind = "cmd"`、`scope = "core"`、`os = "any"`；`kind = "cmd"` 可用 `min` / `pin`，`kind = "dir"` 需 `dir`，`kind = "env"` 无需其他字段；旧 `toolchain.toml` 的 `env = true` / `dir = "..."` 写法继续兼容并映射到对应 `kind`。

### CLI 与优先级

- `fcmd release --profile <id>`：可选参数，缺省自动识别；与 `--root` 并存。自动识别内置三画像的逻辑保持不变，返回的 id 若被用户同名文件覆盖，则使用覆盖后的配置。
- `fcmd toolchain --profile <id>`：参数从枚举改为字符串；`auto` 仍是自动识别，其余按画像 id 查找，未找到报 `profile.unknown`（退 3）。
- 优先级：`toolchain --manifest` > `--profile` > 内置自动识别 > 仓库 `<root>/toolchain.toml`；`release` 为 `--profile` > 内置自动识别。
- P1 支持画像文件内的声明式 `[detect]`：`all = [...]`（全部路径存在）/ `any = [...]`（任一存在）/ `none = [...]`（全部不存在）/ `package_prefix = { path, value }`（该 Cargo.toml 的 `[package].name` 以 `value` 开头）；`[detect]` 至少一条规则，路径必须是仓库内相对路径（拒绝绝对路径与 `..`）。用户画像 `[detect]` 命中优先于内置三仓库布局；多个用户画像同时命中报 `profile.ambiguous`（退 3，列出 id），显式 `--profile` 不受冲突影响。
- P2 增加顶层 `repos = ["绝对路径或 ~/…"]` 按仓库路径映射画像（`~` 展开为用户目录 `USERPROFILE` / `HOME`，路径经规范化后与仓库根精确比对；`repos` 仅用户画像生效且要求 `schema_version = 2`）。自动识别优先级：显式 `--profile` > 用户 `repos` 路径映射 > 用户 `[detect]` > 内置三仓库布局；多个用户画像的 `repos` 同时命中同一路径报 `profile.ambiguous`（退 3，列出 id 并提示用 `--profile` 或收窄 `repos`）。
- P2 schema 演进：顶层 `schema_version` 缺省按 1 处理，当前支持最高为 2（内置三画像写 `schema_version = 2`）；`0` 或 `> 2` 报 `profile.invalid`（退 3），后者提示升级 fcmd；`repos` 写在 schema 1 上报 `profile.invalid` 并提示加 `schema_version = 2`；其余 `profile.invalid` 提示用 `fcmd config profile show <id>` 对照内置示例、备份后用 `fcmd config profile init <id> --force` 重新导出。
- 画像管理：`fcmd config profile list` / `show <id>` / `init <id> [--force]`；`init` 只导出内置画像，目标已存在默认报 `profile.exists`（退 3），`--force` 覆盖；`show` 优先展示用户覆盖文件，否则内嵌 TOML；`doctor` 新增 `profiles` 检查项（坏画像 `ok:false`）。

### 兼容与迁移

- 零配置行为不变；内置画像的 TOML 内容按现有 `FCMD` / `SPEEDA` / `WSLMAN` 与 toolchain 清单逐项迁移，并用测试锁定关键字段。
- `toolchain --profile fcmd|speeda|wslman|auto` 旧调用继续有效；`release` 仅新增可选参数。
- `config.toml` 与 `toolchain.toml` 无需迁移；旧 `toolchain.toml` 仍可被 `--manifest` 或自动发现使用。
- 回滚：删除新增画像文件 / 移除用户覆盖文件即可回退内置行为。

### 边界与例外

- 画像文件属于用户本机配置，信任级别等同用户手动执行命令；`package` / `artifacts` 钩子仍只在既有 `--apply` / `--publish` 授权路径调用。
- 覆盖内置画像时必须在文件中给出完整 `[release]`（或 `[[tool]]`）配置，不做字段补全；需要对照默认值用 P1 的 `fcmd config profile init <id>` 导出后修改（已存在退 3 `profile.exists`，`--force` 覆盖）。
- `doctor` / `config` 在坏 `config.toml` 时仍可用；坏画像只影响 `release` / `toolchain` 与 `config profile list/show`，`config profile init` 不加载目录仍可导出；`doctor` 的 `profiles` 项显式报告 `ok:false`。
- 非 Windows 上使用含 Windows 专属 `[[tool]]` / 安装包钩子的画像，仍按现有 `os` 过滤与 `--apply` 预检规则处理，不在加载期额外拦截。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| 单元 | 内嵌 TOML 解析出的 fcmd / speeda / wslman 画像与现有字段逐项一致；用户同 id 整份覆盖；未知字段 / 非法 kind / 空命令退 `profile.invalid`；未知 id 退 `profile.unknown`；`next_steps` 占位替换 | `crates/fcmd-cli/src/tools/repo/release/tests.rs`、`crates/fcmd-cli/src/tools/repo_profile.rs` |
| 单元 | `[[tool]]` 新 `kind` 全部映射；旧 `toolchain.toml` 兼容；profile 缺对应段报 `profile.unsupported` | `crates/fcmd-cli/src/tools/repo/toolchain/tests.rs` |
| CLI E2E（临时 `FCMD_HOME`） | 用户 `~/.fcmd/profiles/wslman.toml` 覆盖门禁 / 安装包产物名后，`release --check` / `--status` 使用新值；自定义画像 `--profile` 在 release / toolchain 生效；坏画像退 3；无 profiles 目录时原行为不变 | `crates/fcmd-cli/tests/cli_e2e/release.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs` |
| 单元 / CLI E2E（P1） | `[detect]` 解析与校验、用户优先内置、`package_prefix`、多用户冲突 `profile.ambiguous`；`config profile init/list/show` 导出 / 覆盖保护 / 未知 id / 坏画像；`doctor --json` 的 `profiles` 项；`[detect]` 驱动 release / toolchain 自动识别 | `crates/fcmd-cli/src/tools/repo_profile.rs`、`crates/fcmd-cli/tests/cli_e2e/profiles.rs` |
| 单元 / CLI E2E（P2） | `schema_version` 缺省 1 / 当前 2 / 0 与过高报 `profile.invalid` 及迁移提示；`repos` 需 schema 2、拒绝相对路径、`~` 展开；`repos` 优先于 `[detect]` 与内置布局；多画像 `repos` 冲突 `profile.ambiguous`；`config profile list` 输出 `schema_version` / `repos` | `crates/fcmd-cli/src/tools/repo_profile.rs`、`crates/fcmd-cli/tests/cli_e2e/profiles.rs` |
| 手动验证 | 把内置 wslman 画像导出到临时 `FCMD_HOME/profiles/wslman.toml` 后修改一条门禁 context，跑 `fcmd release --root <wslman> --check` 验证生效 | 发版前清单 |
| 门禁 | `make doc-lint`、`make adr-check`、`make check`；P1 涉及 `config` 子命令时补 S0001 / S0005 契约 | 仓库门禁 |

## 分期

| 期 | 内容 | 风险 |
|---|---|---|
| **P0** | 画像 TOML schema 与加载器；内置三画像改成内嵌 TOML；release / toolchain 改用 owned 画像模型；`release --profile` 与 `toolchain --profile <id>`；移除 `next_steps` 按 id 分支；单测与 E2E；更新 S0001 / S0005 / `docs/releasing.md` / release skill | 中：`ProfileDef` 由静态借用改成 owned，会触碰 release / toolchain 多处签名；S0005 已接近 32 KB 上限，需压缩或拆节 |
| **P1** | 声明式 `[detect]` 与冲突报错；`fcmd config profile list/show/init`；`doctor` 报告画像配置状态 | 中：detect 规则冲突与优先级需用测试锁定；`init` 写用户目录须遵守显式命令才写盘 |
| **P2** | 按仓库路径映射画像（如 `~/.fcmd/profiles/` 之外的用户级 repo → profile 覆盖）；schema 演进 / 迁移提示 | 低 |

## 后果

- **正向**：wslman 等仓库的门禁名、安装包模板、脚本路径、toolchain 检查项都可在 `~/.fcmd/profiles/` 修改，无需重编译 fcmd；新增同类仓库只需增加一份 TOML 并用 `--profile` 选择（P1 后可自动识别）；`release` / `toolchain` 共享同一画像来源，不会各写一套。
- **负向**：画像字段增多，TOML schema 本身成为需要维护的契约；用户覆盖内置画像后行为与文档默认值可能不同，需要错误信息与导出命令辅助定位。
- **风险与缓解**：用户画像把命令数组写错 / 引用不存在脚本 → 保持现有预检与 `release.precondition-failed` 拦截并在校验期拒绝空数组；恶意或误配覆盖内置画像 → 画像只来自 `$FCMD_HOME/profiles`（用户自己的目录），不读仓库内画像文件，且写盘命令仅 `config profile init` 显式触发。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P0 | 已落地 | `crates/fcmd-cli/src/tools/repo_profile.rs`、`crates/fcmd-cli/src/tools/repo/release/`、`crates/fcmd-cli/src/tools/repo/toolchain/`、`crates/fcmd-cli/src/tools/repo/profiles/` | `crates/fcmd-cli/src/tools/repo/release/tests.rs`、`crates/fcmd-cli/src/tools/repo/toolchain/tests.rs`、`crates/fcmd-cli/src/tools/repo_profile.rs`、`crates/fcmd-cli/tests/cli_e2e/release.rs`、`crates/fcmd-cli/tests/cli_e2e/toolchain.rs` | 3072283 |
| P1 | 已落地 | `crates/fcmd-cli/src/tools/repo_profile.rs`、`crates/fcmd-cli/src/tools/builtin/config.rs`、`crates/fcmd-cli/src/tools/builtin/doctor.rs`、`crates/fcmd-cli/src/tools/repo/toolchain/mod.rs` | `crates/fcmd-cli/src/tools/repo_profile.rs`、`crates/fcmd-cli/tests/cli_e2e/profiles.rs` | 1033f77 |
| P2 | 已落地 | `crates/fcmd-cli/src/tools/repo_profile.rs`、`crates/fcmd-cli/src/tools/builtin/config.rs`、`crates/fcmd-cli/src/tools/repo/profiles/` | `crates/fcmd-cli/src/tools/repo_profile.rs`、`crates/fcmd-cli/tests/cli_e2e/profiles.rs` | 8d58d01 |

## 交接（会话结束更新）

- 当前阶段：P0 / P1 / P2 均已落地（`Status: Implemented`）
- 已完成：P0 画像 TOML schema、内嵌三画像、owned 模型、`--profile`、`next_steps` 配置化；P1 声明式 `[detect]`（`all`/`any`/`none`/`package_prefix`）与 `profile.ambiguous`、`config profile list/show/init [--force]`、`doctor` 的 `profiles` 检查、单测与 E2E、S0001 / S0005 / `docs/releasing.md` / release skill 同步
- 已完成 P2：画像顶层 `schema_version`（缺省 1，当前 2）与用户画像 `repos` 路径映射（绝对路径 / `~/`，`~` 展开为用户目录，规范化后精确匹配）；`detect_auto` 优先级改为用户 `repos`（冲突 `profile.ambiguous`）> 用户 `[detect]` > 内置布局；schema 过高 / 旧 schema 用 `repos` / 其它坏配置给出迁移提示；内置三画像加 `schema_version = 2`；`config profile list` JSON 增加 `schema_version` 与 `repos`，文本列表显示 `repos:N`；单测与 E2E 覆盖
- 下一步：后续如新增 schema 字段，提升 `PROFILE_SCHEMA_VERSION` 并在 `validate_repo_paths` / `parse_profile` 加迁移分支；S0005 已贴近 32 KB 上限（32735 字节），再扩契约前先压缩或拆节
- 已知坑：S0005 仍贴近 32 KB 上限（32735 字节），再扩契约前先拆节；画像文件同名覆盖是整份替换，覆盖内置画像时缺对应段会按 `profile.unsupported` 报错；所有测试必须用临时 `FCMD_HOME`，不能读开发机真实 `~/.fcmd`；`repos` 的 `~` 展开读 `USERPROFILE` / `HOME`，E2E 测试用绝对路径避免触碰真实用户目录