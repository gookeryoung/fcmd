//! 仓库自检：本仓库的文档与硬约束台账必须能被 `fcmd check` 判为通过。
//!
//! 这一条让「文档漂移、台账说谎」在 `cargo test` 里就暴露，
//! 不依赖 CI 是否跑了治理阶段（ADR 0020）。

use std::path::Path;
use std::process::Command;

#[test]
fn repo_docs_and_ledger_pass_check() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let home = std::env::temp_dir().join(format!("fcmd-check-repo-{}", std::process::id()));
    std::fs::create_dir_all(&home).expect("建临时数据目录");

    let output = Command::new(env!("CARGO_BIN_EXE_fcmd"))
        .args(["check", "--root"])
        .arg(&root)
        .env("FCMD_HOME", &home)
        .env_remove("FCMD_OUTPUT")
        .env_remove("NO_COLOR")
        .env_remove("CLICOLOR_FORCE")
        .output()
        .expect("无法启动 fcmd 二进制");

    assert!(
        output.status.success(),
        "治理门禁失败：\nstdout：{}\nstderr：{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
