<#
.SYNOPSIS
  fcmd 独立二进制安装器（Windows x64，ADR 0014 P0）。

.DESCRIPTION
  下载 SHA256SUMS-windows.txt 与 minisign 签名 → 用内置公钥验签 → 校验 zip 哈希 →
  解包、试运行 → 安装到 %LOCALAPPDATA%\fcmd\bin。任何一步失败都不落半成品。

  不要求管理员；默认不改 PATH，只有显式 -AddToPath 才写用户 PATH。
  卸载只删二进制与空安装目录，不碰 $env:FCMD_HOME / ~/.fcmd。

.PARAMETER Version
  指定版本（v0.4.2 或 0.4.2），默认 latest。

.PARAMETER Dir
  安装目录，默认 %LOCALAPPDATA%\fcmd\bin。

.PARAMETER BaseUrl
  发布地址（镜像 / 离线包用），默认 CNB Release。

.PARAMETER Uninstall
  卸载：删除 fcmd.exe、用户 PATH 中的安装目录项与空目录。

.PARAMETER AddToPath
  安装后把安装目录追加到用户 PATH（可逆，卸载会移除）。

.PARAMETER NoPathHint
  不打印 PATH 提示。

.EXAMPLE
  irm https://cnb.cool/gkzhou/fcmd/-/git/raw/main/scripts/install.ps1 -OutFile install.ps1
  .\install.ps1

.EXAMPLE
  .\install.ps1 -Version v0.4.2 -AddToPath

.EXAMPLE
  .\install.ps1 -Uninstall
#>
[CmdletBinding()]
param(
    [string]$Version = "latest",
    [string]$Dir = "",
    [string]$BaseUrl = "",
    [switch]$Uninstall,
    [switch]$AddToPath,
    [switch]$NoPathHint
)

$ErrorActionPreference = "Stop"

# 发布公钥（Ed25519）。与 scripts/minisign.pub 保持一致，由 installer-smoke 校验同步。
$MinisignPubKey = "RWQYSjymLmIhV8pLCSMVr9J16kih/l+lyp+dKe8EwAjRxwmocbouT1E7"
$DefaultBaseUrl = "https://cnb.cool/gkzhou/fcmd/-/releases"

try {
    [Net.ServicePointManager]::SecurityProtocol =
        [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
} catch {
    # 新版 PowerShell 默认已启用 TLS 1.2，忽略即可。
}

if (-not $Dir) {
    $Dir = Join-Path $env:LOCALAPPDATA "fcmd\bin"
}
if (-not $BaseUrl) {
    $BaseUrl = $DefaultBaseUrl
}
$BaseUrl = $BaseUrl.TrimEnd("/")
$Dir = [IO.Path]::GetFullPath($Dir)
$dest = Join-Path $Dir "fcmd.exe"

function Remove-UserPathEntry {
    param([string]$Entry)
    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $parts = @($userPath -split ";" | Where-Object { $_ -and $_ -ne $Entry })
    [Environment]::SetEnvironmentVariable("Path", ($parts -join ";"), "User")
}

if ($Uninstall) {
    if (Test-Path -LiteralPath $dest) {
        Remove-Item -LiteralPath $dest -Force
        Write-Host "已删除 $dest"
    } else {
        Write-Host "未找到 $dest（可能装在别的目录，用 -Dir 指定）"
    }
    Remove-UserPathEntry -Entry $Dir
    if (Test-Path -LiteralPath $Dir) {
        $left = @(Get-ChildItem -LiteralPath $Dir -Force -ErrorAction SilentlyContinue)
        if ($left.Count -eq 0) {
            Remove-Item -LiteralPath $Dir -Force
            Write-Host "已删除空目录 $Dir"
        }
    }
    Write-Host "未改动 `$env:FCMD_HOME / ~/.fcmd"
    exit 0
}

if ($Version -ne "latest") {
    if ($Version -notmatch "^v?[0-9][0-9A-Za-z._-]*$") {
        throw "版本号不合法：$Version"
    }
    if (-not $Version.StartsWith("v")) {
        $Version = "v$Version"
    }
}

if ($Version -eq "latest") {
    $base = "$BaseUrl/latest/download"
} else {
    $base = "$BaseUrl/download/$Version"
}

$sumsName = "SHA256SUMS-windows.txt"
$tmp = Join-Path ([IO.Path]::GetTempPath()) ("fcmd-install-" + [Guid]::NewGuid().ToString("N"))

function Save-RemoteFile {
    param([string]$Url, [string]$Path)
    if ($Url -like "file://*") {
        $local = ([Uri]$Url).LocalPath
        Copy-Item -LiteralPath $local -Destination $Path -Force
        return
    }
    Invoke-WebRequest -Uri $Url -OutFile $Path -UseBasicParsing
}

New-Item -ItemType Directory -Path $tmp | Out-Null
try {
    $minisign = Get-Command minisign -ErrorAction SilentlyContinue
    if (-not $minisign) {
        throw "缺少 minisign，无法验证发布签名。安装：winget install --id jedisct1.minisign -e"
    }

    $sumsPath = Join-Path $tmp $sumsName
    $sigPath = "$sumsPath.minisig"
    Write-Host "下载校验文件：$base/$sumsName"
    Save-RemoteFile -Url "$base/$sumsName" -Path $sumsPath
    Save-RemoteFile -Url "$base/$sumsName.minisig" -Path $sigPath

    # 先验签，再信任校验文件里的任何内容（I1）。
    & $minisign.Source -V -q -P $MinisignPubKey -m $sumsPath -x $sigPath
    if ($LASTEXITCODE -ne 0) {
        throw "签名校验失败：拒绝安装"
    }

    $line = Get-Content -LiteralPath $sumsPath |
        Where-Object { $_ -match "^\S+\s+fcmd-\d[^\s]*x86_64-pc-windows-msvc\.zip$" } |
        Select-Object -First 1
    if (-not $line) {
        throw "$sumsName 里没有 Windows x64 二进制归档"
    }
    $fields = $line -split "\s+"
    $expected = $fields[0].ToLower()
    $asset = $fields[1]

    $zipPath = Join-Path $tmp $asset
    Write-Host "下载二进制：$base/$asset"
    Save-RemoteFile -Url "$base/$asset" -Path $zipPath

    $actual = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash.ToLower()
    if ($expected -ne $actual) {
        throw "SHA-256 不匹配：期望 $expected，实际 $actual"
    }

    $unpack = Join-Path $tmp "unpack"
    Expand-Archive -LiteralPath $zipPath -DestinationPath $unpack -Force
    $exe = Join-Path $unpack "fcmd.exe"
    if (-not (Test-Path -LiteralPath $exe)) {
        throw "压缩包结构不正确：找不到 fcmd.exe"
    }

    $assetVersion = $asset -replace "^fcmd-([^-]+)-x86_64-pc-windows-msvc\.zip$", '$1'
    $reported = (& $exe --version | Select-Object -First 1)
    if ($LASTEXITCODE -ne 0 -or $reported -ne "fcmd $assetVersion") {
        throw "二进制自检失败：期望 'fcmd $assetVersion'，实际 '$reported'"
    }

    New-Item -ItemType Directory -Force -Path $Dir | Out-Null
    $staged = "$dest.tmp"
    Copy-Item -LiteralPath $exe -Destination $staged -Force
    Move-Item -LiteralPath $staged -Destination $dest -Force

    Write-Host "已安装 fcmd $assetVersion → $dest"

    if ($AddToPath) {
        $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
        $parts = @($userPath -split ";" | Where-Object { $_ })
        if ($parts -notcontains $Dir) {
            [Environment]::SetEnvironmentVariable("Path", (($parts + $Dir) -join ";"), "User")
        }
        $env:Path = "$Dir;$env:Path"
        Write-Host "已把 $Dir 加入用户 PATH（新开的终端生效）"
    } elseif (-not $NoPathHint) {
        $current = @($env:Path -split ";")
        if ($current -notcontains $Dir) {
            Write-Host "提示：$Dir 不在当前 PATH 里。本次会话可用："
            Write-Host "  `$env:Path = `"$Dir;`$env:Path`""
            Write-Host "长期生效：重新运行并加 -AddToPath（只改用户 PATH，不需要管理员）。"
        }
    }

    Write-Host "卸载：.\install.ps1 -Uninstall -Dir `"$Dir`""
} finally {
    Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
}