//! 单项检查实现：命令、版本、环境变量与平台专属探针。

use super::*;

pub(super) fn evaluate(spec: &Spec, root: &Path) -> Outcome {
    match &spec.check {
        CheckRt::Cmd { min, pin } => check_command(spec, min.as_deref(), pin.as_deref()),
        CheckRt::Bash => check_bash(spec),
        CheckRt::CargoClippy => check_cargo_clippy(spec),
        CheckRt::PowerShell => check_powershell(spec),
        CheckRt::Python => check_python(spec),
        CheckRt::Env => check_env(spec),
        CheckRt::GitRemote => check_git_remote(spec, root),
        CheckRt::Msvc => check_msvc(spec),
        CheckRt::WebView2 => check_webview2(spec),
        CheckRt::SevenZip => check_seven_zip(spec, root),
        CheckRt::NsisCache => check_nsis(spec),
        CheckRt::Dir { rel } => check_dir(spec, root, rel),
        CheckRt::Oras => check_oras(spec, root),
    }
}

pub(super) fn missing(spec: &Spec, detail: impl Into<String>) -> Outcome {
    if spec.optional {
        Outcome::warn(detail, Some(spec.fix.to_string()))
    } else {
        Outcome::fail(detail, Some(spec.fix.to_string()))
    }
}

pub(super) fn check_command(spec: &Spec, min: Option<&str>, pin: Option<&str>) -> Outcome {
    let Some(path) = common::find_command(&spec.id) else {
        return missing(spec, format!("未安装（{}）", spec.why));
    };
    let line = capture(&path, &["--version"]);
    let Some(version) = line.as_deref().and_then(first_version) else {
        return Outcome::warn(
            format!("{}｜读不到版本号", path.display()),
            Some(format!("确认 `{} --version` 能正常输出", spec.id)),
        );
    };

    if let Some(min) = min
        && !version_at_least(&version, min)
    {
        let detail = format!("{}｜{version} 低于 {min}", path.display());
        return if spec.optional {
            Outcome::warn(detail, Some(spec.fix.to_string()))
        } else {
            Outcome::fail(detail, Some(spec.fix.to_string()))
        };
    }

    if let Some(pin) = pin
        && version != pin
    {
        return Outcome::warn(
            format!("{}｜仓库钉的是 {pin}", path.display()),
            Some(format!(
                "rustup override set {pin}（或改 rust-toolchain.toml 后重装）"
            )),
        );
    }

    Outcome::ok_version(Some(version), path.display().to_string())
}

pub(super) fn check_bash(spec: &Spec) -> Outcome {
    let Some(path) = common::find_command("bash") else {
        return missing(spec, format!("未安装（{}）", spec.why));
    };

    let executed = Command::new(&path)
        .args(["-c", "printf fcmd-toolchain-probe"])
        .fcmd_output()
        .map(|output| {
            output.success() && String::from_utf8_lossy(&output.stdout).trim() == BASH_PROBE
        })
        .unwrap_or(false);

    let version = capture(&path, &["--version"]).and_then(|line| first_version(&line));

    if executed {
        Outcome::ok_version(version, path.display().to_string())
    } else {
        Outcome::warn(
            format!(
                "{}｜PATH 上的 bash 静默不执行脚本（Gow win-bash / WSL 存根）",
                path.display()
            ),
            Some("把 Git\\bin 放到 PATH 最前，或始终用 make 而不是直接 bash scripts/…".to_string()),
        )
    }
}

pub(super) fn check_cargo_clippy(spec: &Spec) -> Outcome {
    let Some(cargo) = common::find_command("cargo") else {
        return missing(spec, format!("未安装（随 cargo：{}）", spec.why));
    };

    let output = Command::new(&cargo)
        .args(["clippy", "--version"])
        .fcmd_output();
    match output {
        Ok(output) if output.success() => {
            let text = String::from_utf8_lossy(&output.stdout).to_string();
            let version = first_line(&text).and_then(|line| first_version(&line));
            Outcome::ok_version(version, cargo.display().to_string())
        }
        _ => missing(spec, "cargo clippy 跑不起来（组件没装？）".to_string()),
    }
}

pub(super) fn check_powershell(spec: &Spec) -> Outcome {
    for name in ["powershell", "pwsh"] {
        let Some(path) = common::find_command(name) else {
            continue;
        };
        let Some(version) = capture(
            &path,
            &[
                "-NoProfile",
                "-Command",
                "$PSVersionTable.PSVersion.ToString()",
            ],
        )
        .and_then(|line| first_version(&line)) else {
            continue;
        };
        if version_at_least(&version, "5.1") {
            return Outcome::ok_version(Some(version), path.display().to_string());
        }
        return Outcome::fail(
            format!("{}｜{version} 低于 5.1", path.display()),
            Some(spec.fix.to_string()),
        );
    }
    missing(spec, format!("未安装（{}）", spec.why))
}

pub(super) fn check_python(spec: &Spec) -> Outcome {
    for name in ["python3", "python"] {
        let Some(path) = common::find_command(name) else {
            continue;
        };
        // 用 output() 而不是 status()：Windows 的假 python 会把商店提示打到 stderr，
        // 体检不该把这种噪声漏到用户的终端里。
        let usable = Command::new(&path)
            .args(["-c", "import sys; sys.exit(0)"])
            .fcmd_output()
            .map(|output| output.success())
            .unwrap_or(false);
        if usable {
            let version = capture(&path, &["--version"]).and_then(|line| first_version(&line));
            return Outcome::ok_version(version, path.display().to_string());
        }
    }

    if common::find_command("uv").is_some() {
        return Outcome::ok("由 uv 提供（make wheel 走 uv run）");
    }

    missing(spec, format!("未安装（{}）", spec.why))
}

pub(super) fn check_env(spec: &Spec) -> Outcome {
    match std::env::var_os(&spec.id) {
        Some(value) if !value.is_empty() => Outcome::ok(format!("已设置（{} 字符）", value.len())),
        _ => missing(spec, format!("未设置（{}）", spec.why)),
    }
}

pub(super) fn check_git_remote(spec: &Spec, root: &Path) -> Outcome {
    if common::find_command("git").is_none() {
        return Outcome::warn(
            "git 未安装，无法检查远端".to_string(),
            Some(spec.fix.to_string()),
        );
    }

    let remotes: Vec<String> = gitops::run_git(root, ["remote"])
        .ok()
        .map(|output| {
            String::from_utf8_lossy(&output.stdout)
                .split_whitespace()
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    if remotes.is_empty() {
        Outcome::warn(
            format!("没有配置远端（{}）", spec.why),
            Some(spec.fix.to_string()),
        )
    } else {
        Outcome::ok(remotes.join(" "))
    }
}

#[cfg(windows)]
pub(super) fn check_msvc(spec: &Spec) -> Outcome {
    let program_files = std::env::var("ProgramFiles(x86)")
        .unwrap_or_else(|_| r"C:\Program Files (x86)".to_string());
    let vswhere = Path::new(&program_files)
        .join("Microsoft Visual Studio")
        .join("Installer")
        .join("vswhere.exe");

    if vswhere.is_file() {
        let version = capture(
            &vswhere,
            &[
                "-latest",
                "-products",
                "*",
                "-requires",
                "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
                "-property",
                "installationVersion",
            ],
        )
        .and_then(|line| first_version(&line));
        if let Some(version) = version {
            return Outcome::ok_version(
                Some(version),
                "Visual Studio Build Tools（VC.Tools.x86.x64）".to_string(),
            );
        }
    }

    missing(spec, format!("未装 VC.Tools（{}）", spec.why))
}

#[cfg(not(windows))]
pub(super) fn check_msvc(spec: &Spec) -> Outcome {
    missing(spec, format!("仅 Windows 需要（{}）", spec.why))
}

#[cfg(windows)]
pub(super) fn check_webview2(spec: &Spec) -> Outcome {
    const KEY: &str = r"HKLM\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";

    let version = Command::new("reg")
        .args(["query", KEY, "/v", "pv"])
        .fcmd_output()
        .ok()
        .filter(|output| output.success())
        .and_then(|output| {
            let text = String::from_utf8_lossy(&output.stdout).to_string();
            text.lines()
                .find(|line| line.contains("REG_SZ"))
                .and_then(|line| line.split_whitespace().last().map(str::to_string))
                .and_then(|value| first_version(&value))
        });

    match version {
        Some(version) => Outcome::ok_version(Some(version), "WebView2 Runtime 已安装".to_string()),
        None => missing(spec, format!("未检测到 WebView2（{}）", spec.why)),
    }
}

#[cfg(not(windows))]
pub(super) fn check_webview2(spec: &Spec) -> Outcome {
    missing(spec, format!("仅 Windows 需要（{}）", spec.why))
}

#[cfg(windows)]
pub(super) fn check_seven_zip(spec: &Spec, root: &Path) -> Outcome {
    let mut candidates: Vec<PathBuf> = vec![root.join("scripts/.tools/7z/7z.exe")];
    if let Ok(program_files) = std::env::var("ProgramFiles") {
        candidates.push(Path::new(&program_files).join("7-Zip").join("7z.exe"));
    }
    if let Some(path) = common::find_command("7z") {
        candidates.push(path);
    }

    let mut broken = None;
    for candidate in candidates {
        if !candidate.is_file() {
            continue;
        }
        let Some(dir) = candidate.parent() else {
            continue;
        };
        let sfx = ["7z.sfx", "7zCon.sfx"]
            .iter()
            .map(|name| dir.join(name))
            .find(|path| path.is_file());
        if let Some(sfx) = sfx {
            let name = sfx
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| "sfx".to_string());
            return Outcome::ok(format!("{}（SFX：{name}）", candidate.display()));
        }
        broken = Some(candidate);
    }

    match broken {
        Some(candidate) => Outcome::warn(
            format!("{}｜缺 7z.sfx，便携包打不出来", candidate.display()),
            Some(spec.fix.to_string()),
        ),
        None => missing(spec, format!("未安装（{}）", spec.why)),
    }
}

#[cfg(not(windows))]
pub(super) fn check_seven_zip(spec: &Spec, _root: &Path) -> Outcome {
    missing(spec, format!("仅 Windows 需要（{}）", spec.why))
}

#[cfg(windows)]
pub(super) fn check_nsis(spec: &Spec) -> Outcome {
    let cached = std::env::var("LOCALAPPDATA").ok().map(|dir| {
        Path::new(&dir)
            .join("tauri")
            .join("NSIS")
            .join("makensis.exe")
    });

    match cached {
        Some(path) if path.is_file() => Outcome::ok(path.display().to_string()),
        _ => missing(spec, format!("未缓存（{}）", spec.why)),
    }
}

#[cfg(not(windows))]
pub(super) fn check_nsis(spec: &Spec) -> Outcome {
    missing(spec, format!("仅 Windows 需要（{}）", spec.why))
}

pub(super) fn check_dir(spec: &Spec, root: &Path, rel: &str) -> Outcome {
    if root.join(rel).exists() {
        Outcome::ok(format!("{rel} 可用"))
    } else {
        missing(spec, format!("{}（{}）", rel, spec.why))
    }
}

pub(super) fn check_oras(spec: &Spec, root: &Path) -> Outcome {
    let mut candidates = vec![root.join("scripts/.tools/oras/oras.exe")];
    if let Some(path) = common::find_command("oras") {
        candidates.push(path);
    }

    let Some(bin) = candidates.into_iter().find(|path| path.is_file()) else {
        return missing(spec, format!("未安装（{}）", spec.why));
    };

    let version = capture(&bin, &["version"]).and_then(|line| first_version(&line));
    match version {
        Some(version) if version_at_least(&version, "1.0") => {
            Outcome::ok_version(Some(version), bin.display().to_string())
        }
        _ => Outcome::warn(
            format!("{}｜oras version 输出异常", bin.display()),
            Some(spec.fix.to_string()),
        ),
    }
}

pub(super) fn capture(program: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).fcmd_output().ok()?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    if let Some(line) = first_line(&stdout) {
        return Some(line);
    }
    if !output.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        return first_line(&stderr);
    }
    None
}

pub(super) fn first_line(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}

/// 从任意 `--version` 输出里取第一个版本号（数字与点，去掉尾部点）。
pub(super) fn first_version(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if !bytes[index].is_ascii_digit() {
            index += 1;
            continue;
        }
        let start = index;
        let mut end = index;
        while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.') {
            end += 1;
        }
        let mut candidate = &text[start..end];
        while candidate.ends_with('.') {
            candidate = &candidate[..candidate.len() - 1];
        }
        if !candidate.is_empty() {
            return Some(candidate.to_string());
        }
        index = end;
    }
    None
}

pub(super) fn version_at_least(current: &str, minimum: &str) -> bool {
    let current = version_parts(current);
    let minimum = version_parts(minimum);
    for index in 0..3 {
        let left = current.get(index).copied().unwrap_or(0);
        let right = minimum.get(index).copied().unwrap_or(0);
        if left > right {
            return true;
        }
        if left < right {
            return false;
        }
    }
    true
}

pub(super) fn version_parts(version: &str) -> Vec<u64> {
    version
        .split('.')
        .filter_map(|part| part.parse::<u64>().ok())
        .collect()
}
