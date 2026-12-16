# 安装 fcmd

fcmd 有三种装法，按「要不要长期用」选一种即可：

| 形态 | 命令 | 适合 |
| --- | --- | --- |
| 临时调用 | `uvx fcmd <工具>` | 偶尔用一次，不装 Python 包以外的任何东西 |
| Python 长期安装 | `uv tool install fcmd` | 已经在用 uv / Python |
| 独立二进制 | 本文的安装器 | 不想装 Python 或 Rust；启动更快 |

独立二进制目前只覆盖 **Windows x86_64** 与 **Linux x86_64 (glibc)**；macOS 与 aarch64 不在 P0 范围（ADR 0014）。
三种形态共用同一份 Rust 实现、同一个版本号与同一套 `--json` 契约（[S0002](specs/0002-distribution.md)）。

## 1. 独立二进制

安装器做四件事，任何一步失败都会退出非零，不会留下半成品：

1. 下载 `SHA256SUMS-*.txt` 与它的 minisign 分离签名；
2. 用**内置在脚本里的发布公钥**验签（公钥指纹见 §4）；
3. 校验二进制归档的 SHA-256；
4. 解包、试运行 `fcmd --version`，通过后才写入安装目录。

安装目录只有两个默认值，都不需要管理员 / root：

| 平台 | 默认目录 | 归档 |
| --- | --- | --- |
| Windows | `%LOCALAPPDATA%\fcmd\bin` | `fcmd-<version>-x86_64-pc-windows-msvc.zip` |
| Linux | `~/.local/bin` | `fcmd-<version>-x86_64-unknown-linux-gnu.tar.gz` |

### 1.1 Windows

前置：PowerShell 5.1+、[minisign](https://jedisct1.github.io/minisign/) 在 `PATH` 里。

```powershell
winget install --id jedisct1.minisign -e
```

下载脚本**再运行**（不要把远程脚本直接管道给解释器，否则连脚本本身都没法先看一眼）：

```powershell
Invoke-WebRequest https://cnb.cool/gkzhou/fcmd/-/git/raw/main/scripts/install.ps1 -OutFile install.ps1
powershell -ExecutionPolicy Bypass -File .\install.ps1
```

常用变体：

```powershell
# 指定版本（不带 v 也认）
.\install.ps1 -Version v0.4.2

# 装到别的目录；并把目录写进用户 PATH（卸载会移除）
.\install.ps1 -Dir D:\tools\fcmd -AddToPath

# 从镜像 / 离线目录装（目录里要有 download/v<version>/ 这套布局）
.\install.ps1 -BaseUrl https://mirror.example.com/fcmd

# 卸载：删 fcmd.exe、用户 PATH 中的安装目录项与空目录；不碰 ~/.fcmd
.\install.ps1 -Uninstall
```

默认不改 PATH，只打印一行提示。想把 `%LOCALAPPDATA%\fcmd\bin` 加进用户 PATH，重复运行并加 `-AddToPath`；
这是用户级环境变量，不需要管理员，卸载会移除。

> Windows 还没有 Authenticode 签名，SmartScreen 可能提示「Windows 已保护你的电脑」。
> 这是预期行为：先按 §4 手动验签，再点「更多信息 → 仍要运行」。代码签名证书到位后补这一步（ADR 0014 边界）。

### 1.2 Linux

前置：`curl`（或 `wget`）、`tar`、`sha256sum`、`minisign`。

```sh
# Debian / Ubuntu
sudo apt install minisign
# Fedora
sudo dnf install minisign
```

> Alpine 等 musl 发行版装不了这个二进制：归档是 `x86_64-unknown-linux-gnu`（glibc 动态链接），
> 安装器自检会直接拒绝。这类系统用 `uvx fcmd`，或装 `musllinux` wheel。

```sh
curl -fsSLO https://cnb.cool/gkzhou/fcmd/-/git/raw/main/scripts/install.sh
sh install.sh
```

常用变体：

```sh
# 指定版本；--dir 换目录；--base-url 走镜像
sh install.sh --version v0.4.2
sh install.sh --dir "$HOME/bin"
sh install.sh --base-url https://mirror.example.com/fcmd

# 卸载：删 <dir>/fcmd 与空目录；不碰 ~/.fcmd
sh install.sh --uninstall
```

`~/.local/bin` 不在 `PATH` 时，安装器只打印一行 `export PATH=...`，不改任何 rc 文件。
要长期生效，自行把这一行写进 `~/.profile` / `~/.zshrc`。

Linux 二进制在 CI 的 Debian 12 环境构建，没有单独承诺更老的 glibc。老发行版（如 Ubuntu 20.04）
优先用 `uvx fcmd`，或从 sdist 自行构建（需要 Rust）。

### 1.3 升级

重跑安装脚本即可：新二进制先落到同目录的临时文件，校验通过后原子替换；`$FCMD_HOME`（默认 `~/.fcmd`）与配置不受影响。
没有自动更新，也不建议把安装器放进定时任务。

## 2. Python 包

```bash
uvx fcmd --version          # 临时调用
uv tool install fcmd       # 长期安装，命令进 ~/.local/bin
uv add --dev fcmd          # 项目依赖
```

wheel 覆盖 `win_amd64`、`manylinux_2_34_x86_64`、`manylinux_2_34_aarch64`、`musllinux_1_2_x86_64`，
每个平台一个 abi3 wheel（Python 3.10+）。没有匹配 wheel 时 `pip` / `uv` 会尝试从 sdist 构建，需要 Rust 工具链，
这不是推荐路径。完整矩阵与发布流程见 [S0002](specs/0002-distribution.md) 与 [releasing.md](releasing.md)。

## 3. 发布物清单

每个 GitHub 式的 Release（CNB Release）里，二进制相关文件是：

| 文件 | 作用 |
| --- | --- |
| `fcmd-<version>-x86_64-pc-windows-msvc.zip` | Windows 二进制 + `README.md` + `LICENSE` |
| `fcmd-<version>-x86_64-unknown-linux-gnu.tar.gz` | Linux 二进制 + `README.md` + `LICENSE` |
| `SHA256SUMS.txt` / `SHA256SUMS-windows.txt` | 对应平台产物的 SHA-256 清单 |
| `SHA256SUMS.txt.minisig` / `SHA256SUMS-windows.txt.minisig` | 清单的 minisign 分离签名 |

> 校验文件按平台分开，与 wheel 的 `SHA256SUMS-aarch64.txt` / `SHA256SUMS-musllinux.txt` 是同一套做法：
> 同名附件传进同一个 Release 会互相覆盖。签名文件名是 `<清单文件名>.minisig`。

## 4. 手动验签

安装器内置的公钥（Ed25519）是：

```text
RWQYSjymLmIhV8pLCSMVr9J16kih/l+lyp+dKe8EwAjRxwmocbouT1E7
```

想绕过安装器、自己核对下载到的文件：

```sh
# Linux：先验签，再按清单校验
minisign -V -P "RWQYSjymLmIhV8pLCSMVr9J16kih/l+lyp+dKe8EwAjRxwmocbouT1E7" \
  -m SHA256SUMS.txt -x SHA256SUMS.txt.minisig
sha256sum -c SHA256SUMS.txt --ignore-missing
```

```powershell
# Windows
minisign -V -P "RWQYSjymLmIhV8pLCSMVr9J16kih/l+lyp+dKe8EwAjRxwmocbouT1E7" `
  -m .\SHA256SUMS-windows.txt -x .\SHA256SUMS-windows.txt.minisig
Get-FileHash .\fcmd-0.4.2-x86_64-pc-windows-msvc.zip -Algorithm SHA256
```

只有 SHA-256 清单、没有签名时，不要安装：同源的攻击者可以同时替换二进制和清单。
公钥与 `scripts/minisign.pub` 一致；`installer-smoke` 会在 CI 里校验脚本内置值与它同步。

## 5. 卸载与残留

| 形态 | 卸载 | 配置目录 |
| --- | --- | --- |
| 独立二进制（Windows） | `.\install.ps1 -Uninstall` | 保留，手动删 `%USERPROFILE%\.fcmd` |
| 独立二进制（Linux） | `sh install.sh --uninstall` | 保留，手动删 `~/.fcmd` |
| `uv tool install` | `uv tool uninstall fcmd` | 保留 |
| `uvx` | 无需卸载（uv 缓存） | 保留 |

安装器只删自己写进去的二进制与空目录；`$FCMD_HOME` 里的配置与数据一律不动。

## 6. 常见问题

| 现象 | 原因 | 处理 |
| --- | --- | --- |
| `缺少 minisign` | 没装签名工具 | 按 §1.1 / §1.2 安装后重跑 |
| `签名校验失败：拒绝安装` | 下载被改、版本混用或镜像不完整 | 换回官方地址重试；核对 §4 公钥指纹 |
| `SHA-256 不匹配` | 归档与清单不是同一次发布 | 清掉下载缓存，重跑安装器 |
| Windows SmartScreen 拦截 | 没有 Authenticode 签名 | 先验签，再「更多信息 → 仍要运行」 |
| `fcmd: command not found` | 安装目录不在 PATH | 用安装器打印的 `export` 行，或 `-AddToPath` |
| Linux 报 `GLIBC_2.xx not found` | 发行版太老 | 改用 `uvx fcmd`，或从 sdist 构建 |
| 想装旧版本 | 默认 latest | `--version v0.4.2` / `-Version v0.4.2` |

## 7. 维护者：发布密钥

发布私钥不在仓库里（H9），只存在于 CNB 密钥仓库的 `pypi.yml`（变量 `MINISIGN_SECRET_KEY`）。
第一次配置、轮换与 Windows 交叉编译流水的步骤见 [releasing.md](releasing.md) §0 与 §4。
`make installer-smoke` 不需要私钥：它用临时密钥签本地归档，只验证安装器逻辑。