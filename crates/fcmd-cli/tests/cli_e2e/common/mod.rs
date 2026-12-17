//! cli_e2e 共享助手：临时目录与 fixture、二进制调用与断言工具。
//!
//! 只依赖编译出来的真实二进制，不 mock。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

pub static FIXTURE_SEQ: AtomicU64 = AtomicU64::new(0);

pub fn fixture_suffix() -> String {
    format!(
        "{}-{}",
        std::process::id(),
        FIXTURE_SEQ.fetch_add(1, Ordering::Relaxed)
    )
}

pub fn base_home() -> &'static PathBuf {
    static HOME: OnceLock<PathBuf> = OnceLock::new();
    HOME.get_or_init(|| {
        let home = std::env::temp_dir().join(format!("fcmd-e2e-{}", std::process::id()));
        std::fs::create_dir_all(&home).expect("建 E2E 临时目录");
        home
    })
}

pub fn fcmd() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fcmd"));
    // 测试隔离（H7）：绝不读用户真实的 ~/.fcmd 配置，也不让外部环境变量改变默认值。
    command
        .env("FCMD_HOME", base_home())
        .env_remove("FCMD_OUTPUT")
        .env_remove("COLUMNS")
        .env_remove("NO_COLOR")
        .env_remove("CLICOLOR_FORCE")
        // CI 平台会注入这些变量；E2E 必须离线、可复现，不能被运行环境里的
        // CNB / PyPI 凭据改变预检结果（release_apply_full_flow 就因此红过）。
        .env_remove("CNB_TOKEN")
        .env_remove("CNB_REPO_SLUG")
        .env_remove("CNB_REPO_SLUG_LOWERCASE")
        .env_remove("CNB_API_ENDPOINT")
        .env_remove("PYPI_TOKEN");
    command
}

pub fn run(args: &[&str]) -> (i32, String, String) {
    let output = fcmd().args(args).output().expect("无法启动 fcmd 二进制");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

pub fn run_with_stdin(args: &[&str], input: &[u8]) -> (i32, String, String) {
    let mut child = fcmd()
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("无法启动 fcmd 二进制");
    child
        .stdin
        .as_mut()
        .expect("stdin 不可用")
        .write_all(input)
        .expect("写入 stdin 失败");
    let output = child.wait_with_output().expect("等待子进程失败");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

pub fn temp_home(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!("fcmd-e2e-config-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).expect("建配置测试目录");
    home
}

pub fn temp_work(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fcmd-e2e-work-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建测试工作目录");
    dir
}

pub fn run_in(home: &Path, args: &[&str]) -> (i32, String, String) {
    let output = fcmd()
        .env("FCMD_HOME", home)
        .args(args)
        .output()
        .expect("无法启动 fcmd 二进制");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

pub fn adr_doc(landed_path: &str, commit: &str) -> String {
    format!(
        "# ADR 0001: 示例决策\n\nStatus: Accepted\n\n## 落地状态\n\n\
         | 期 | 状态 | 代码落点 | 测试 | 提交 |\n\
         | --- | --- | --- | --- | --- |\n\
         | P0 | 已落地 | `{landed_path}` | `tests/a.rs` | `{commit}` |\n\
         | P1 | 未开始 | `src/lib.rs` | — | — |\n\n\
         ## 交接\n\n- 当前阶段：P1\n- 下一步：实现\n"
    )
}

pub fn adr_fixture(name: &str, body: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("fcmd-e2e-adr-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("docs/adr")).expect("建 ADR 目录");
    std::fs::create_dir_all(root.join("src")).expect("建 src");
    std::fs::write(root.join("src/lib.rs"), "").expect("写源文件");
    std::fs::write(root.join("docs/adr/0001-demo.md"), body).expect("写 ADR");
    root
}

/// 发版工具的 fixture：fcmd 布局（workspace 版本 + lock + pyproject），并 `git init` 到 main。
pub fn release_fixture(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("fcmd-e2e-release-{}-{name}", fixture_suffix()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("crates/fcmd-core")).expect("建 fixture 目录");
    std::fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"0.1.0\"\n",
    )
    .expect("写 Cargo.toml");
    std::fs::write(
        root.join("Cargo.lock"),
        "[[package]]\nname = \"fcmd-core\"\nversion = \"0.1.0\"\n",
    )
    .expect("写 Cargo.lock");
    std::fs::write(
        root.join("crates/fcmd-core/Cargo.toml"),
        "[package]\nname = \"fcmd-core\"\nversion.workspace = true\n",
    )
    .expect("写 crate");
    std::fs::write(
        root.join("pyproject.toml"),
        "[project]\nname = \"fcmd\"\ndynamic = [\"version\"]\n",
    )
    .expect("写 pyproject");
    init_git(&root);
    root
}

pub fn init_git(root: &Path) {
    let status = Command::new("git")
        .args(["init", "-q"])
        .current_dir(root)
        .status()
        .expect("无法执行 git init");
    assert!(status.success(), "git init 失败");
    // 空仓库的 HEAD 也要指向 main：CI 的 git 默认分支不一定是 main。
    let _ = Command::new("git")
        .args(["symbolic-ref", "HEAD", "refs/heads/main"])
        .current_dir(root)
        .status();
    // 提交身份只写进 fixture 的 .git/config，不碰用户全局配置。
    for (key, value) in [
        ("user.name", "fcmd-e2e"),
        ("user.email", "fcmd-e2e@example.com"),
    ] {
        let status = Command::new("git")
            .args(["config", key, value])
            .current_dir(root)
            .status()
            .expect("无法执行 git config");
        assert!(status.success(), "git config 失败");
    }
}

pub fn commit_all(root: &Path, message: &str) {
    let added = Command::new("git")
        .args(["add", "-A"])
        .current_dir(root)
        .status()
        .expect("无法执行 git add");
    assert!(added.success(), "git add 失败");
    let committed = Command::new("git")
        .args(["commit", "-q", "--allow-empty", "-m", message])
        .current_dir(root)
        .status()
        .expect("无法执行 git commit");
    assert!(committed.success(), "git commit 失败");
}

/// 建一个本地裸仓库当 origin，返回它的路径。
pub fn add_bare_remote(root: &Path, name: &str) -> PathBuf {
    let bare =
        std::env::temp_dir().join(format!("fcmd-e2e-remote-{}-{name}.git", fixture_suffix()));
    let _ = std::fs::remove_dir_all(&bare);
    let status = Command::new("git")
        .args(["init", "--bare", "-q"])
        .arg(&bare)
        .status()
        .expect("无法执行 git init --bare");
    assert!(status.success(), "git init --bare 失败");
    let added = Command::new("git")
        .args(["remote", "add", "origin"])
        .arg(&bare)
        .current_dir(root)
        .status()
        .expect("无法执行 git remote add");
    assert!(added.success(), "git remote add 失败");
    let pushed = Command::new("git")
        .args(["push", "-q", "-u", "origin", "main"])
        .current_dir(root)
        .status()
        .expect("无法执行 git push");
    assert!(pushed.success(), "git push 失败");
    bare
}

/// speeda 布局：7 个版本落点 + README 下载链接。
pub fn speeda_fixture(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("fcmd-e2e-speeda-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("apps/desktop/src-tauri")).expect("建 desktop 目录");
    std::fs::create_dir_all(root.join("apps/desktop/src")).expect("建界面目录");
    std::fs::create_dir_all(root.join("crates/core")).expect("建 core 目录");
    std::fs::create_dir_all(root.join("docs/releases")).expect("建说明目录");

    std::fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"0.1.0\"\n",
    )
    .expect("写 Cargo.toml");
    std::fs::write(
        root.join("Cargo.lock"),
        "[[package]]\nname = \"speeda-core\"\nversion = \"0.1.0\"\n",
    )
    .expect("写 Cargo.lock");
    std::fs::write(
        root.join("crates/core/Cargo.toml"),
        "[package]\nname = \"speeda-core\"\nversion.workspace = true\n",
    )
    .expect("写 core");
    std::fs::write(
        root.join("apps/desktop/src-tauri/Cargo.toml"),
        "[package]\nname = \"speeda-desktop\"\nversion = \"0.1.0\"\n",
    )
    .expect("写桌面 Cargo.toml");
    std::fs::write(
        root.join("apps/desktop/src-tauri/Cargo.lock"),
        "[[package]]\nname = \"speeda-desktop\"\nversion = \"0.1.0\"\n",
    )
    .expect("写桌面锁");
    std::fs::write(
        root.join("apps/desktop/package.json"),
        "{\n  \"name\": \"speeda-desktop\",\n  \"version\": \"0.1.0\"\n}\n",
    )
    .expect("写 package.json");
    std::fs::write(
        root.join("apps/desktop/src-tauri/tauri.conf.json"),
        "{\n  \"productName\": \"Speeda\",\n  \"version\": \"0.1.0\"\n}\n",
    )
    .expect("写 tauri.conf.json");
    std::fs::write(
        root.join("apps/desktop/src/App.svelte"),
        "<span>v0.1.0</span>\n",
    )
    .expect("写 App.svelte");
    std::fs::write(
        root.join("README.md"),
        "[Release](https://cnb.cool/x/speeda/-/releases/tag/v0.1.0)\n",
    )
    .expect("写 README");
    init_git(&root);
    root
}

/// wslman 布局：4 个版本落点 + 两份 lock + 打包 / 自检钩子脚本；`release/` 被忽略。
pub fn wslman_fixture(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("fcmd-e2e-wslman-{}-{name}", fixture_suffix()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("apps/desktop/src-tauri")).expect("建 desktop 目录");
    std::fs::create_dir_all(root.join("crates/core")).expect("建 core 目录");
    std::fs::create_dir_all(root.join("crates/cli")).expect("建 cli 目录");
    std::fs::create_dir_all(root.join("scripts")).expect("建脚本目录");

    std::fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"0.1.0\"\n",
    )
    .expect("写 Cargo.toml");
    std::fs::write(
        root.join("Cargo.lock"),
        "[[package]]\nname = \"wslman-cli\"\nversion = \"0.1.0\"\n\n\
         [[package]]\nname = \"wslman-core\"\nversion = \"0.1.0\"\n",
    )
    .expect("写 Cargo.lock");
    std::fs::write(
        root.join("crates/core/Cargo.toml"),
        "[package]\nname = \"wslman-core\"\nversion.workspace = true\n",
    )
    .expect("写 core");
    std::fs::write(
        root.join("crates/cli/Cargo.toml"),
        "[package]\nname = \"wslman-cli\"\nversion.workspace = true\n",
    )
    .expect("写 cli");
    std::fs::write(
        root.join("apps/desktop/src-tauri/Cargo.toml"),
        "[package]\nname = \"wslman-desktop\"\nversion = \"0.1.0\"\n",
    )
    .expect("写桌面 Cargo.toml");
    std::fs::write(
        root.join("apps/desktop/src-tauri/Cargo.lock"),
        "[[package]]\nname = \"wslman-core\"\nversion = \"0.1.0\"\n\n\
         [[package]]\nname = \"wslman-desktop\"\nversion = \"0.1.0\"\n",
    )
    .expect("写桌面锁");
    std::fs::write(
        root.join("apps/desktop/package.json"),
        "{\n  \"name\": \"wslman-desktop\",\n  \"version\": \"0.1.0\"\n}\n",
    )
    .expect("写 package.json");
    std::fs::write(
        root.join("apps/desktop/src-tauri/tauri.conf.json"),
        "{\n  \"productName\": \"WSLMan\",\n  \"version\": \"0.1.0\"\n}\n",
    )
    .expect("写 tauri.conf.json");
    std::fs::write(root.join(".gitignore"), "release/\n").expect("写 .gitignore");

    // 离线替身：只读取版本号，按真实 package.ps1 的命名产出占位安装包与清单。
    std::fs::write(
        root.join("scripts/package.ps1"),
        r#"$ErrorActionPreference = 'Stop'
$conf = Get-Content -Raw 'apps/desktop/src-tauri/tauri.conf.json' | ConvertFrom-Json
$ver = $conf.version
$arch = switch ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()) {
    'Arm64' { 'arm64' }
    'X86' { 'x86' }
    default { 'x64' }
}
New-Item -ItemType Directory -Force release | Out-Null
$names = @("WSLMan_${ver}_${arch}-setup.exe", "WSLMan_${ver}_${arch}-portable.zip")
foreach ($name in $names) {
    Set-Content -Path (Join-Path release $name) -Value "wslman fixture $ver $name" -Encoding ascii
}
$lines = foreach ($name in ($names | Sort-Object)) {
    $hash = (Get-FileHash -Algorithm SHA256 (Join-Path release $name)).Hash.ToLower()
    "$hash  $name"
}
Set-Content -Path release/SHA256SUMS.txt -Value $lines -Encoding ascii
"#,
    )
    .expect("写 package.ps1");
    std::fs::write(
        root.join("scripts/verify-artifacts.ps1"),
        r#"$ErrorActionPreference = 'Stop'
if (-not (Test-Path 'release/SHA256SUMS.txt')) { throw 'missing release/SHA256SUMS.txt' }
if (-not (Get-ChildItem release -Filter '*-setup.exe')) { throw 'missing setup' }
if (-not (Get-ChildItem release -Filter '*-portable.zip')) { throw 'missing portable zip' }
"#,
    )
    .expect("写 verify-artifacts.ps1");
    init_git(&root);
    root
}

/// 仓库根：`crates/fcmd-cli` 往上两级。
pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn toolchain_json(args: &[&str]) -> serde_json::Value {
    let (code, stdout, stderr) = run(args);
    assert_eq!(code, 0, "stderr：{stderr}\nstdout：{stdout}");
    serde_json::from_str(stdout.trim()).expect("不是合法 JSON")
}

/// E2E 的 git 测试不读用户全局配置：身份与默认分支都放进临时配置文件。
pub fn git_config() -> &'static PathBuf {
    static CONFIG: OnceLock<PathBuf> = OnceLock::new();
    CONFIG.get_or_init(|| {
        let path = std::env::temp_dir().join(format!("fcmd-e2e-gitconfig-{}", std::process::id()));
        std::fs::write(
            &path,
            "[user]\n\tname = fcmd-e2e\n\temail = fcmd-e2e@example.com\n[init]\n\tdefaultBranch = main\n",
        )
        .expect("写 git 测试配置");
        path
    })
}

pub fn run_git_cli(root: &Path, args: &[&str]) -> (i32, String, String) {
    let output = fcmd()
        .env("GIT_CONFIG_GLOBAL", git_config())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .arg("git")
        .args(args)
        .arg("--root")
        .arg(root)
        .output()
        .expect("无法启动 fcmd 二进制");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

pub fn git_temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fcmd-e2e-git-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建 git 测试目录");
    dir
}

pub const CHECK_LEDGER: &str = "# 硬约束台账\n\n| # | 约束 | 校验 | 来源 |\n|---|---|---|---|\n| H1 | 只有一个入口 | 人工:审查 pyproject.toml | AGENTS.md |\n";

pub const CHECK_MAKE: &str = "case \"$CMD\" in\n  check) cmd_check ;;\n  *) exit 2 ;;\nesac\n";

pub const CHECK_CARGO: &str =
    "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"0.1.0\"\n";

pub const CHECK_PYPROJECT: &str = "[project]\nname = \"fcmd\"\ndynamic = [\"version\"]\n";

pub const CHECK_CRATE: &str = "[package]\nname = \"fcmd\"\nversion.workspace = true\n";

pub const CHECK_ADR: &str = "# ADR 0001: 示例决策\n\nStatus: Accepted\n\n## 落地状态\n\n| 期 | 状态 | 代码落点 | 测试 | 提交 |\n| --- | --- | --- | --- | --- |\n| P0 | 未开始 | `README.md` | — | — |\n\n## 交接\n\n- 当前阶段：P0\n- 下一步：实现\n";

pub fn check_root(name: &str, readme: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = temp_work(&format!("check-{name}"));
    std::fs::write(root.join("README.md"), readme).expect("写 README");
    for (path, body) in files {
        let path = root.join(path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("建目录");
        }
        std::fs::write(path, body).expect("写文件");
    }
    root
}

pub fn forward_slash(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    text.strip_prefix("./").unwrap_or(&text).to_string()
}

pub fn parse_json(stdout: &str) -> serde_json::Value {
    serde_json::from_str(stdout.trim()).expect("不是合法 JSON")
}

pub fn assert_error_envelope(
    args: &[&str],
    expected_exit: i32,
    expected_kind: &str,
    expected_code: &str,
) -> serde_json::Value {
    let (code, stdout, stderr) = run(args);
    assert_eq!(code, expected_exit, "{args:?} 退出码不符；stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["ok"], false, "{args:?} 失败信封 ok 应为 false");
    assert_eq!(value["error"]["kind"], expected_kind, "{args:?}");
    assert_eq!(value["error"]["code"], expected_code, "{args:?}");
    let hint = value["error"]["hint"].as_str().unwrap_or_default();
    assert!(!hint.is_empty(), "{args:?} 缺少非空 hint");
    assert!(!hint.contains('\n'), "{args:?} hint 应为单句");
    value
}

pub fn run_env_in(home: &Path, work: &Path, args: &[&str]) -> (i32, String, String) {
    let output = fcmd()
        .env("FCMD_HOME", home)
        .current_dir(work)
        .args(args)
        .output()
        .expect("无法启动 fcmd 二进制");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

pub fn run_env_stdin_in(
    home: &Path,
    work: &Path,
    args: &[&str],
    input: &[u8],
) -> (i32, String, String) {
    let mut child = fcmd()
        .env("FCMD_HOME", home)
        .current_dir(work)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("无法启动 fcmd 二进制");
    child
        .stdin
        .as_mut()
        .expect("stdin 不可用")
        .write_all(input)
        .expect("写入 stdin 失败");
    let output = child.wait_with_output().expect("等待子进程失败");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

pub fn cmd_yaml_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}
