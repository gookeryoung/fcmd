//! `toolchain.toml` 清单解析：项目自己声明要检查的外部工具。

use super::*;

/// `toolchain.toml`：项目自己声明要检查什么，不必往 fcmd 里加画像。
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ManifestDoc {
    #[serde(default)]
    pub(super) tool: Vec<ManifestTool>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ManifestTool {
    pub(super) id: String,
    #[serde(default)]
    pub(super) min: Option<String>,
    #[serde(default)]
    pub(super) scope: Option<String>,
    #[serde(default)]
    pub(super) optional: bool,
    #[serde(default)]
    pub(super) why: Option<String>,
    #[serde(default)]
    pub(super) fix: Option<String>,
    #[serde(default)]
    pub(super) os: Option<String>,
    #[serde(default)]
    pub(super) env: bool,
    #[serde(default)]
    pub(super) dir: Option<String>,
}

pub(super) fn load_manifest(path: &Path) -> Result<Vec<Spec>, FcmdError> {
    let text = std::fs::read_to_string(path)
        .map_err(|err| FcmdError::failure(format!("读不了 {}：{err}", path.display())))?;
    let doc: ManifestDoc = toml::from_str(&text).map_err(|err| {
        FcmdError::data(format!(
            "{} 不是合法的 toolchain.toml：{err}",
            path.display()
        ))
    })?;
    if doc.tool.is_empty() {
        return Err(FcmdError::data(format!(
            "{} 里没有 [[tool]] 条目",
            path.display()
        )));
    }

    let mut specs = Vec::with_capacity(doc.tool.len());
    for (index, item) in doc.tool.into_iter().enumerate() {
        let spec = build_spec(item, index)?;
        if specs.iter().any(|existing: &Spec| existing.id == spec.id) {
            return Err(FcmdError::data(format!("[[tool]] 的 id 重复：{}", spec.id)));
        }
        specs.push(spec);
    }
    Ok(specs)
}

pub(super) fn build_spec(item: ManifestTool, index: usize) -> Result<Spec, FcmdError> {
    let id = item.id.trim().to_string();
    if id.is_empty() {
        return Err(FcmdError::data(format!(
            "第 {} 个 [[tool]] 缺少 id",
            index + 1
        )));
    }

    let scope = match item.scope.as_deref().unwrap_or("core") {
        "core" => Scope::Core,
        "build" => Scope::Build,
        "release" => Scope::Release,
        other => {
            return Err(FcmdError::data(format!(
                "{id}：scope 只能是 core / build / release，收到 {other}"
            )));
        }
    };

    let os = match item.os.as_deref().unwrap_or("any") {
        "any" => None,
        "windows" => Some(Os::Windows),
        "unix" => Some(Os::Unix),
        other => {
            return Err(FcmdError::data(format!(
                "{id}：os 只能是 any / windows / unix，收到 {other}"
            )));
        }
    };

    if item.env && item.dir.is_some() {
        return Err(FcmdError::data(format!("{id}：env 与 dir 不能同时设置")));
    }
    if item.min.is_some() && (item.env || item.dir.is_some()) {
        return Err(FcmdError::data(format!("{id}：min 只用于命令检查")));
    }

    let check = if item.env {
        CheckRt::Env
    } else if let Some(dir) = item.dir {
        CheckRt::Dir { rel: dir }
    } else {
        CheckRt::Cmd {
            min: item.min,
            pin: None,
        }
    };

    Ok(Spec {
        why: item
            .why
            .unwrap_or_else(|| format!("{id} 是项目声明的外部依赖")),
        fix: item
            .fix
            .unwrap_or_else(|| format!("装好 {id} 后重试（按项目文档）")),
        id,
        scope,
        optional: item.optional,
        os,
        check,
    })
}
