# S0005 治理与发布工具契约

规格编号：S0005
来源代码：`crates/fcmd-cli/src/tools/{builtin,repo}`（doctor/config/completions/list/info/schema；adr/check/bump/release/toolchain）
最后核对：2026-12-17
相关 ADR：[0004](../adr/0004-config-file-toml-schema.md)、[0015](../adr/0015-adr-command-and-check.md)、[0016](../adr/0016-release-command.md)、[0019](../adr/0019-dry-run-apply-convention.md)、[0018](../adr/0018-check-failed-exit-code.md)、[0020](../adr/0020-check-command.md)、[0021](../adr/0021-pypi-single-writer.md)、[0022](../adr/0022-windows-cross-compile.md)、[0027](../adr/0027-portable-machine-output.md)、[0028](../adr/0028-error-self-correction.md)、[0030](../adr/0030-env-tool-and-wsl-config-writes.md)、[0037](../adr/0037-release-end-to-end-gates.md)、[0038](../adr/0038-release-installer-assets-and-wslman.md)、[0039](../adr/0039-configurable-repo-profiles.md)
相关约束：H5、H6、H7

> 本规格是 [S0001](0001-cli-contract.md) 的工具级 `data` 契约拆分。
> 命令树、全局开关、退出码与 JSON 信封以 S0001 为准，本文件不重复定义。
> JSON 中语义为路径的字段与输出编码按 S0001「路径字段与编码」执行（`/` 分隔、相对路径去前导 `./`）；文本模式保持平台显示。

### `doctor`

```json
{"runtime":"python","version":"0.1.0","checks":[{"name":"home","ok":true,"detail":"C:\\Users\\x\\.fcmd（可写）"}],"failed":0}
```

- `runtime`：`native` 或 `python`；
- `checks` 含 `config` 与 `profiles` 项：配置 / 画像不可解析时 `ok:false`，但 `doctor` 本身仍能运行；
- `failed`：未通过项数量；`--advisory` 时不改变退出码。

### `adr`

`adr` 管理 `docs/adr`：默认是只读视图，`check` 做落地校验，`init` / `new` 负责建目录骨架与起草。只读 `docs/adr/*.md` 与文件系统，不调 git、不联网；写入只发生在 `init` / `new`。

```json
{"ok":true,"tool":"adr","version":"0.5.0","data":{"adr_dir":"docs/adr","summary":{"adrs":15,"phases":24,"landed":18,"dropped":0,"in_progress":0,"not_started":6},"adrs":[{"file":"0011-release-only-on-cnb.md","number":"0011","title":"发版只走 CNB…","status":"Accepted","counts":{"landed":3,"dropped":0,"in_progress":1,"not_started":0},"phases":[{"id":"P1","state":"in_progress","code":"crates/fcmd-py","test":"—","commit":"—"}]}],"skipped":[]}}
```

- `--root` 默认 `.`，`--dir` 默认 `<root>/docs/adr`；代码落点相对 `--root` 解析，`\` 归一成 `/`；
- 视图的 `--json` 始终全量（`--all` 只影响文本）；`state` 是稳定 id：`landed` / `dropped` / `in_progress` / `not_started`；
- 校验通过时 `data` 为 `{"adr_dir":…,"checked":{"adrs":15,"phases":24,"landed":18},"problems":[],"warnings":[…]}`；
- 校验不通过时退出 5、`error.kind="check_failed"`，`error.details[]` 每项为 `{"level":"error|warn","rule":"…","file":"docs/adr/…","phase":"P1","message":"…"}`；`phase` 只在该条明确对应某期时出现，`rule` 稳定、文案可变；
- `rule` 取值：`file-name` / `number-duplicate` / `title-number-mismatch` / `status-missing` / `status-invalid` / `status-retired` / `landing-missing` / `landing-header` / `landing-empty` / `state-invalid` / `code-path-absent` / `code-path-missing` / `commit-empty` / `implemented-in-progress` / `handover-missing` / `handover-field` / `accepted-all-landed` / `proposed-has-landed`；
- 目录不存在退出 3；只有警告退出 0；单份格式异常在视图里只跳过，并提示跑 `check`；
- 错误码：`adr.missing-dir`、`adr.invalid-dir`、`adr.check-failed`、`adr.invalid-utf8`、`adr.invalid-slug`、`adr.invalid-date`、`adr.file-exists`、`adr.write-failed`、`adr.number-exhausted`；
- 文本模式下校验明细走 stderr、摘要走 stdout，`--quiet` 仍能看到明细。

`fcmd adr init [--root DIR] [--dir DIR] [--force]` 建目录并写入 `TEMPLATE.md` 与 `README.md`；已存在则保留（`--force` 才覆盖），重复跑幂等、退出 0。

```json
{"ok":true,"tool":"adr","version":"0.5.0","data":{"adr_dir":"docs/adr","created":["docs/adr/TEMPLATE.md","docs/adr/README.md"],"kept":[]}}
```

`fcmd adr new <slug> [--root DIR] [--dir DIR] [--title TEXT] [--date YYYY-MM-DD]` 取现有最大编号 +1 落一份草稿：正文取目录里的 `TEMPLATE.md`（没有或为空时用内置模板），标题缺省把 slug 的短横线换成空格，`Date` 行只在给了 `--date` 时写。

```json
{"ok":true,"tool":"adr","version":"0.5.0","data":{"adr_dir":"docs/adr","file":"docs/adr/0018-release-command.md","number":"0018","title":"release command","date":"2026-12-15"}}
```

- `slug` 只允许小写字母、数字与单个短横线（`release-command`），非法退出 4；`--date` 只校验 `YYYY-MM-DD` 的形状与月日范围；
- `--dir` 不存在退出 3（提示先跑 `init`），目标文件已存在也退出 3；
- 无 `date` 时 `data` 里不出现该字段；`created` / `kept` 都相对 `--root` 展示。

### `check`

`check` 是仓库治理门禁：文档质量 + 硬约束台账 + 版本单源 + ADR 落地表 + 文档命令引用。只读、只报不改（没有 `--fix`）；默认五项都跑。

```text
fcmd check [--root DIR] [docs|constraints|version|adr|commands]
```

```json
{"ok":true,"tool":"check","version":"0.5.0","data":{"root":".","checks":[{"id":"docs","checked":43,"problems":0},{"id":"constraints","checked":12,"problems":0},{"id":"version","checked":5,"problems":0},{"id":"adr","checked":20,"problems":0},{"id":"commands","checked":17,"problems":0}],"problems":[],"warnings":[]}}
```

- `--root` 默认 `.`；不是目录退出 3；
- `checks[].id` 稳定：`docs` / `constraints` / `version` / `adr` / `commands`；`checked` 是该检查处理的对象数（`docs`、`commands` 是文件数，`constraints` 是约束条目数，`version` 是 5 个版本落点，`adr` 是 ADR 份数）；
- 检查不通过退出 5、`error.kind="check_failed"`，`error.details[]` 每项为 `{"check":"docs","level":"error","rule":"link","file":"README.md","line":12,"message":"…"}`；`line` 只在能定位时出现，ADR 明细另带 `phase`；失败时 `details` 先列问题、后列警告；
- 文档 `rule`：`link` / `anchor` / `table` / `ref` / `size` / `spec`；`docs/releases/**`、`docs/benchmarks/**`、`tests/fixtures/**` 只判 `table` / `size`；
- 台账 `rule`：`header` / `rule` / `check` / `source` / `table` / `rows` / `duplicate` / `ref`；
- 版本 `rule`：`workspace-version` / `crate-missing` / `inherit` / `dynamic-version` / `static-version`；校验 `Cargo.toml` 的 `[workspace.package].version`、`crates/fcmd-{core,cli,py}/Cargo.toml` 必须 `version.workspace = true`、`pyproject.toml` 必须 `dynamic = ["version"]` 且没有静态 `version`；
- ADR `rule` 与 `fcmd adr check` 完全同一套：`file-name` / `number-duplicate` / `title-number-mismatch` / `status-missing` / `status-invalid` / `status-retired` / `landing-header` / `landing-empty` / `landing-missing` / `state-invalid` / `commit-empty` / `implemented-in-progress` / `accepted-all-landed` / `proposed-has-landed` / `handover-missing` / `handover-field` / `code-path-absent` / `code-path-missing`；
- ADR 的 `level="warn"` 只提示（计入 `data.warnings`），不算不通过；
- 命令 `rule`：`unknown-tool` / `unknown-subcommand`；只扫 `README.md`、`AGENTS.md`、`docs/**`、`.agents/skills/**` 的行内代码与围栏代码块里的 `fcmd <工具> [子命令]`，跳过 `docs/adr/**`、`docs/releases/**`、`docs/benchmarks/**` 等历史记录，接受可见别名，不校验参数与文件名；
- 缺 `docs/CONSTRAINTS.md`、缺 `docs/adr`、缺 `scripts/make.sh`、缺 `Cargo.toml`、缺 `pyproject.toml`、`--root` 不存在退出 3；文件不是 UTF-8 或 `Cargo.toml` / `pyproject.toml` 不是合法 TOML 退出 4；读失败退出 1；
- 错误码：`check.failed`（带 `details`）、`check.root-not-directory`、`check.missing-ledger`、`check.missing-make-script`、`check.missing-version-source`、`check.non-utf8-file`、`check.invalid-toml`；
- 文本模式：通过时 `✓ 文档门禁通过：…` / `✓ 台账门禁通过：…` / `✓ 版本门禁通过：…` / `✓ ADR 门禁通过：…` / `✓ 命令门禁通过：…`，警告以 `!` 开头单独一行；不通过时明细走 stderr、摘要走 stdout，`--quiet` 仍能看到明细；
- 规则口径与旧脚本一致（[ADR 0020](../adr/0020-check-command.md) D5）；其他仓库用 `fcmd check --root .` 即可，不需要再拷脚本。

### `bump`

`bump` 只同步版本落点，不进入发版流程：默认 workspace 版本 +1 patch；`--dry-run` 只报告将改写的文件；`--force` 允许同版本重写或降级。仓库识别与 `release` 同一口径（fcmd / speeda / wslman），不要求当前目录是 git 仓库。

```text
fcmd bump [X.Y.Z] [--root DIR] [--dry-run] [--force]
```

```json
{"ok":true,"tool":"bump","version":"0.4.4","data":{"project":"fcmd","root":".","from":"0.4.4","to":"0.4.5","dry_run":false,"files":["Cargo.toml","Cargo.lock"]}}
```

- `--root` 默认 `.`；不给 `X.Y.Z` 时按 `[workspace.package].version` 升 patch；
- `data.from` / `data.to` 是同步前后的版本，`data.files` 是实际改写（或 `--dry-run` 下将改写）的路径；
- 同版本或降级且没有 `--force` 时退出 4、`error.kind="data"`；目录不是 fcmd / speeda / wslman 布局时退出 3；
- 写入后复核全部版本落点，任一落点不一致即失败；`--dry-run` 不写文件；
- 文本模式：打印版本变化、改写的文件；fcmd 仓库在末尾提示补 `docs/releases/vX.Y.Z.md`。

### `release`

`release` 默认预演；`--profile ID` 指定画像，缺省按用户 `[detect]` 或内置 fcmd/speeda/wslman 识别；`$FCMD_HOME/profiles/<id>.toml` 同名整份覆盖或新增（ADR 0039），缺 `[release]` 报 `profile.unsupported`。fcmd `--apply`：版本→说明→门禁→提交→push 门禁→tag→4 条流水线→15 附件校验→PyPI→回查（ADR 0037）。wslman（ADR 0038）：提交后 `package`/`artifacts`（仅 Windows、无 PyPI），tag 后幂等上传 `release/`（缺传/同跳/异哈希冲突退 5，`--replace-assets` 才换，清单最后）。`--no-publish` 只到本地 tag；`--check` 只预检不联网；`--status` 对照本地/Release/PyPI（wslman 无 PyPI），缺件退 5 带 `details.missing`；`--publish` 只补后半场（ADR 0021/0022）；`--republish-assets` 仅 fcmd，校验 `dist/` 四份 `SHA256SUMS*` 后与 Release 比对补传/回查，Release 须存在；`--ci upload-assets` 共用。安装包名/manifest 支持 `{version}`/`{arch}`/`{arch_suffix}`（x64 空后缀，其余 `-arch`）；上传摘要点名补传/替换/跳过附件。`[release.installer] sign_manifest=true` 时上传前用 minisign 生成 `<manifest>.minisig` 一并上传回查（清单未变沿用远端签名；默认关闭）。

```text
fcmd release [--root DIR] [--profile ID] [--version X.Y.Z] [--apply] [--publish] [--no-publish] [--check] [--status] [--remote NAME] [--no-gates] [--notes-refresh] [--dry-run] [--replace-assets] [--republish-assets]
```

```json
{"ok":true,"tool":"release","version":"0.4.2","data":{"project":"fcmd","root":".","stage":"plan","version":{"from":"0.4.2","to":"0.4.3","tag":"v0.4.3"},"checks":[{"id":"version","level":"ok","message":"版本落点一致"}],"steps":[],"files":[],"next":["fcmd release --apply"]}}
```

- `--root` 默认 `.`；`--version` 默认 patch+1（`--apply` 后沿用 `.git/fcmd-release`）；`--remote` 默认 `cnb` > `origin` > 唯一远端；`data.stage` 取 `plan`/`check`/`publish`/`apply`/`republish`，`step.status` 取 `planned`/`done`/`skipped`/`failed`；`data.version` 为 `{from,to,tag}`，`data.files` 为写过的路径，`data.next` 为下一步命令；
- `--check` 时 `data.steps`/`data.next` 为空；与 `--apply`/`--publish`/`--dry-run`/`--ci` 互斥；`--republish-assets` 与它们及 `--version` 互斥，仅 fcmd 且 Release 已存在，成功后 `steps` 为 `upload`/`verify-assets`；
- `checks[].id`：`project`/`branch`/`worktree`/`version`/`tag`/`notes`/`readme`/`tag-flow`/`remote`/`gates`，端到端另查 `cnb`，有 PyPI / 安装包的画像另查 `pypi`/`package`（`--apply` 非 `--dry-run` 要求 Windows 与 `pwsh`，`sign_manifest` 另查 `sign`）；`level` 取 `ok`/`warn`/`error`；有 error 退出 3 且 `error.kind="precondition"`、`error.details[]` 每项 `{"id","level","message"}`；
- `steps[].id`：`bump`/`notes`/`gates`/`commit`/`tag`/`push`；端到端 `--apply` 在 `push` 与 `tag` 间插入 `push-ci`，之后 fcmd 为 `release-ci`/`collect`/`pypi`/`verify`；安装包画像在 `commit` 与 `push` 间插入 `package`/`artifacts`，`tag` 后为 `release-ci`/`upload`/`verify-assets`（`--publish` 只用后三项）；
- 降级退 4；`--no-gates` 跳门禁；端到端 `--apply` 要求 `main`（`--no-publish` 只 warn），未审阅草稿只 warn；`--publish` 与 `--no-publish` 互斥；端到端缺 `CNB_TOKEN` / `curl` / PyPI 凭据 / `uv` 或 `uvx` 预检报错；本机 `cnb` 按 git 远端校验（`CNB_REPO_SLUG*` 不一致报错）；远端同名 tag 指向当前提交可续发，否则报错；`.git/fcmd-release` 仅 `--apply` / `--publish` 成功后清除；
- `notes` 缺失时按 `git log <上一 tag>..HEAD` 生成草稿：`feat`→包含，`fix`/`perf`/`refactor`/`revert`→改动，其余→维护（折叠一行），`!` 或 `BREAKING CHANGE:`→升级说明；带 `fcmd:release-draft` 标记，已有草稿不覆盖，`--notes-refresh` 才重生成（已填写不覆盖）；
- `--apply` 先 `git fetch` 判远端落后；预演不联网；speeda 的 `tag` / `push` 固定 `skipped`（只到提交，tag 由 `make release` 打）；
- 隐藏 `--ci <阶段>`（`wheel`/`sdist`/`binary`/`checksum`/`sign`/`notes`/`wait`/`verify-release`/`verify-windows`/`collect`/`publish-pypi`/`upload-assets`），依赖 `dist/` 与环境变量；`wheel`/`binary` 可带 `--target TRIPLE`（缺省 host）；`slug`/令牌取 `CNB_REPO_SLUG*`/`CNB_TOKEN`（齐备不调 git）；`wait`/`verify-release`/`collect`/`upload-assets` 用 `curl` 访问 `$CNB_API_ENDPOINT`；`collect` 取回并按 `SHA256SUMS*` 校验，`publish-pypi` 只传 `dist/` 已有文件，`upload-assets` 复用 fcmd 补发逻辑（需 `CNB_BRANCH`，`--replace-assets` 可替换）；
- 文本模式用 `✓` / `!` 标记预检；
- 错误码：`release.invalid-version`、`release.root-not-directory`、`release.version-downgrade`、`release.precondition-failed`（带 `details`）、`release.token-missing`、`release.pypi-credentials-missing`、`release.remote-gate-failed`、`release.remote-gate-timeout`、`release.assets-missing`、`release.artifact-missing`/`release.artifact-mismatch`/`release.asset-conflict`/`release.upload-failed`（退 3/5/5/1）；画像配置坏/未知/缺段/冲突退 3：`profile.invalid`/`profile.unknown`/`profile.unsupported`/`profile.ambiguous`，优先级：`--profile` > `repos` > `[detect]` > 内置布局。

### `toolchain`

`toolchain` 只读体检本机能否跑仓库 make 目标，不装任何东西、不执行项目脚本。内置 fcmd/speeda/wslman，可用 `$FCMD_HOME/profiles/<id>.toml` 覆盖或新增画像（`--profile <id>`，ADR 0039）；其它项目用 `<root>/toolchain.toml` 自声明。

```text
fcmd toolchain [--root DIR] [--profile auto|ID] [--manifest FILE] [--scope core|build|release|all] [--advisory]
```

```json
{"ok":true,"tool":"toolchain","version":"0.4.2","data":{"profile":"speeda","title":"Tauri 桌面 + OCI Windows 制品","root":"F:/Dev/speeda","scope":"all","os":"windows","checks":[{"id":"bash","status":"ok","version":"5.2.37","detail":"C:\\Git\\bin\\bash.exe","why":"Makefile 入口"}],"summary":{"ok":18,"warn":0,"fail":0,"skipped":2}}}
```

- `--profile` 默认 `auto`（`--root` 默认 `.`）：先按用户画像 `repos` 路径映射与 `[detect]`（冲突 `profile.ambiguous` 退 3），再按内置布局（`tauri.conf.json`+`crates/core` 按包名区分 wslman/speeda，`fcmd-core`+`pyproject.toml` 是 fcmd）；其它 id 查内置或 `$FCMD_HOME/profiles/<id>.toml`（缺 `[[tool]]`/未知/坏文件报 `profile.unsupported`/`profile.unknown`/`profile.invalid`，退 3）；
- 优先级：`--manifest FILE` > `--profile` > 用户 `repos` > 用户 `[detect]` > 内置布局 > `<root>/toolchain.toml`；都没有退 3 并提示用 `--profile` 或 `--manifest`；
- 走清单时 `profile="manifest"` 并带 `manifest`（清单绝对路径）；
- `--scope` 默认 `all`，`core` ⊂ `build` ⊂ `release`：`core` 是内环门禁（fmt / clippy / test），`build` 加打包工具，`release` 加发版工具；
- `checks[].id` 稳定（`bash`/`make`/`git`/`cargo`/`msvc`/`oras` …），`status` 取 `ok`/`warn`/`fail`；`version` 可缺省；`detail` 是路径或说明；`fix` 只在非 ok 时出现；
- `summary` 与 `checks` 对齐；`skipped` 为范围或平台跳过项（如 Windows 跳 `tar`/`cc`）；
- 有 `fail` 时退出 3、`error.kind="precondition"`，`error.details[]` 每项 `{"id","detail","fix","why"}`；`--advisory` 只报告、退出 0；
- 可选项（WebView2、NSIS 缓存、前端依赖、令牌、git 远端）缺失只 warn；版本低于下限或与 `rust-toolchain.toml` 钉住版本不一致会点名；
- `--json` 失败只出错误信封，不先打 `data`：一次调用一个 JSON。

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

- 顶层只认 `[[tool]]`；每项允许 `id`/`kind`/`min`/`pin`/`scope`/`optional`/`why`/`fix`/`os`/`env`/`dir`，多写字段拒绝；
- `kind` 取值 `cmd`（缺省）/`bash`/`cargo-clippy`/`powershell`/`python`/`env`/`git-remote`/`msvc`/`webview2`/`sevenzip`/`nsis-cache`/`dir`/`oras`；旧写法 `env=true`、`dir="…"` 仍兼容，`min`/`pin` 只配 `cmd`；
- 校验：`id` 非空不重复、`scope`/`os` 合法、`env` 与 `dir` 互斥、清单非空；`toolchain.toml` 不合规退 4，画像文件不合规退 3 `profile.invalid`，消息点到条目；
- `why` / `fix` 可以省略，省略时分别补「`{id}` 是项目声明的外部依赖」和「装好 `{id}` 后重试（按项目文档）」，保证每条检查都有解释。

### `config`

`config` 管理 `$FCMD_HOME/config.toml` 与 `$FCMD_HOME/profiles/`；子命令 `path`/`list`/`get <key>`/`set <key> <value>`/`unset <key>` 及 `profile list`/`profile show <id>`/`profile init <id> [--force]`（ADR 0039）。键只有 `output`（`text`/`json`）、`color`（`auto`/`always`/`never`）、`quiet`（`true`/`false`）。

```json
{"path":"C:/Users/x/.fcmd/config.toml","exists":true,"values":{"output":"json","color":"never"}}
```

- `get` 未设置退 3；`unset` 幂等（`removed:false` 退 0）；`set` 非法退 4，写入保留注释与键顺序（`textfile` + `fsutil::write_atomic`，ADR 0030）；
- 坏 `config.toml` 只影响非 `doctor`/`config` 命令（退 3 `kind:"precondition"`）；`doctor`/`config` 不读配置默认值；
- `profile list`：`{dir,exists,profiles:[{id,title,builtin,user,release,tools,detect,schema_version,repos}]}`；`profile show <id>`：生效 TOML，JSON `{id,title,builtin,user,path,toml}`（内置 `path:null`）；`profile init <id>` 导出内置 `fcmd`/`speeda`/`wslman` 到 `profiles/<id>.toml`，已存在退 3 `profile.exists`（`--force` 覆盖并带 `overwritten`），未知退 3 `profile.unknown`；不读 `config.toml`；
- 错误码：`config.invalid-value`/`config.invalid-toml`/`config.unknown-key`/`config.key-unset`/`config.read-failed`/`config.write-failed`；`profile.invalid`/`profile.unknown`/`profile.unsupported`/`profile.ambiguous`/`profile.exists` 退 3，`profile.write-failed` 退 1。

### `cmd`

`cmd` 管理并执行 `$FCMD_HOME` 下的持久化用户命令库（[ADR 0031](../adr/0031-user-command-library.md)、[ADR 0032](../adr/0032-multi-step-commands.md)、[ADR 0033](../adr/0033-orchestration-data-conditions-retries-exec.md)），子命令：
`path` / `list` / `show <NAME>` / `validate` / `run <NAME> [--dry-run] [-- <ARG>...]`。默认构建包含，独立二进制用 feature `tool-cmd` 裁剪；
命令库按需加载，损坏不影响其它工具；`cmd` 只读，不提供写命令库的子命令；`run` 的 `exec` 可显式执行外部程序（不经 shell），`path`/`list`/`show`/`validate`/`--dry-run` 零执行。

存储两种等价形态（可并存）：

- `$FCMD_HOME/commands.yaml`：顶层只允许 `commands:` 映射，键为命令名、值为命令体；
- `$FCMD_HOME/commands/<name>.yaml`：只扫描直接子级、非隐藏（不以 `.` 开头）、扩展名大小写不敏感为 `.yaml` 的普通文件（跟随符号链接）；
  文件名主干即命令名，文件正文即命令体；子目录与其它扩展名忽略，非 UTF-8 文件名记 `invalid-name`。

命令体除可选的 `description`（单行字符串，trim 后为空视为缺省，含换行拒绝）外，必须有且仅有 `fcmd` 或 `steps` 之一
（未知字段/并存/皆无/类型错均 `invalid-schema`）：

- `fcmd`：非空字符串数组，第 1 项为当前构建已编译的内置工具名或可见别名（不能是 `cmd` 自身），其余为固定参数；可作单步命令或 `steps` 的一项。
- `steps`：非空数组；每项必须有且仅有一个 `fcmd` 或 `exec`，可选 `id`（`^[a-z][a-z0-9_-]{0,31}$` 且命令内唯一）、`when`、`retry`、`allow_failure`；
  仅 `exec` 可用 `stdin`（值恰为 `{steps.<id>.stdout}`，传原始字节）与 `timeout_ms`（1..=3_600_000，缺省 300000）；未知字段/误用/类型错均 `invalid-schema`。
- `exec`：非空字符串数组，首项程序名或路径且禁止占位符，其余为参数；**不经 shell**、不做通配符/重定向/引号拆分，继承 cwd/env；
  单流捕获上限 1 MiB（超限 `truncated:true` 不终止子进程），记录文本按平台解码（ADR 0036）；
  退出码归一：0 成功，非 0 → `failure`/退出 1/`cmd.external-failed`（记录 `program_exit_code`），超时 → `failure`/退出 1/`cmd.external-timeout`/`timed_out:true`/`program_exit_code:null`，
  启动失败 → `precondition`/退出 3/`cmd.external-spawn-failed`；原始退出码绝不作为 fcmd 退出码。
- 占位符与引用：整元素 `{args}` 与 `{steps.<id>.stdout|stderr}`；后者及 `stdin`/`when.step` 只能引用更早的、有 `id` 的 `exec` 步骤
  （未知/前向/自引用/指向 `fcmd` 步骤加载期 `invalid-schema`）；文本值严格 UTF-8 解码并删除末尾所有 CR/LF；
  引用已跳过或失败步骤的值运行期 `cmd.step-value-unavailable`（退出 4），非 UTF-8/截断/超限引用 `cmd.step-output-invalid`（退出 4）；`fcmd` 步骤不提供 stdout 变量。
- `when`：严格四键 `{step, field, op, value}`；`field` 为 `exit_code`（全部步骤，取归一化退出码，仅 `eq`/`ne` 整数）或 `stdout`/`stderr`（仅 `exec`，支持 `eq`/`ne`/`contains`/`starts_with`/`ends_with` 字符串）；
  条件假 → `status:"skipped"`,`reason:"condition"` 且不执行；引用已跳过步骤时条件为假，`allow_failure` 失败步骤仍可读取可用字段。
- `allow_failure`：布尔缺省 false；失败不终止命令，记 `status:"failed"` 与 `error`，计入 `summary.failed`；整体 `ok:true` 当且仅当无未豁免失败。
- `retry`：仅 `max_attempts`(1..=10，缺省 2) 与 `delay_ms`(0..=30_000，缺省 0)；失败后固定延迟重试且每次完整重跑，仅最终结果生效；
  步骤记录带 `attempts`（无 retry 为 1）；clap 用法错误（退出 2）不重试；`--dry-run` 不执行不等待。

YAML 为单文档 UTF-8（可带 BOM / CRLF）。命令名匹配 `^[a-z][a-z0-9_-]{0,31}$`，不得与内置工具名、可见别名或 `help` 重名；
同一命令名在单文件重复键、目录内或跨来源重复一律报错，不覆盖。整元素等于 `{args}` 的参数在 `run` 时展开为 `--` 后的全部附加参数；
多步命令中每个步骤的 `{args}` 都展开为同一组附加参数，任一步骤都没有 `{args}` 时给附加参数报 `cmd.unexpected-args`（退出 4）。

```json
{"action":"run","name":"pretty","source":"commands.yaml","dry_run":true,"fcmd":["json","--indent","2","data.json"]}
```

- `path`：不解析命令库，`data` 为 `{"home":"…","file":{"path":"…","exists":false},"dir":{"path":"…","exists":false}}`；文本模式输出两行路径；
- `list`：按 `name` 升序，`data.commands[]` 每项 `{name, description, source, fcmd|steps}`（单步无 `steps`，多步无 `fcmd`；`description` 缺省 `null`；`source` 相对 home；步骤回显已选字段）；
  空库返回空数组，文本模式打印「无自定义命令」；文本行格式 `name  说明  [source]`（无说明省略说明）；
- `show <NAME>`：`data` 为单个同形对象；多步命令文本模式逐行打印 `步骤 N：…`（含 `[id]`、`fcmd`/`exec` 及已选字段）；未知命令 `cmd.unknown-command`（退出 4）；
- `validate`：成功 `data` 为 `{"valid":true,"count":N}`；失败退出 4，错误码 `cmd.validate-failed`，
  `error.details[]` 每项 `{file, name?, rule, message}`，`rule` 取 `invalid-utf8` / `invalid-yaml` / `invalid-schema` / `invalid-name` / `reserved-name` / `unknown-tool` / `duplicate-name`（步骤消息带序号）；文本模式逐条打印到 stderr；
- `run <NAME>`：成功校验并展开后执行；单步 `fcmd` 仍进程内转派，输出、JSON 信封 `tool` 字段与退出码与直接执行一致，外层不二次包装；
  - 多步 `steps`：按序执行；占位符/条件解析失败按步骤错误（`kind:"data"`，退出 4，不再启动该步）；`when` 假记 `skipped`/`condition`；
    失败若配置 `retry` 且非 clap 用法错误则固定延迟重试，`allow_failure` 失败继续，否则停止并将后续步骤记 `skipped`/`reason:"upstream-failed"`；最终退出码取失败步骤归一化退出码（无未豁免失败为 0）。
    文本模式按序输出，`exec` 在最终尝试后写 stdout/stderr；JSON 模式只输出一个 `tool:"cmd"` 信封：
    成功 `data` 为 `action:"run"`/`name`/`source`/`steps[]`/`summary{total,ok,failed,skipped}`；步骤记录含 `index`、`id?`、`fcmd?`/`exec?`（已展开）、`tool`（`exec` 为 `"exec"`）、`status`、`attempts`、`exit_code`、成功 `data` 或失败 `error`；
    `exec` 成功 `data` 为 `{stdout,stderr,program_exit_code,timed_out,truncated}`；失败时 `error` 为 `{kind,message,code,hint?,details?}`；
    外层失败 `ok:false`，`error.kind` 与退出码沿用失败步骤，`error.code:"cmd.step-failed"`，`error.details[]` 为全部步骤记录（未执行项 `status:"skipped"` 带 `reason`）；
    内层 clap 用法错误保留退出 2 且只走 stderr（不输出外层 JSON 信封）；
  - `--dry-run`：不调用任何工具或外部程序；单步 `data` 为 `action:"run"`/`name`/`source`/`dry_run:true`/`fcmd:[…]`；
    多步 `steps[]` 每项含 `index`、`id?`、`fcmd`/`exec`（展开 `{args}`，`{steps.*}` 保留字面）、`when?`、`retry?`、`allow_failure?`、`stdin?`、`timeout_ms?`；文本模式逐行打印 `fcmd …` 或 `exec …`；
- `list` / `show` / `run` 遇坏命令库时返回首个问题对应的错误码 `cmd.<rule>`（退出 4，`kind:"data"`）；
- 错误码：上述 `cmd.<rule>`、`cmd.unknown-command`、`cmd.unexpected-args`、`cmd.validate-failed`（退出 4/`data`）；`cmd.step-failed`（多步失败，`kind`/退出码沿用失败步骤）；
  `cmd.external-failed`（非 0，退出 1/`failure`）、`cmd.external-timeout`（退出 1/`failure`）、`cmd.external-spawn-failed`（退出 3/`precondition`）、`cmd.step-output-invalid`（退出 4/`data`）、`cmd.step-value-unavailable`（退出 4/`data`）；
  `cmd.read-failed`（退出 1/`failure`）；`cmd.invalid-path`（退出 3/`precondition`）；
- 路径基于 `ctx.home`；JSON 路径用 `/`；错误带 `code` 与单句 `hint`（ADR 0028）。

### `completions`

```json
{"shell":"bash","script":"_fcmd() { ... }"}
```

- 参数是 `bash` / `zsh` / `fish` / `powershell` / `elvish`；
- 文本模式把脚本原样写到 stdout，不修改任何 rc 文件；`--json` 把脚本放进信封。

### `info`

```json
{"tools":[{"name":"hash","category":"file","about":"计算摘要：文件、目录批量或标准输入","read_only":true,"mutates":false,"usage":"fcmd hash [OPTIONS] [FILE]...","examples":["fcmd hash README.md"]}]}
```

- 位置参数可选：`repo` / `file` / `data` / `calc` / `text` / `system` / `image` / `other` / `builtin`，只列该分类；
  非法取值由 clap 报用法错误（退出 2）；文本模式下分类标题写作 `仓库[repo]`，方括号里就是该传的 id；
- 与 `tools` 同一份数据与顺序（分类顺序 + 组内名称），区别只在文本模式：`info` 带一句话说明，
  `tools` 只平铺名称；
- `--json` 在 `tools` 的三字段（`name` / `category` / `about`）之上追加 `read_only`、`mutates`、
  `usage`、`examples`：`read_only` 为真表示任何调用都不写用户文件、仓库或配置（`mutates` 恒为其反值）；
  `usage` 由 clap 树生成，`examples` 是登记在 registry 的一两行可照跑命令；
- `--brief` 文本模式退化为与 `tools` 相同的名称索引；配合 `--json` 时只保留
  `name` / `category` / `read_only` / `mutates`，省略 `about` / `usage` / `examples`；
- 空分类在文本模式下留一行「（该分类暂无工具）」，`--json` 为空数组；新增字段只增不改。

### `tools`

```json
{"tools":[{"name":"hash","category":"file","about":"计算摘要：文件、目录批量或标准输入"}]}
```

- 文本模式是名称索引：一个分类一行，名字之间两空格，超过终端宽度（`COLUMNS`，缺省 80）时缩进续行；
  说明见 `info`；
- `--category <id>` 只列该分类，文本与 `--json` 一起生效；可选值与 `info` 的位置参数相同，非法 id 由 clap
  报用法错误（退出 2）；点名空分类时文本模式留一行「（该分类暂无工具）」、`--json` 为空数组；
- 数组顺序与文本索引一致：先按分类（仓库 → 文件 → 数据 → 计算 → 文本 → 系统 → 图像 → 内置），组内按名称；
- `category` 是稳定 id（完整列表见 S0001「命令分类与颜色」），中文标题只用于文本模式；
  分类口径与归属见 [ADR 0017](../adr/0017-command-categories.md)；
- 新增字段按兼容扩展处理，不改变信封与退出码。

### `schema`

```json
{"schema_version":"fcmd-schema/1","tools":[{"name":"search","about":"按名搜索","usage":"fcmd search name <DIR> <PATTERN>","aliases":[],"args":[],"subcommands":[{"name":"name","about":"glob","usage":"fcmd search name <DIR> <PATTERN>","aliases":[],"args":[{"name":"pattern","long":null,"short":null,"value_name":"PATTERN","required":true,"default":null,"possible_values":[],"help":"glob","position":true}],"subcommands":[]}]}]}
```

- 位置参数 `TOOL` 可选：省略时返回当前构建的全部工具（按名称排序）；给定时只返回该工具，未知工具退出 4、
  `error.kind="data"`；
- 每个节点固定含 `name` / `about` / `usage` / `aliases` / `args` / `subcommands`；参数固定含
  `name` / `long` / `short` / `value_name` / `required` / `default` / `possible_values` / `help` / `position`，
  没有的字段序列化为 `null` 或空数组，不省略键；
- schema 直接遍历 clap 命令树生成：已隐藏的参数、clap 自动生成的帮助/版本参数与根级全局开关不进工具节点；
- `schema_version` 字段只增不改，破坏性变更才升版本号；新增字段按兼容扩展处理，不改变信封与退出码。
