# 发布指南

> 发版默认由人执行；agent 拿到**当轮明确授权**后，可以打 tag、推送、建 Release 与发布 PyPI
> （见 `.agents/skills/release/SKILL.md`）。本文件是两种角色共用的检查单。

## 0. 一次性配置（首次发版前）

| 事项 | 位置 | 说明 |
| --- | --- | --- |
| 占用 PyPI 名 `fcmd` | pypi.org | 首个版本上传即占名，之后不可改名 |
| 本机 PyPI 凭据 | `~/.pypirc` | `[pypi]` 段写 `username = __token__`、`password = pypi-...`；`fcmd release --publish` 优先用 `PYPI_TOKEN` 调 `uv publish`，没有 uv 时回退 `uvx twine` 并读这个文件 |
| 密钥仓库 `gkzhou/secrets` | cnb.cool | Web 端建 `pypi.yml`：**只放签名私钥**。文件名沿用了旧称、不改名（ADR 0021 D8）。`PYPI_TOKEN` 不进这里：PyPI 只由本机 `--publish` 写，令牌只留在维护者机器上。平台禁止 clone/push |
| 发布签名密钥 | 密钥仓库 `gkzhou/secrets` 的 `pypi.yml` | 追加 `MINISIGN_SECRET_KEY` 两行私钥；公钥已写入 `scripts/minisign.pub` 与两个安装脚本。私钥不入库（H9），轮换见 §0.1 |
| Windows 本机 minisign | 维护者机器 | `winget install --id jedisct1.minisign -e`；本机补发 Windows 二进制与签名时用 |
| 给发版流水线加 `imports` | `.cnb.yml` | 只有 `release-linux` imports 密钥仓库（取 `MINISIGN_SECRET_KEY` 签名）；`release-aarch64` / `release-musllinux` 不拿任何仓库密钥。文件读不到会让 tag 流水线在解析配置时变红，改动前先确认文件在 |
| 确认 CNB 仓库 slug | `.cnb.yml` | 发布流水线用 `CNB_REPO_SLUG` |
| 许可证 | `Cargo.toml` / `pyproject.toml` | MIT，已就位 |

### 0.1 发布签名密钥（minisign）

安装器内置 Ed25519 公钥，`SHA256SUMS*.txt` 用对应私钥签名（ADR 0014 D3）。私钥只存两处：
离线备份 + CNB 密钥仓库；公钥可以公开。

首次生成（minisign 2.x 用 `-E` 强制 Ed25519；0.11/0.12 没有 `-E`，去掉即可）：

```bash
minisign -G -E -W -p minisign.pub -s minisign.key
```

把 `minisign.pub` 的**第二行**（`RW...`）同步到四处：

- `scripts/minisign.pub`
- `scripts/install.sh` 的 `MINISIGN_PUBKEY`
- `scripts/install.ps1` 的 `$MinisignPubKey`
- `docs/install.md` §4 的公钥

再在密钥仓库 `pypi.yml` 追加：

```yaml
MINISIGN_SECRET_KEY: |
  untrusted comment: minisign encrypted secret key
  RW...
```

`make installer-smoke` 会校验两个安装脚本与 `scripts/minisign.pub` 同步。轮换密钥后，
**旧版本 Release 的签名仍只认旧公钥**：新脚本装旧版本会验签失败，需要用当时的安装脚本，
或保留旧公钥单独核对。不要删除已发布版本引用的旧公钥记录。

## 1. 版本与说明

发版步骤已收进 CLI（[ADR 0016](adr/0016-release-command.md)）：默认只读预演；
`--apply` 一次按顺序跑完版本同步、说明草稿、门禁、提交、tag 与推送。预演会列出预检项与将执行的步骤。

```bash
fcmd release           # 预演：预检 + 计划，不写文件、不跑门禁、不联网
fcmd release --check   # 只跑预检：给 CI 定时判断现在能不能发版
fcmd release --status  # 只读自查：产物在本地 / Release / PyPI 三处的状态
fcmd release --apply   # 顺序执行：版本 → 说明 → 门禁 → 提交 → tag → 推送
```

`--check` 不列步骤、不写文件、不联网：退出 0 表示当前可发（警告不阻断），退出 3 表示有阻断项，
明细在 `--json` 的 `checks[]`（失败时在 `error.details[]`）。

`--status` 联网查 CNB Release 与 PyPI（要 `CNB_TOKEN`），把 15 个 Release 附件列成一张表，
本地 / Release / PyPI 三列各算各的（`·` 表示这一处没有，`—` 表示这个文件本来就不上 PyPI）。
三处齐全退 0；缺件退 5，缺口在表下面点名，明细在 `--json` 的 `error.details.rows[]`。
发版卡住时先跑它，比翻流水线日志快。

`--version X.Y.Z` 指定目标版本（默认 patch+1）；`--no-gates` 跳过本地门禁（CI 仍跑全量）；
非 `main` 分支、草稿或骨架未审阅的说明只提示不阻断。`--apply` 会依次完成版本同步、说明草稿、
门禁、提交、tag 与推送；补上 `--publish` 后继续构建 Windows 产物、签名、发 PyPI 与 CNB Release，
并在最后回查两端。只想单独改版本号（不跑发版流程）时：

```bash
fcmd bump 0.2.0      # 同步 [workspace.package].version 与 Cargo.lock
make bump V=0.2.0    # 同一命令的 make 包装（默认 patch+1）
make version          # 确认所有 crate 都继承 workspace 版本
```

说明文件缺失时，`notes` 步骤按 `git log <上一个 tag>..HEAD` 汇总成草稿：`feat` 进「包含」，
`fix` / `perf` / `refactor` 进「这一版改了什么」，`docs` / `test` / `style` / `ci` 折叠成「维护」，
`!` 或 `BREAKING CHANGE:` 进「升级说明」。草稿带 `fcmd:release-draft` 标记，预检只提示不阻断；
已有草稿不会自动覆盖，要按最新提交重算用 `--notes-refresh`（已填写的内容不覆盖）。

补齐 `docs/releases/v0.2.0.md` 的三段（CLI 已按历史生成草稿，仍建议过一遍措辞）：

- **包含**：这个版本有什么（用户能感知的能力）；
- **更新**：修了什么、改了什么行为；
- **升级说明**：有无破坏性变更（CLI 契约、退出码、配置字段）。没有就写「无」。

## 2. 门禁

```bash
make check           # fmt + clippy + 单测 + feature 矩阵
make wheel-smoke     # wheel 构建 + uvx / python -m / import / fcmd.api
make installer-smoke # 安装器安装 / 卸载 / 三种拒绝路径（Linux）
make sdist           # sdist 构建 + 必需文件校验
make binary          # 独立二进制归档（当前平台）
make doc-lint        # 文档链接、表格、引用
```

全绿再往下。失败项如实写在发布说明里，不要藏。

## 3. 提交与打 tag（人工）

```bash
git add <本次相关路径>
git commit -m "chore(release): v0.2.0"
git tag -a v0.2.0 -m "release v0.2.0"
git push origin main --tags
```

> 打 tag 需要当轮授权；没授权时只提交并推送分支。

## 4. CI 会做什么

| 流水线 | 触发 | 产物 |
| --- | --- | --- |
| `release-linux`（CNB） | `tag_push` | 门禁重跑 → Linux x86_64 `manylinux_2_34` wheel + sdist + Linux 二进制 tar.gz → `SHA256SUMS.txt` → minisign 签名 → 安装器冒烟 → CNB Release |
| `release-aarch64`（CNB） | `tag_push` | arm64 节点构建 `manylinux_2_34_aarch64` wheel → `SHA256SUMS-aarch64.txt` → 等 Release 就绪后补附件 |
| `release-musllinux`（CNB） | `tag_push` | Alpine 原生构建（`rust:1.100.0-alpine`）`musllinux_1_2_x86_64` wheel → `SHA256SUMS-musllinux.txt` → 等 Release 就绪后补附件 |
| 本机 Windows | 手动 | `fcmd release --publish`：Windows wheel + 二进制 → `SHA256SUMS-windows.txt` + 签名 → 传 Release → **等 15 个附件齐 → 取回其余平台产物并校验 → 一次性发 PyPI 5 个文件** → 双端回查 |
| `audit` | 本地 `make audit`（或每周手动） | `cargo audit` 结果 |

仓库只有 CNB 一个远程，发版不经过 GitHub（ADR 0011）。PyPI 上的文件按平台拆分、互不重名：
`manylinux_2_34_x86_64`、`manylinux_2_34_aarch64`、`musllinux_1_2_x86_64`、`win_amd64` 四个 wheel 加 `.tar.gz`。

**PyPI 只由本机写一次**（[ADR 0021](adr/0021-pypi-single-writer.md)）：三条 tag 流水线只把产物挂到 CNB Release，
本机 `--publish` 等 Release 上 15 个附件齐了，取回其余平台的 13 个文件、按四份 `SHA256SUMS*.txt` 逐条校验，
再 `uv publish --check-url` 一次上传 5 个文件。任何一条流水线没跑完，PyPI 上就一个文件都不会有——
不会再出现「发了一半、只能补个 patch」的版本（0.5.0 / 0.5.1 就是这么来的）。`--check-url` 让重跑幂等：
已存在的文件跳过，缺的补上。

三条 tag 流水线并行：Release 由 `release-linux` 创建，另外两条在上传附件前轮询等待
（最多 30 分钟），所以某个平台先跑完不会 404。校验文件按平台各一份
（`SHA256SUMS.txt` / `-aarch64` / `-musllinux`），同名附件会在 Release 里互相覆盖。

> `release-musllinux` 的 `wait-release` / `verify-release-assets` 跑在 Alpine 镜像里，那里既没有 git
> 也没有 curl：slug 与令牌都取自平台环境变量（`CNB_REPO_SLUG_LOWERCASE` / `CNB_TOKEN`），不再调
> `git remote get-url`，curl 由每个 stage 开头 `sh scripts/ci/ensure-curl.sh` 补（apk 装的包不跨 stage，
> 两个 stage 各补一次）。v0.5.0 就是在这条上红的：`✗ 无法执行 git：No such file or directory`。

> `release-musllinux` 的 `wheel` stage 用 `rust:1.100.0-alpine`：工具链随镜像来，容器里不再装 rustup。
> v0.5.1 是在这里红的，`could not download file from 'https://rsproxy.cn/dist/channel-rust-1.100.0.toml'`
> （504）——dist 清单一抖，整条发版就出不了 wheel。万一这条流水线退化成裸 `alpine`，
> `scripts/ci/build-wheel-musl.sh` 会按 rsproxy → 官方源 → USTC 的顺序各试两遍，并在 `cargo --version`
> 上卡一道 1.100.x 的断言，不靠「装了个寂寞」往下走。

> `installer-smoke` 必须跑在 glibc 镜像里（沿用 `rust:*-bookworm`，用 apt 装 minisign）：
> 发布归档是 `x86_64-unknown-linux-gnu`，在 Alpine（musl）里二进制连进程都起不来，安装器
> 自检只会拿到空版本号（`期望 'fcmd x.y.z'，实际 ''`）。冒烟脚本自己也会在 musl 上直接退出，
> 别再把这个 stage 上的 `image` 改回 alpine（v0.4.3 踩过）。

> `MINISIGN_SECRET_KEY` 缺失时，`sign` 阶段会失败，整个 tag 流水线变红。这是有意的：
> 安装器要求先验签后安装（ADR 0014 I1），不允许悄悄发布未签名产物。键的配置见 §0.1。
>
> `PYPI_TOKEN` 现在只有本机 `--publish` 用得上：三条流水线都不再发布 PyPI（[ADR 0021](adr/0021-pypi-single-writer.md)）。

### 4.1 Windows 补发（wheel + 二进制 + 签名 + 一次发全部）

Windows 没有 CNB 构建节点：wheel 与 zip 都在维护者机器产出，PyPI 也只在这一步写。
在**发版提交**（tag 指向 HEAD、工作区干净）上执行：

```bash
fcmd release --publish --dry-run   # 只打印补发步骤，不构建、不联网
fcmd release --publish             # 构建 → 校验和 → 签名 → Release → 取回 → 校验 → PyPI → 回查
```

`--publish` 依次完成：Windows wheel、`x86_64-pc-windows-msvc.zip`、`SHA256SUMS-windows.txt`、`.minisig`、
Release 四个附件 → 等 Release 上 15 个附件齐（最多 30 分钟）→ 取回 Linux / aarch64 / musl wheel 与 sdist、
四份清单 → 按清单逐条校验 → `uv publish` 一次性上传 5 个文件 → 回查两端。

补发默认发**版本文件里的当前版本**（`--apply` 之后就发刚打的那个 tag），要补更早的版本才用
`--version X.Y.Z`。`--apply` 之后又提交了别的东西时，tag 已经不在 HEAD 上：先
`git worktree add ../fcmd-publish vX.Y.Z`（或 `git checkout vX.Y.Z`）到该 tag 上补发，
别在 main 上硬跑——预检会以「tag 不指向当前提交」拒绝。

预检会拒绝：工作区不干净、tag 不指向 HEAD、版本未同步、缺 minisign、缺 `CNB_TOKEN`（需要 `repo-release:rw`）。
PyPI 凭据缺失时不阻断：优先 `PYPI_TOKEN`，否则读 `~/.pypirc`；两者都没有就跳过取回与上传，
只补 CNB Release 附件（`collect` / `pypi` / `verify` 三步标 `Skipped`，也不去轮询 PyPI）。

失败时按阶段单独重试（`--ci` 是隐藏参数，供流水线与排障使用）：

```bash
fcmd release --ci binary
fcmd release --ci checksum --sums SHA256SUMS-windows.txt
fcmd release --ci sign --sums SHA256SUMS-windows.txt
fcmd release --ci collect            # 只取回 + 校验，不发布
fcmd release --ci publish-pypi       # 只发 dist/ 里已有的文件（手动恢复用）
fcmd release --ci verify-windows
```

`--ci checksum` 默认写 `SHA256SUMS.txt`，Windows 清单必须显式给 `--sums SHA256SUMS-windows.txt`。
`--ci collect` 会把 Release 上的产物取回 `dist/` 并逐条核对校验和，适合发版卡住时先确认「字节对不对」。

## 5. 发布后核对

- [ ] `fcmd release --status` 退 0（三处齐全；缺件它会把名字点出来）；
- [ ] `uvx fcmd --version` 输出新版本（换一台没装过 fcmd 的机器）；
- [ ] `uvx fcmd doctor` 在 Windows 与 Linux 各跑一次；
- [ ] `fcmd release --ci verify-release` 与 `fcmd release --ci verify-windows` 均通过：PyPI 覆盖 `win_amd64` /
      `manylinux_2_34_x86_64` / `manylinux_2_34_aarch64` / `musllinux_1_2_x86_64` / `.tar.gz`，
      Release 附件齐全（缺哪个会直接列出来）；
- [ ] `cargo audit` 无未处理告警（`make audit`）；
- [ ] 从 sdist 能装起来：`uvx --from ./dist/fcmd-<ver>.tar.gz fcmd --version`（需要 Rust 工具链）；
- [ ] CNB Release 附件含 `SHA256SUMS.txt` / `SHA256SUMS.txt.minisig` / `RELEASE_NOTES.md` / 至少一个 `.whl` /
      Linux 二进制 `*x86_64-unknown-linux-gnu.tar.gz`，以及 `SHA256SUMS-aarch64.txt` 与 `SHA256SUMS-musllinux.txt`（对应流水线跑通时）；
- [ ] Windows 附件含 `fcmd-<ver>-x86_64-pc-windows-msvc.zip`、`SHA256SUMS-windows.txt` 与 `.minisig`；
- [ ] 从 Release 跑一次 `install.sh` / `install.ps1`，`fcmd --version` 与 tag 一致；
- [ ] `docs/releases/vX.Y.Z.md` 与 tag 一致。

## 6. 回滚

| 场景 | 处理 |
| --- | --- |
| wheel 装不上 / 启动崩溃 | PyPI 上 yank 该版本，发 patch；**不要**覆盖已发布的同版本 |
| 只是文档写错 | 直接改文档，不动版本 |
| 契约破坏性变更出问题 | 回滚代码 + 升 minor 重新发；已在 S0001 承诺的字段不能悄悄删 |

## 7. 已知缺口

- Windows wheel 依赖 Windows 机器：CNB 只有 `amd64` / `arm64:v8` 节点，没有 Windows 构建机（ADR 0011）；
- CNB 产线产出 `manylinux_2_34`（glibc 2.34+，已按 ADR 0010 定为唯一基线）；Ubuntu 20.04 等老发行版只能从 sdist 构建；
- PyPI 的 sdist：旧项目占用了 0.1.0–0.3.22，这些版本发不了源码包；0.4.0 起恢复（`fcmd-0.4.0.tar.gz` 已上传）；
- aarch64 / musllinux 已接入流水线（`release-aarch64` / `release-musllinux`），首个 tag 实跑通过后才算
  「已支持」；musl 构建靠 `rust:1.100.0-alpine` 镜像自带的工具链，不再在容器里拉 rustup；
- 独立二进制安装器只覆盖 Windows x86_64 与 Linux x86_64；macOS / aarch64 未做（ADR 0014 边界）；
- Windows 没有 Authenticode 签名，SmartScreen 会提示；证书到位前只靠 minisign；
- Linux 二进制在 Debian 12 构建，最低 glibc 未单独验证；老发行版优先 `uvx`；
- 密钥仓库的创建与令牌 / 私钥轮换只能在 CNB Web 端完成，无法纳入仓库脚本。