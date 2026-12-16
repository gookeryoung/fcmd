//! 版本一致性检查：workspace / package / wheel 版本对齐。

use super::*;

const CHECK: &str = "version";
const CRATES: [&str; 3] = ["fcmd-core", "fcmd-cli", "fcmd-py"];

pub(super) fn check(root: &Path) -> Result<Outcome, FcmdError> {
    let cargo_path = root.join("Cargo.toml");
    if !cargo_path.is_file() {
        return Err(FcmdError::precondition(
            "没有找到 Cargo.toml：版本门禁要核对 [workspace.package] 的版本源",
        )
        .with_code("check.missing-version-source")
        .with_hint("用 --root 指向仓库根目录后重试"));
    }
    let pyproject_path = root.join("pyproject.toml");
    if !pyproject_path.is_file() {
        return Err(FcmdError::precondition(
            "没有找到 pyproject.toml：版本门禁要确认它没有写静态版本号",
        )
        .with_code("check.missing-version-source")
        .with_hint("用 --root 指向仓库根目录后重试"));
    }

    let mut problems = Vec::new();
    let mut checked = 0usize;

    // 1) workspace 版本源：Cargo.toml 的 [workspace.package].version
    checked += 1;
    let cargo = parse_toml(root, "Cargo.toml")?;
    let workspace_version = cargo
        .get("workspace")
        .and_then(|workspace| workspace.get("package"))
        .and_then(|package| package.get("version"))
        .and_then(|version| version.as_str());
    let detail_version = match workspace_version {
        Some(version) => format!("workspace = {version}"),
        None => {
            problems.push(Problem::new(
                CHECK,
                "workspace-version",
                "Cargo.toml",
                "缺少 [workspace.package] 的 version",
            ));
            "workspace 版本缺失".to_string()
        }
    };

    // 2) 三个 crate 必须继承 workspace 版本，禁止各自手写。
    for crate_name in CRATES {
        checked += 1;
        let rel = format!("crates/{crate_name}/Cargo.toml");
        if !root.join(&rel).is_file() {
            problems.push(Problem::new(
                CHECK,
                "crate-missing",
                rel,
                "缺少这个 crate 的 Cargo.toml",
            ));
            continue;
        }
        let manifest = parse_toml(root, &rel)?;
        let inherited = manifest
            .get("package")
            .and_then(|package| package.get("version"))
            .and_then(|version| version.get("workspace"))
            .and_then(|workspace| workspace.as_bool())
            .unwrap_or(false);
        if !inherited {
            problems.push(Problem::new(
                CHECK,
                "inherit",
                rel,
                "没有继承 version.workspace（禁止手写版本号）",
            ));
        }
    }

    // 3) pyproject 只能由 maturin 从 Cargo 读版本：dynamic=["version"] 且没有静态 version。
    checked += 1;
    let pyproject = parse_toml(root, "pyproject.toml")?;
    let project = pyproject.get("project");
    let dynamic = project
        .and_then(|project| project.get("dynamic"))
        .and_then(|dynamic| dynamic.as_array())
        .is_some_and(|items| items.iter().any(|item| item.as_str() == Some("version")));
    if !dynamic {
        problems.push(Problem::new(
            CHECK,
            "dynamic-version",
            "pyproject.toml",
            "「[project]」必须写 dynamic = [\"version\"]",
        ));
    }
    if project.and_then(|project| project.get("version")).is_some() {
        problems.push(Problem::new(
            CHECK,
            "static-version",
            "pyproject.toml",
            "「[project]」写了静态 version，会和 Cargo 版本漂开",
        ));
    }

    Ok(Outcome {
        scope: Scope::Version,
        checked,
        detail: format!(
            "{detail_version} · {} 个 crate 继承 · pyproject 动态版本",
            CRATES.len()
        ),
        problems,
        warnings: Vec::new(),
    })
}

fn parse_toml(root: &Path, rel: &str) -> Result<toml::Value, FcmdError> {
    let (text, _) = read_text(&root.join(rel))?;
    toml::from_str(&text).map_err(|err| {
        FcmdError::data(format!("{rel} 不是合法 TOML：{err}"))
            .with_code("check.invalid-toml")
            .with_hint("修正文件中的 TOML 语法后重试")
    })
}
