//! `release --status`：本地 dist / CNB Release / PyPI 三处状态自查表。

use super::*;

/// 一个产物的三处状态。`pypi` 为 `None` 表示这个文件本来就不上 PyPI（校验和、签名、说明）。
#[derive(Debug, Clone, Serialize)]
pub(super) struct StatusRow {
    pub(super) name: String,
    pub(super) local: bool,
    pub(super) release: bool,
    pub(super) pypi: Option<bool>,
}

pub(super) fn build_status_rows(
    expected: &[String],
    pypi_expected: &[String],
    local: &[String],
    release: &[String],
    pypi: &[String],
) -> Vec<StatusRow> {
    let has = |names: &[String], name: &String| names.iter().any(|item| item == name);
    expected
        .iter()
        .map(|name| StatusRow {
            name: name.clone(),
            local: has(local, name),
            release: has(release, name),
            pypi: pypi_expected.contains(name).then(|| has(pypi, name)),
        })
        .collect()
}

pub(super) fn render_status(tag: &str, local_label: &str, rows: &[StatusRow]) -> String {
    let width = rows
        .iter()
        .map(|row| row.name.chars().count())
        .max()
        .unwrap_or(0);
    let mut out = format!("{tag}：本地 {local_label} / CNB Release / PyPI\n\n");
    for row in rows {
        let mark = |present: bool| if present { "✓" } else { "·" };
        let pypi = match row.pypi {
            Some(present) => mark(present),
            None => "—",
        };
        out.push_str(&format!(
            "{:<width$}  {}  {}  {}\n",
            row.name,
            mark(row.local),
            mark(row.release),
            pypi,
            width = width
        ));
    }
    out
}

pub(super) fn run_status(ctx: &Ctx, args: &ReleaseArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let root = args.root.as_path();
    let catalog = ProfileCatalog::load(&ctx.home)?;
    let profile = resolve_profile(&catalog, root, args.profile.as_deref())?;
    let version = match args.version.as_deref() {
        Some(raw) => Version::parse(raw).ok_or_else(|| {
            FcmdError::data(format!("版本号不合法：{raw}（要 x.y.z）"))
                .with_code("release.invalid-version")
                .with_hint("版本号使用 X.Y.Z 格式（如 1.2.3）")
        })?,
        None => read_current_version(root)?,
    };
    let tag = format!("v{version}");
    let remote = args
        .remote
        .clone()
        .or_else(|| detect_remote(root))
        .unwrap_or_else(|| "origin".to_string());
    let cnb = cnb_context(root, &remote)?;
    let token = cnb.token.as_deref().ok_or_else(|| {
        FcmdError::precondition("自查要读 CNB Release：设置 CNB_TOKEN（有 repo-release:r 就够）")
            .with_code("release.token-missing")
            .with_hint("设置 CNB_TOKEN（需要 repo-release:r）后重试")
    })?;

    let url = format!("{}/{}/-/releases/tags/{}", cnb.api, cnb.slug, tag);
    let (status, release) = http_json(root, "GET", &url, Some(token), None)?;
    let release_names = match status {
        200 => asset_names(&release),
        // 还没建 Release 不是错误，是「一条流水线都还没跑完」的常态。
        404 => Vec::new(),
        other => {
            return Err(FcmdError::failure(format!(
                "读 CNB Release 失败：HTTP {other}"
            )));
        }
    };
    let pypi_names = if profile.publishes_pypi {
        pypi_names(root, &version)?.unwrap_or_default()
    } else {
        Vec::new()
    };
    let (local_label, local_names) = if let Some(installer) = &profile.installer {
        (installer.dir.as_str(), local_dir_names(&root.join(&installer.dir)))
    } else {
        ("dist", local_dist_names(root))
    };

    let (expected, pypi_expected) = if let Some(installer) = &profile.installer {
        (expected_installer_assets(&version, installer), Vec::new())
    } else {
        (
            expected_release_assets(&version),
            expected_pypi_files(&version),
        )
    };
    let rows = build_status_rows(
        &expected,
        &pypi_expected,
        &local_names,
        &release_names,
        &pypi_names,
    );
    let missing_release = rows
        .iter()
        .filter(|row| !row.release)
        .map(|row| row.name.clone())
        .collect::<Vec<_>>();
    let missing_pypi = rows
        .iter()
        .filter(|row| row.pypi == Some(false))
        .map(|row| row.name.clone())
        .collect::<Vec<_>>();
    let complete = missing_release.is_empty() && missing_pypi.is_empty();

    let value = serde_json::json!({
        "version": version.to_string(),
        "tag": tag,
        "complete": complete,
        "rows": rows,
        "missing": {
            "release": missing_release,
            "pypi": missing_pypi,
        },
    });

    // 先出表再决定成败：缺口在非 JSON 模式下要人眼能看见，JSON 模式下只留一个信封
    // （成功是 data，失败是 error.details）——两个信封叠着打会破坏 H5 的契约。
    if !printer.is_json() {
        let mut text = render_status(&tag, local_label, &rows);
        if !missing_release.is_empty() {
            text.push_str(&format!(
                "\nRelease 缺 {} 项：{}\n",
                missing_release.len(),
                missing_release.join("、")
            ));
        }
        if !missing_pypi.is_empty() {
            text.push_str(&format!(
                "\nPyPI 缺 {} 项：{}\n",
                missing_pypi.len(),
                missing_pypi.join("、")
            ));
        }
        printer.block(&text);
    }

    if complete {
        if printer.is_json() {
            printer.data(&value);
        }
        if profile.publishes_pypi {
            printer.ok(format!("{tag} 已发全：Release 与 PyPI 都齐"));
        } else {
            printer.ok(format!(
                "{tag} 已发全：Release 附件与本地 {local_label}/ 都齐"
            ));
        }
        return Ok(());
    }
    let message = if profile.publishes_pypi {
        format!(
            "{tag} 还没发完：Release 缺 {} 项、PyPI 缺 {} 项",
            missing_release.len(),
            missing_pypi.len()
        )
    } else {
        format!(
            "{tag} 还没发完：Release 缺 {} 项",
            missing_release.len()
        )
    };
    Err(FcmdError::check_failed_with_details(message, value)
        .with_code("release.assets-missing")
        .with_hint("等待 Release 与 PyPI 附件补齐后重试 fcmd release --status"))
}

pub(super) fn asset_names(release: &serde_json::Value) -> Vec<String> {
    release["assets"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item["name"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// PyPI 上这个版本的文件名。`None` 表示这个版本压根还没上传过（404）。
pub(super) fn pypi_names(root: &Path, version: &Version) -> Result<Option<Vec<String>>, FcmdError> {
    let url = format!("https://pypi.org/pypi/fcmd/{version}/json");
    let (status, value) = http_json(root, "GET", &url, None, None)?;
    match status {
        200 => Ok(Some(
            value["urls"]
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item["filename"].as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
        )),
        404 => Ok(None),
        other => Err(FcmdError::failure(format!("PyPI 查询失败：HTTP {other}"))),
    }
}

/// 本机 `dist/` 里的文件名。不按版本过滤：校验和、签名没有版本前缀，
/// 按前缀筛会把它们一起筛掉；调用方只拿它做「这个期望文件名在不在」的查表。
pub(super) fn local_dist_names(root: &Path) -> Vec<String> {
    local_dir_names(&root.join("dist"))
}

pub(super) fn local_dir_names(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect()
}
