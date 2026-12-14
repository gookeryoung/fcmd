//! 仓库自检：本仓库的 `docs/adr` 必须能被 `fcmd adr check` 判为通过。
//!
//! 这一条让「落地表悄悄漂掉」在 `cargo test` 里就暴露，
//! 不依赖 CI 是否跑了独立的 adr 流水线（ADR 0015）。

use std::path::Path;
use std::process::Command;

#[test]
fn repo_adrs_pass_check() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let home = std::env::temp_dir().join(format!("fcmd-adr-repo-check-{}", std::process::id()));
    std::fs::create_dir_all(&home).expect("建临时数据目录");

    let output = Command::new(env!("CARGO_BIN_EXE_fcmd"))
        .args(["adr", "check", "--root"])
        .arg(&root)
        .env("FCMD_HOME", &home)
        .env_remove("FCMD_OUTPUT")
        .env_remove("NO_COLOR")
        .env_remove("CLICOLOR_FORCE")
        .output()
        .expect("无法启动 fcmd 二进制");

    assert!(
        output.status.success(),
        "ADR 校验失败：\nstdout：{}\nstderr：{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
