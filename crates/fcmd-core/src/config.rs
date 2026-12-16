//! `$FCMD_HOME/config.toml`：读取、校验与就地编辑。
//!
//! 现阶段只有三个扁平键（`output` / `color` / `quiet`），因此用 `toml` 做解析、
//! 用逐行替换做写入——写入时保留用户的注释与键顺序，不把文件重排成机器格式。
//!
//! 配置不是「随便放个文件」：解析失败会让除 `doctor` / `config` 外的命令直接退出 3，
//! 避免一个拼写错误被静默忽略。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::context::ColorMode;
use crate::error::FcmdError;

pub const CONFIG_FILE: &str = "config.toml";

/// 输出形态。`text` 是默认；`json` 等价于全局 `--json`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Output {
    #[default]
    Text,
    Json,
}

/// 配置文件里的扁平结构。字段全为 `Option`：没写就是没设置，由上层按优先级补默认。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<Output>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<ColorMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quiet: Option<bool>,
}

/// 可配置的键。顺序也是 `fcmd config list` 的展示顺序。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Output,
    Color,
    Quiet,
}

impl Key {
    pub const ALL: [Key; 3] = [Key::Output, Key::Color, Key::Quiet];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Output => "output",
            Self::Color => "color",
            Self::Quiet => "quiet",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Key::ALL.into_iter().find(|key| key.as_str() == name)
    }
}

/// 一次配置修改。写入前会重新解析整份文件，确保落盘的内容一定是合法 TOML。
#[derive(Debug, Clone, Copy)]
pub enum Change<'a> {
    Set { key: Key, value: &'a str },
    Unset { key: Key },
}

impl Config {
    pub fn is_empty(&self) -> bool {
        self.output.is_none() && self.color.is_none() && self.quiet.is_none()
    }

    /// 文件里的值；未设置返回 `None`。用于 `fcmd config get` / `list`。
    pub fn get(&self, key: Key) -> Option<String> {
        match key {
            Key::Output => self.output.map(|value| match value {
                Output::Text => "text".to_string(),
                Output::Json => "json".to_string(),
            }),
            Key::Color => self.color.map(|value| match value {
                ColorMode::Auto => "auto".to_string(),
                ColorMode::Always => "always".to_string(),
                ColorMode::Never => "never".to_string(),
            }),
            Key::Quiet => self.quiet.map(|value| value.to_string()),
        }
    }
}

pub fn path_in(home: &Path) -> PathBuf {
    home.join(CONFIG_FILE)
}

/// 读取配置。文件不存在视为全默认；存在但读不了 / 解析不了是前置条件错误。
pub fn load(home: &Path) -> Result<Config, FcmdError> {
    let path = path_in(home);
    match std::fs::read_to_string(&path) {
        Ok(text) => parse(&path, &text),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
        Err(err) => Err(FcmdError::precondition(format!(
            "读不了配置文件 {}：{err}",
            path.display()
        ))
        .with_code("config.read-failed")
        .with_hint("检查配置文件路径与读取权限后重试")),
    }
}

pub fn parse(path: &Path, text: &str) -> Result<Config, FcmdError> {
    // Windows 记事本可能写入 BOM；TOML 规范不允许，这里先剥掉。
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    toml::from_str(text).map_err(|err| {
        let rendered = err.to_string();
        let error = FcmdError::precondition(format!("配置文件 {} 无法解析：{err}", path.display()));
        if rendered.contains("unknown field") {
            error
                .with_code("config.unknown-key")
                .with_hint("只使用 output、color、quiet 三个键")
        } else {
            error
                .with_code("config.invalid-toml")
                .with_hint("修正 config.toml 的 TOML 语法后重试")
        }
    })
}

/// 就地修改并落盘，返回修改后的配置。
pub fn edit(home: &Path, change: Change<'_>) -> Result<Config, FcmdError> {
    let path = path_in(home);
    let original = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => {
            return Err(FcmdError::precondition(format!(
                "读不了配置文件 {}：{err}",
                path.display()
            ))
            .with_code("config.read-failed")
            .with_hint("检查配置文件路径与读取权限后重试"));
        }
    };

    let has_bom = original.starts_with('\u{feff}');
    let body = original.strip_prefix('\u{feff}').unwrap_or(&original);
    let eol = if body.contains("\r\n") { "\r\n" } else { "\n" };
    let updated_body = match change {
        Change::Set { key, value } => {
            let rendered = render_value(key, value)?;
            set_line(body, key.as_str(), &rendered, eol)
        }
        Change::Unset { key } => remove_line(body, key.as_str(), eol),
    };
    let updated = if has_bom {
        format!("\u{feff}{updated_body}")
    } else {
        updated_body
    };

    // 先校验再写：用户手写的坏文件不能因为一次 set 变得更坏。
    let config = parse(&path, &updated)?;

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| {
            FcmdError::precondition(format!("建不了目录 {}：{err}", parent.display()))
                .with_code("config.write-failed")
                .with_hint("检查 FCMD_HOME 目录权限后重试")
        })?;
    }
    crate::fsutil::write_atomic(&path, updated.as_bytes()).map_err(|err| {
        FcmdError::precondition(format!("写不了配置文件 {}：{err}", path.display()))
            .with_code("config.write-failed")
            .with_hint("检查配置文件所在目录的权限与占用后重试")
    })?;
    Ok(config)
}

/// 把命令行传入的裸值转成 TOML 字面量，并做取值校验。
fn render_value(key: Key, value: &str) -> Result<String, FcmdError> {
    match key {
        Key::Output => match value {
            "text" | "json" => Ok(format!("\"{value}\"")),
            _ => Err(
                FcmdError::data(format!("output 只能是 text 或 json，收到 {value:?}"))
                    .with_code("config.invalid-value")
                    .with_hint("output 只能是 text 或 json"),
            ),
        },
        Key::Color => match value {
            "auto" | "always" | "never" => Ok(format!("\"{value}\"")),
            _ => Err(FcmdError::data(format!(
                "color 只能是 auto / always / never，收到 {value:?}"
            ))
            .with_code("config.invalid-value")
            .with_hint("color 只能是 auto / always / never")),
        },
        Key::Quiet => match value {
            "true" | "false" => Ok(value.to_string()),
            _ => Err(
                FcmdError::data(format!("quiet 只能是 true 或 false，收到 {value:?}"))
                    .with_code("config.invalid-value")
                    .with_hint("quiet 只能是 true 或 false"),
            ),
        },
    }
}

/// 返回一行的顶层键名；注释与带引号的键不参与编辑。
fn line_key(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    if trimmed.starts_with('#') {
        return None;
    }
    let (key, _) = trimmed.split_once('=')?;
    let key = key.trim();
    if key.is_empty() || key.contains(char::is_whitespace) || key.starts_with('"') {
        return None;
    }
    Some(key)
}

fn set_line(text: &str, key: &str, rendered: &str, eol: &str) -> String {
    let mut out = Vec::new();
    let mut replaced = false;
    for line in text.lines() {
        if line_key(line) == Some(key) {
            if !replaced {
                out.push(format!("{key} = {rendered}"));
                replaced = true;
            }
            continue;
        }
        out.push(line.to_string());
    }
    if !replaced {
        out.push(format!("{key} = {rendered}"));
    }
    join_lines(out, eol)
}

fn remove_line(text: &str, key: &str, eol: &str) -> String {
    let out: Vec<String> = text
        .lines()
        .filter(|line| line_key(line) != Some(key))
        .map(str::to_string)
        .collect();
    join_lines(out, eol)
}

fn join_lines(lines: Vec<String>, eol: &str) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let mut text = lines.join(eol);
    text.push_str(eol);
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_home(name: &str) -> PathBuf {
        let home =
            std::env::temp_dir().join(format!("fcmd-config-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).expect("建临时目录");
        home
    }

    #[test]
    fn missing_file_is_default() {
        let home = temp_home("missing");
        assert_eq!(load(&home).expect("默认配置"), Config::default());
    }

    #[test]
    fn parses_all_keys() {
        let config = parse(
            Path::new("config.toml"),
            "output = \"json\"\ncolor = \"never\"\nquiet = true\n",
        )
        .expect("合法配置");
        assert_eq!(config.output, Some(Output::Json));
        assert_eq!(config.color, Some(ColorMode::Never));
        assert_eq!(config.quiet, Some(true));
    }

    #[test]
    fn unknown_key_is_rejected() {
        let err = parse(Path::new("config.toml"), "colour = \"never\"\n").expect_err("未知键");
        assert_eq!(err.exit_code().as_i32(), 3);
        assert!(err.to_string().contains("config.toml"));
    }

    #[test]
    fn set_preserves_comments_and_other_keys() {
        let home = temp_home("set");
        let path = path_in(&home);
        fs::write(&path, "# 我的配置\ncolor = \"never\"\n").expect("写初值");

        let config = edit(
            &home,
            Change::Set {
                key: Key::Output,
                value: "json",
            },
        )
        .expect("写入 output");

        assert_eq!(config.output, Some(Output::Json));
        assert_eq!(config.color, Some(ColorMode::Never));
        let text = fs::read_to_string(&path).expect("读回");
        assert!(text.contains("# 我的配置"));
        assert!(text.contains("output = \"json\""));
        assert!(text.contains("color = \"never\""));
    }

    #[test]
    fn set_replaces_existing_key_without_duplicating() {
        let home = temp_home("replace");
        fs::write(path_in(&home), "output = \"text\"\noutput = \"text\"\n").expect("写初值");
        let config = edit(
            &home,
            Change::Set {
                key: Key::Output,
                value: "json",
            },
        )
        .expect("改值");
        let text = fs::read_to_string(path_in(&home)).expect("读回");
        assert_eq!(config.output, Some(Output::Json));
        assert_eq!(text.matches("output =").count(), 1);
    }

    #[test]
    fn unset_removes_key_and_keeps_rest() {
        let home = temp_home("unset");
        fs::write(
            path_in(&home),
            "output = \"json\"\nquiet = true\n# 保留我\n",
        )
        .expect("写初值");
        let config = edit(&home, Change::Unset { key: Key::Output }).expect("删除");
        assert!(config.output.is_none());
        assert_eq!(config.quiet, Some(true));
        let text = fs::read_to_string(path_in(&home)).expect("读回");
        assert!(text.contains("# 保留我"));
        assert!(!text.contains("output"));
    }

    #[test]
    fn invalid_value_is_data_error() {
        let err = render_value(Key::Color, "purple").expect_err("非法颜色");
        assert_eq!(err.exit_code().as_i32(), 4);
    }

    #[test]
    fn edit_preserves_bom_and_crlf() {
        let home = temp_home("bom-crlf");
        let path = path_in(&home);
        fs::write(&path, "\u{feff}# 注释\r\ncolor = \"never\"\r\n").expect("写初值");
        let config = edit(
            &home,
            Change::Set {
                key: Key::Output,
                value: "json",
            },
        )
        .expect("写入配置");
        assert_eq!(config.output, Some(Output::Json));
        let bytes = fs::read(&path).expect("读回");
        assert_eq!(
            bytes,
            "\u{feff}# 注释\r\ncolor = \"never\"\r\noutput = \"json\"\r\n".as_bytes()
        );
        edit(&home, Change::Unset { key: Key::Color }).expect("删除配置");
        assert_eq!(
            fs::read(&path).unwrap(),
            "\u{feff}# 注释\r\noutput = \"json\"\r\n".as_bytes()
        );
    }
}
