# 发布指南

> 发版默认由人执行；agent 拿到**当轮明确授权**后，可以打 tag、推送、建 Release 与发布 PyPI
> （见 `.agents/skills/release/SKILL.md`）。本文件是两种角色共用的检查单。

## 0. 一次性配置（首次发版前）

| 事项 | 位置 | 说明 |
| --- | --- | --- |
| 占用 PyPI 名 `fcmd` | pypi.org | 首个版本上传即占名，之后不可改名 |
| 本机 PyPI 凭据 | `~/.pypirc` | `[pypi]` 段写 `username = __token__`、`password = pypi-...`；`fcmd release --apply`（以及只补发后半场的 `--publish`）优先用 `PYPI_TOKEN` 调 `uv publish`，没有 uv 时回退 `uvx twine` 并读这个文件；缺凭据会在预检阶段直接报错，不再静默跳过 |
| 密钥仓库 `gkzhou/secrets` | cnb.cool | Web 端建 `pypi.yml`：**只放签名私钥**。文件名沿用了旧称、不改名（ADR 0021 D8）。`PYPI_TOKEN` 不进这里：PyPI 只由本机 `--publish` 写，令牌只留在维护者机器上。平台禁止 clone/push |
| 发布签名密钥 | 密钥仓库 `gkzhou/secrets` 的 `pypi.yml` | 追加 `MINISIGN_SECRET_KEY` 两行私钥；公钥已写入 `scripts/minisign.pub` 与两个安装脚本。私钥不入库（H9），轮换见 §0.1 |
| 给发版流水线加 `imports` | `.cnb.yml` | 只有 `release-linux` 与 `release-windows` imports 密钥仓库（取 `MINISIGN_SECRET_KEY` 签名）；`release-aarch64` / `release-musllinux` 不拿任何仓库密钥。文件读不到会让 tag 流水线在解析配置时变红，改动前先确认文件在 |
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

发版步骤已收进 CLI（[ADR 0016](adr/0016-release-command.md)、[ADR 0037](adr/0037-release-end-to-end-gates.md)）：默认只读预演；
`--apply` 是端到端发版：版本同步、说明草稿、本地门禁、提交、先推分支等 CNB push 门禁、通过后才打 tag 并推送、
等 4 条 tag 流水线全绿、取回校验 Release 附件、一次性发 PyPI 并回查。预演会列出预检项与将执行的步骤。

```bash
fcmd release           # 预演：预检 + 计划，不写文件、不跑门禁、不联网
fcmd release --check   # 只跑预检：给 CI 定时判断现在能不能发版
fcmd release --status  # 只读自查：产物在本地 / Release / PyPI 三处的状态
fcmd release --apply   # 端到端发版：本地门禁 → 推分支等 push 门禁 → tag → tag 流水线 → PyPI
fcmd release --publish # 只补后半场：等已有 tag 的 4 条流水线全绿 → 取回校验 → 发 PyPI
fcmd release --apply --no-publish  # 只做到本地 tag 与推送（本地 fixture / 离线预发，不等远端、不发 PyPI）
```

`--check` 不列步骤、不写文件、不联网：退出 0 表示当前可发（警告不阻断），退出 3 表示有阻断项，
明细在 `--json` 的 `checks[]`（失败时在 `error.details[]`）。

`--status` 联网查 CNB Release 与 PyPI（要 `CNB_TOKEN`），把 15 个 Release 附件列成一张表，
本地 / Release / PyPI 三列各算各的（`·` 表示这一处没有，`—` 表示这个文件本来就不上 PyPI）。
三处齐全退 0；缺件退 5，缺口在表下面点名，明细在 `--json` 的 `error.details.rows[]`。
发版卡住时先跑它，比翻流水线日志快。wslman 画像同样支持 `--status`（本地 `release/` 与 Release 两列，
PyPI 显示 `—`，期望 3 个附件）。

`--version X.Y.Z` 指定目标版本（默认 patch+1）；`--no-gates` 跳过本地门禁（CI 仍跑全量）；
非 `main` 分支在端到端 `--apply` 下直接阻断（必须从 main 推送并等待 CNB 门禁）；草稿或骨架说明只提示不阻断。
fcmd 的本地门禁包含 fmt / clippy / test 与 `fcmd check` 治理检查（与 `ci-governance` 同口径），
本地就能挡住文档 / ADR / 命令表问题；本机 `cnb` 上下文以 git 远端为准，环境变量里的
`CNB_REPO_SLUG` 与远端不一致会直接报错，不会被残留变量绕过。
> `fcmd release --apply` 执行的是 PATH 上的 `fcmd` 本身：更新源码后先重装/重编译本机 `fcmd`
> （如 `make wheel && uv tool install --force --from dist/fcmd-<ver>-...whl fcmd`），否则仍会按旧版行为提前打 tag
> 并拖起一整套无效的 tag 流水线（v0.5.13 就踩过：本机仍是 0.5.12，ci-test 失败却已推 tag）。
`--apply` 的顺序固定为：版本同步 → 说明 → 本地门禁 → 提交 → 推分支 → 等 CNB 4 条 push 门禁全绿 →
打 tag 并推送 → 等 4 条 tag 流水线全绿 → 等 Release 15 个附件齐并取回校验 → 一次性发 PyPI → 回查。
远端 push 门禁任一失败会在打 tag 之前停下（此时不创建也不推送 tag，`.git/fcmd-release` 保留以便修复后
沿用同一版本续发）；tag 流水线失败会立即报出失败的 context 与日志链接，不盲等附件超时。
CNB 令牌、curl、PyPI 凭据与上传工具都在预检阶段提前检查，缺任何一项都改文件前报错。
`--publish` 只用于 tag 已经推送后的补发后半场（不构建、不签名、不传 Release 附件，见
[ADR 0022](adr/0022-windows-cross-compile.md)）；它不会再在没有 PyPI 凭据时静默跳过。
`--no-publish` 与 `--publish` 互斥，供本地 fixture 或离线预发使用。只想单独改版本号（不跑发版流程）时：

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
make check           # check-fast + cargo test（含 fmt / clippy）
make feature-matrix  # 工具级 feature 矩阵（full / 最小 / 零工具 / 单工具）
make wheel-smoke     # wheel 构建 + uvx / python -m / import / fcmd.api
make installer-smoke # 安装器安装 / 卸载 / 三种拒绝路径（Linux）
make sdist           # sdist 构建 + 必需文件校验
make binary          # 独立二进制归档（当前平台）
make doc-lint        # 文档链接、锚点、表格、引用、体积
```

全绿再往下。失败项如实写在发布说明里，不要藏。

性能基线（ADR 0029）：发版前在目标平台跑 `make bench` 记录结果；环境元数据一致时用
`make bench-compare BASELINE=docs/benchmarks/<日期>-<os>-<arch>.json` 对照最近基线。
有回归先修复，或在发布说明的「更新」里写明原因；换工具链或换机器时只记录新基线，不做跨环境比较。
基线口径与场景见 [perf.md](perf.md)。

## 3. 提交与打 tag（人工兜底）

授权后优先用 `fcmd release --apply`；只有需要手工兜底时才按下面顺序来，且必须等本次提交的 push 门禁
（ci-governance / ci-static / ci-test / ci-python）全绿后再打 tag：

```bash
git add <本次相关路径>
git commit -m "chore(release): v0.2.0"
git push origin main
# 等 CNB push 四条门禁全绿后，才打 tag 并推送
git tag -a v0.2.0 -m "release v0.2.0"
git push origin v0.2.0
```

> 打 tag 需要当轮授权；没授权时只提交并推送分支。远端已有同名 tag 且指向当前提交时 `--apply`
> 视为续发（不覆盖旧 tag）；指向别的提交则直接报错，要求换版本号。

## 4. CI 会做什么

| 流水线 | 触发 | 产物 |
| --- | --- | --- |
| `release-linux`（CNB） | `tag_push` | 门禁重跑 → Linux x86_64 `manylinux_2_34` wheel + sdist + Linux 二进制 tar.gz → `SHA256SUMS.txt` → minisign 签名 → 安装器冒烟 → CNB Release |
| `release-aarch64`（CNB） | `tag_push` | arm64 节点构建 `manylinux_2_34_aarch64` wheel → `SHA256SUMS-aarch64.txt` → 等 Release 就绪后补附件 |
| `release-musllinux`（CNB） | `tag_push` | Alpine 原生构建（`rust:1.100.0-alpine`）`musllinux_1_2_x86_64` wheel → `SHA256SUMS-musllinux.txt` → 等 Release 就绪后补附件 |
| `release-windows`（CNB） | `tag_push` | Linux 节点交叉编译 `win_amd64` wheel + Windows 二进制 zip（`--target x86_64-pc-windows-msvc`，cargo-xwin）→ Wine + Windows embeddable Python 冒烟 → `SHA256SUMS-windows.txt` + minisign → 等 Release 就绪后补 4 个附件 |
| 本机（任意系统） | 手动 / `fcmd release --apply` | **等 4 条 tag 流水线全绿 → 等 15 个附件齐 → 取回 11 个文件并校验 → 一次性发 PyPI 5 个文件** → 回查；不构建、不签名、不传 Release |
| `audit` | 本地 `make audit`（或每周手动） | `cargo audit` 结果 |

仓库只有 CNB 一个远程，发版不经过 GitHub（ADR 0011）。PyPI 上的文件按平台拆分、互不重名：
`manylinux_2_34_x86_64`、`manylinux_2_34_aarch64`、`musllinux_1_2_x86_64`、`win_amd64` 四个 wheel 加 `.tar.gz`。

**PyPI 只由本机写一次**（[ADR 0021](adr/0021-pypi-single-writer.md)、[ADR 0037](adr/0037-release-end-to-end-gates.md)）：
四条 tag 流水线只把产物挂到 CNB Release，`--apply`（或补发时的 `--publish`）先确认四条 tag 流水线全绿，
再等 Release 上 15 个附件齐了，取回 Release 上的 11 个文件（四平台 wheel、sdist、两份二进制归档、
四份校验清单）、按四份 `SHA256SUMS*.txt` 逐条校验，再 `uv publish --check-url` 一次上传 5 个文件。
任何一条流水线没跑完或失败，PyPI 上就一个文件都不会有——不会再出现「发了一半、只能补个 patch」的版本
（0.5.0 / 0.5.1 就是这么来的）。校验和清单每次都从当前 Release 重新取回，不复用 `dist/` 里的旧版本残留；
`--check-url` 让重跑幂等：已存在的文件跳过，缺的补上。

四条 tag 流水线并行：Release 由 `release-linux` 创建，另外三条在上传附件前轮询等待
（最多 30 分钟），所以某个平台先跑完不会 404。校验文件按平台各一份
（`SHA256SUMS.txt` / `-aarch64` / `-musllinux` / `-windows`），同名附件会在 Release 里互相覆盖。

> `release-musllinux` 的 `wait-release` / `verify-release-assets` 跑在 Alpine 镜像里，那里既没有 git
> 也没有 curl：slug 与令牌都取自平台环境变量（`CNB_REPO_SLUG_LOWERCASE` / `CNB_TOKEN`），不再调
> `git remote get-url`，curl 由每个 stage 开头 `sh scripts/ci/ensure-curl.sh` 补（apk 装的包不跨 stage，
> 两个 stage 各补一次）。v0.5.0 就是在这条上红的：`✗ 无法执行 git：No such file or directory`。

> `release-musllinux` 的 `wheel` stage 用 `rust:1.100.0-alpine`：工具链随镜像来，容器里不再装 rustup。
> v0.5.1 是在这里红的，`could not download file from 'https://rsproxy.cn/dist/channel-rust-1.100.0.toml'`
> （504）——dist 清单一抖，整条发版就出不了 wheel。`scripts/ci/build-wheel-musl.sh` 因此只接受镜像
> 自带的 cargo，并在 `cargo --version` 上卡一道 1.100.x 的断言，不靠「装了个寂寞」往下走。

> `installer-smoke` 必须跑在 glibc 镜像里（沿用 `rust:*-bookworm`，用 apt 装 minisign）：
> 发布归档是 `x86_64-unknown-linux-gnu`，在 Alpine（musl）里二进制连进程都起不来，安装器
> 自检只会拿到空版本号（`期望 'fcmd x.y.z'，实际 ''`）。冒烟脚本自己也会在 musl 上直接退出，
> 别再把这个 stage 上的 `image` 改回 alpine（v0.4.3 踩过）。

> `MINISIGN_SECRET_KEY` 缺失时，`sign` 阶段会失败，整个 tag 流水线变红。这是有意的：
> 安装器要求先验签后安装（ADR 0014 I1），不允许悄悄发布未签名产物。键的配置见 §0.1。
>
> `PYPI_TOKEN` 现在只有本机 `--publish` 用得上：四条流水线都不再发布 PyPI（[ADR 0021](adr/0021-pypi-single-writer.md)）。

### 4.1 Windows 交叉编译流水线与本机发布（PyPI 单点写入）

Windows wheel 与二进制由 CNB `release-windows` 在 `cnb:arch:amd64` 的 bookworm 容器里交叉编译
（[ADR 0022](adr/0022-windows-cross-compile.md)），**不再需要本机 Windows 参与构建**：

- `build`：`scripts/ci/build-windows.sh` 安装 LLVM/clang/lld + 固定版本 cargo-xwin（bookworm 的 `clang`
  包没有 `clang-cl`，脚本自动把 `clang` symlink 为 `clang-cl`），`rustup target add
  x86_64-pc-windows-msvc`，再用 `fcmd release --ci wheel --target x86_64-pc-windows-msvc --expected win_amd64`
  与 `fcmd release --ci binary --target x86_64-pc-windows-msvc` 出 `win_amd64` wheel 和 MSVC 二进制 zip；
  CNB 卷会持久化 `/usr/local/cargo-xwin`、`/root/.cache/cargo-xwin` 与 `/root/.cache/uv`，后续 tag
  复用 cargo-xwin 工具与 MSVC CRT/Windows SDK，不再每次重装、重下；wheel/sdist/交叉编译命令的
  进程超时上限为 30 分钟，避免首次下载 SDK 被默认 5 分钟误杀；
- `smoke`：`debian:trixie` 镜像的 Wine 10（bookworm 的 Wine 8 缺 `bcryptprimitives.dll`，产物 import
  `_fcmd` 会失败）+ Windows embeddable Python 3.10.11，由 `scripts/ci/windows-smoke.sh` 核对 PE32+ x86-64、
  wheel 标签与 import、`python -m fcmd`、`tools --json` 全集、`fcmd.api` SDK，并把 `fcmd.exe` 与 wheel
  做 17 组同源对照；不过就不签名、不上传；
- `checksum` → `sign` → `wait-release` → `upload-release-assets` → `verify-release-assets`：产出
  `SHA256SUMS-windows.txt` + `.minisig`，等 `release-linux` 建好 Release 后补 4 个附件并回查。

本机只负责 PyPI 单点写入（任意系统均可；**不再编译 Windows 产物、不签名、不传 Release 附件**）。
正常发版直接跑 `fcmd release --apply`（从 main 的版本提交开始，一条命令走完全程）；tag 已经推送、
只需补发后半场时，在**发版提交**（tag 指向 HEAD、工作区干净）上执行：

```bash
fcmd release --publish --dry-run   # 只打印发布步骤，不取回、不联网
fcmd release --publish             # 等 4 条 tag 流水线全绿 → 等附件齐 → 取回校验 → 一次性发 PyPI → 回查
```

`--publish` 依次完成：等 4 条 tag 流水线（release-linux / release-aarch64 / release-musllinux /
release-windows）全绿（最多 30 分钟，任一失败立即报错并给日志链接）→ 等 Release 上 15 个附件齐
（最多 10 分钟）→ 取回 Release 上的 11 个文件（四平台 wheel、sdist、两份二进制归档、四份校验清单，
校验和清单每次重新取回）→ 按四份 `SHA256SUMS*.txt` 逐条校验 → `uv publish` 一次性上传 5 个文件 → 回查 PyPI。

发布默认发**版本文件里的当前版本**（`--apply` 之后就发刚打的那个 tag），要补更早的版本才用
`--version X.Y.Z`。`--apply` 之后又提交了别的东西时，tag 已经不在 HEAD 上：先
`git worktree add ../fcmd-publish vX.Y.Z`（或 `git checkout vX.Y.Z`）到该 tag 上发布，
别在 main 上硬跑——预检会以「tag 不指向当前提交」拒绝。

预检会拒绝：工作区不干净（`--publish`）、tag 不指向 HEAD、版本未同步、缺 `CNB_TOKEN`（需要
Release 与提交状态只读权限）、缺 `curl`、缺 PyPI 凭据或上传工具。PyPI 凭据优先 `PYPI_TOKEN`，
否则读 `~/.pypirc`；两者都没有会直接报错，不再静默跳过取回与上传。CNB 远端推分支后的 push 门禁
失败时不会创建 tag；tag 流水线失败时不会写 PyPI。`.git/fcmd-release` 只在整次流程成功后清除，
中途失败会保留以便同一版本续发。

失败时按阶段单独重试（`--ci` 是隐藏参数，供流水线与排障使用）：

```bash
fcmd release --ci wheel --target x86_64-pc-windows-msvc --expected win_amd64
fcmd release --ci binary --target x86_64-pc-windows-msvc
fcmd release --ci checksum --sums SHA256SUMS-windows.txt
fcmd release --ci sign --sums SHA256SUMS-windows.txt
fcmd release --ci collect            # 只取回 + 校验，不发布
fcmd release --ci publish-pypi       # 只发 dist/ 里已有的文件（手动恢复用）
fcmd release --ci upload-assets      # 校验 dist/ 后幂等补传 Release 缺失附件（需 CNB_BRANCH）
fcmd release --ci verify-windows
```

Release 附件缺件而本地 `dist/` 已按四份 `SHA256SUMS*.txt` 校验过时，用显式恢复分支补传
（默认 `--apply` / `--publish` 仍不传 Release 附件，ADR 0022 I4 成立）：

```bash
fcmd release --republish-assets      # 校验 dist/ → 比对 Release → 缺则传 / 同则跳 / 异则冲突 → 回查
```

`--republish-assets` 只支持 fcmd 画像，针对版本文件里的当前版本 `vX.Y.Z`：本地必须备齐 15 个
期望附件（产物与校验和优先 `dist/`，签名兜底仓库根，`RELEASE_NOTES.md` 优先取
`docs/releases/vX.Y.Z.md`、其次根文件），且 Release 已由 tag 流水线创建；缺失上传、同名同哈希跳过、
同名异哈希报 `release.asset-conflict` 退 5（只有显式 `--replace-assets` 才替换）；上传后逐个下载回算
SHA256 回查。隐藏阶段 `--ci upload-assets` 复用同一套校验 / 比对 / 回查逻辑，供流水线或排障调用。

`--ci checksum` 默认写 `SHA256SUMS.txt`，Windows 清单必须显式给 `--sums SHA256SUMS-windows.txt`；
`--target` 缺省取本机 host triple，不影响既有 Linux/Windows 本机构建。`--ci collect` 会把 Release 上的
产物取回 `dist/` 并逐条核对校验和，适合发版卡住时先确认「字节对不对」。本机的 `make wheel` / `make binary`
仍可用于开发自测，但不参与发版流水线。

### 4.2 安装包类画像（wslman）

`fcmd release` 也能处理同级仓库 `wslman`（[ADR 0038](adr/0038-release-installer-assets-and-wslman.md)）：
该画像跳过 PyPI，安装包只能在 Windows 本机构建与上传（CNB 没有 Windows 节点，tag 校验保持只读）。

```bash
fcmd release --root F:\Dev\wslman             # 预演：预检 + 计划，不写文件、不联网
fcmd release --root F:\Dev\wslman --check     # 只跑预检
fcmd release --root F:\Dev\wslman --apply     # Windows：版本同步 → 说明 → 门禁 → 提交 → 打包 → 自检 → 推分支 → 等 push 门禁 → tag → 等 release-check → 上传 → 回查
fcmd release --root F:\Dev\wslman --publish   # 只补后半场：等 release-check 全绿 → 从 release/ 幂等补发附件 → 回查
fcmd release --root F:\Dev\wslman --status    # 本地 release/ 与 CNB Release 对照
```

- **顺序与同源**：4 个版本落点（`Cargo.toml`、`apps/desktop/src-tauri/Cargo.toml`、`apps/desktop/package.json`、`apps/desktop/src-tauri/tauri.conf.json`）与两份 `Cargo.lock` 同步后提交；`package` / `artifacts` 在已提交的干净树上调用 `scripts/package.ps1` 与 `scripts/verify-artifacts.ps1`（构建 / 自检规则的唯一真源），构建窗口内 HEAD 或工作树变化就拒绝打 tag；`release/` 必须在 `.gitignore` 里。
- **产物校验**：上传前校验 `release/` 里 `WSLMan_<ver>_<arch>-setup.exe`（≤ 10 MiB）、`WSLMan_<ver>_<arch>-portable.zip` 与清单齐全、清单恰好覆盖期望文件且哈希与字节一致；缺失退 3（`release.artifact-missing`），不符退 5（`release.artifact-mismatch`）。`files` 与 `manifest` 支持 `{version}` / `{arch}` / `{arch_suffix}` 占位：`{arch_suffix}` 在 x64 为空、其余架构为 `-<arch>`；内置 wslman 清单 `SHA256SUMS{arch_suffix}.txt` 因此展开为 x64 `SHA256SUMS.txt`、arm64 `SHA256SUMS-arm64.txt`（与 arm64 独立命名规则对齐，wslman 打包脚本需同步产出独立清单）。
- **幂等上传（冗余发布）**：与 Release 已有附件的 SHA256 比对——缺失 → 上传；同名同哈希 → 跳过（重跑 no-op）；同名异哈希 → 默认 `release.asset-conflict` 退 5，只有显式 `--replace-assets` 才替换；清单最后上传；上传后重列附件并下载回算 SHA256 回查。输出按「补传 / 替换 / 同哈希跳过」分别计数并点名附件，例如只换 setup 时显示「替换 1 个（…setup.exe）；跳过 1 个同哈希（…portable.zip）」，全部一致时显示「全部跳过：N 个附件哈希一致（…）」。Release 不存在时自动创建（草稿上传完再发布）。需要 `CNB_TOKEN` 具备 Release 写权限与 `curl`。
- **可选清单签名**：在画像 `[release.installer]` 写 `sign_manifest = true` 后，上传前用 `minisign` 给展开后的清单（x64 为 `SHA256SUMS.txt`，arm64 为 `SHA256SUMS-arm64.txt`）生成 `<manifest>.minisig`（附加在清单后上传并回查）；需要 `minisign` 命令与 `MINISIGN_SECRET_KEY`（或 `~/.fcmd-release/minisign.key`）。清单字节未变且远端已有签名时沿用远端签名，避免 minisign 时间戳导致重跑冲突；默认关闭。
- **门禁 context**：默认内置画像的 push 门禁为 `governance · 文档 / ADR / 约束`、`rust · fmt / clippy / test`、`ui · svelte-check / build / 体积`、`audit · 依赖漏洞（OSV）`，tag 门禁为 `release-check · 只读`；可在 `~/.fcmd/profiles/wslman.toml` 整份覆盖（见 §4.3）。
- **人工卡点**：打 tag、建 Release 仍须当轮授权；安装 / 卸载冒烟仍由人工在真实 Windows 上完成。
- **已知风险**：CNB 写接口与上述中文 context 首次真跑需实测；接口集中在 `release/cnb.rs`，失败会带 HTTP 状态与 context 名；非 Windows 上 `--apply` 在预检直接退 3。

### 4.3 仓库画像配置（`$FCMD_HOME/profiles/`）

`release` 与 `toolchain` 的仓库画像默认以内嵌 TOML 提供（`fcmd` / `speeda` / `wslman`），
也可以写到 `$FCMD_HOME/profiles/<id>.toml`（缺省 `~/.fcmd/profiles/<id>.toml`，`FCMD_HOME` 环境变量优先）：

- **文件名即画像 id**；同名文件**整份替换**内置画像（不做字段级合并），不同 id 是新增自定义画像。
- 覆盖内置画像时不会自动补回 `[release]` / `[[tool]]` 段：例如只写 `release` 段覆盖 `wslman.toml` 后，
  `release` 用新配置，`toolchain` 会报 `profile.unsupported`（退 3）；需要两边都用就同时写两段。
- 自定义画像可加声明式 `[detect]` 自动识别（`all` 全存在、`any` 任一存在、`none` 全不存在、
  `package_prefix = { path, value }` 要求 Cargo 包名以 `value` 开头；路径必须是仓库内相对路径）。
  也可写顶层 `schema_version = 2` + `repos = ["~/Dev/wslman", "F:/Dev/other"]` 按仓库路径映射（绝对路径或 `~/`，`~` 指用户目录）；
  `repos` 只对用户画像生效且需要 `schema_version = 2`。自动识别优先级：显式 `--profile` > 用户 `repos` 路径映射（优先于 `[detect]`，多个画像映射同一路径报 `profile.ambiguous`）> 用户 `[detect]` > 内置三仓库布局；多个用户画像同时命中报 `profile.ambiguous`（退 3）。
- 也可以用 `fcmd release --profile <id>` / `fcmd toolchain --profile <id>` 显式选择（`auto` 或省略按上述规则自动识别）。
- 画像顶层 `schema_version` 缺省按 1 处理，当前内置画像与最新支持版本均为 2：`0` 或高于当前支持版本报 `profile.invalid`；后者提示升级 fcmd（`schema_version` 过高通常说明画像来自更新版本）。用 `repos` 但 `schema_version < 2` 同样报 `profile.invalid` 并提示加 `schema_version = 2`。
- 解析 / 校验失败退 3（`profile.invalid`，消息带文件路径与迁移提示：可用 `fcmd config profile show <id>` 对照内置示例，备份后用 `fcmd config profile init <id> --force` 重新导出），未知 id 退 3（`profile.unknown`），
  缺消费段退 3（`profile.unsupported`），冲突退 3（`profile.ambiguous`）；坏画像文件不会静默回退内置。
- 发现与导出：`fcmd config profile list` 列出内置 / 用户 / 覆盖画像与所含段（JSON 含 `schema_version` 与 `repos`）；`fcmd config profile show <id>`
  输出生效 TOML（用户覆盖读文件，否则内置）；`fcmd config profile init <id>` 把内置画像导出到
  `~/.fcmd/profiles/<id>.toml`（已存在退 3 `profile.exists`，`--force` 覆盖）；`fcmd doctor` 的 `profiles`
  项会报告画像目录加载状态（坏画像 `ok:false`，不阻断 `doctor --advisory`）。
- 字段 schema 与完整 wslman 示例见 [ADR 0039](adr/0039-configurable-repo-profiles.md)；`config.toml`
  仍只管理 `output` / `color` / `quiet` 三个全局开关（ADR 0004）。`[release.installer]` 可加
  `sign_manifest = true` 启用清单 minisign 签名（见 §4.2）。

最小自定义画像示例（`[detect]` 自动识别 + `toolchain` 体检）：

```toml
# ~/.fcmd/profiles/ci.toml
schema_version = 2
title = "CI 体检"
# repos = ["~/work/myrepo"]      # 可选：按仓库路径映射，优先于 [detect]
[detect]
all = ["pyproject.toml"]
none = ["apps/desktop/src-tauri/tauri.conf.json"]
[[tool]]
id = "git"
min = "2.20"
why = "拉取源码"
fix = "装 Git"
```

覆盖 wslman 安装包模板 / 门禁的推荐方式：先从 ADR 0039 复制完整 `[release]` 示例到
`~/.fcmd/profiles/wslman.toml`，改 `title`、`push_gates`、`tag_gates`、`[release.installer]` 中的
`files` / `package` / `artifacts` 或 `[release.next_steps]`（`{notes_rel}` 会替换成
`docs/releases/vX.Y.Z.md`），再跑 `fcmd release --root <wslman> --check` 复核。

## 5. 发布后核对

- [ ] `fcmd release --status` 退 0（三处齐全：PyPI 覆盖 `win_amd64` / `manylinux_2_34_x86_64` /
      `manylinux_2_34_aarch64` / `musllinux_1_2_x86_64` / `.tar.gz`，Release 附件 15 个齐全）；
- [ ] `uvx fcmd --version` 输出新版本（换一台没装过 fcmd 的机器）；
- [ ] `uvx fcmd doctor` 在 Windows 与 Linux 各跑一次；
- [ ] `release-windows` 流水线全绿（`smoke` 里 Wine 冒烟通过）；迁移后的首个版本再在真实 Windows 上复核一次
      `make wheel-smoke` / `installer-smoke`；
- [ ] `cargo audit` 无未处理告警（`make audit`）；
- [ ] 从 sdist 能装起来：`uvx --from ./dist/fcmd-<ver>.tar.gz fcmd --version`（需要 Rust 工具链）；
- [ ] CNB Release 附件含 `SHA256SUMS.txt` / `SHA256SUMS.txt.minisig` / `RELEASE_NOTES.md` / 至少一个 `.whl` /
      Linux 二进制 `*x86_64-unknown-linux-gnu.tar.gz`，以及 `SHA256SUMS-aarch64.txt` 与 `SHA256SUMS-musllinux.txt`（对应流水线跑通时）；
- [ ] Windows 附件含 `fcmd-<ver>-cp310-abi3-win_amd64.whl`、`fcmd-<ver>-x86_64-pc-windows-msvc.zip`、
      `SHA256SUMS-windows.txt` 与 `.minisig`；
- [ ] 从 Release 跑一次 `install.sh` / `install.ps1`，`fcmd --version` 与 tag 一致；
- [ ] `docs/releases/vX.Y.Z.md` 与 tag 一致。

## 6. 回滚

| 场景 | 处理 |
| --- | --- |
| wheel 装不上 / 启动崩溃 | PyPI 上 yank 该版本，发 patch；**不要**覆盖已发布的同版本 |
| 只是文档写错 | 直接改文档，不动版本 |
| 契约破坏性变更出问题 | 回滚代码 + 升 minor 重新发；已在 S0001 承诺的字段不能悄悄删 |

## 7. 已知缺口

- Windows 交叉产物用 Wine + Windows embeddable Python 冒烟，不等于真实 Windows 内核/系统组件；
  v0.5.5 已在真实 Windows 复核 `make wheel-smoke` 与 `install.ps1`，之后 CI 冒烟作为常态门禁；
  `cargo-xwin` 首次构建依赖微软 CRT / SDK 下载源（ADR 0022），之后由 CNB 卷缓存复用；
- CNB 产线产出 `manylinux_2_34`（glibc 2.34+，已按 ADR 0010 定为唯一基线）；Ubuntu 20.04 等老发行版只能从 sdist 构建；
- PyPI 的 sdist：旧项目占用了 0.1.0–0.3.22，这些版本发不了源码包；0.4.0 起恢复（`fcmd-0.4.0.tar.gz` 已上传）；
- aarch64 / musllinux 已接入流水线（`release-aarch64` / `release-musllinux`），首个 tag 实跑通过后才算
  「已支持」；musl 构建靠 `rust:1.100.0-alpine` 镜像自带的工具链，不再在容器里拉 rustup；
- 独立二进制安装器只覆盖 Windows x86_64 与 Linux x86_64；macOS / aarch64 未做（ADR 0014 边界）；
- Windows 没有 Authenticode 签名，SmartScreen 会提示；证书到位前只靠 minisign；
- Linux 二进制在 Debian 12 构建，最低 glibc 未单独验证；老发行版优先 `uvx`；
- 密钥仓库的创建与令牌 / 私钥轮换只能在 CNB Web 端完成，无法纳入仓库脚本。