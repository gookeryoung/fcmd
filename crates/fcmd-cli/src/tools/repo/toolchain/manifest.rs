//! `toolchain.toml` 清单解析：项目自己声明要检查的外部工具。
//!
//! 字段规则与画像文件里的 `[[tool]]` 共用（见 `repo_profile::validate_tools`）。

use crate::tools::repo_profile::{RawTool, validate_tools};

use super::*;

/// `toolchain.toml`：项目自己声明要检查什么，不必往 fcmd 里加画像。
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ManifestDoc {
    #[serde(default)]
    pub(super) tool: Vec<RawTool>,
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
    let defs = validate_tools(doc.tool).map_err(FcmdError::data)?;
    Ok(defs.iter().map(spec_from_def).collect())
}