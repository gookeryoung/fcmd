//! `fcmd ini`：读写 INI 文件的严格子集。
//!
//! 解析支持 `[section]`、`key=value`（读取兼容 `key: value`）、整行 `;` / `#` 注释；
//! 不做插值、多行值、行尾注释与 `DEFAULT` 继承。写入走逐行编辑，保留注释、键顺序、
//! BOM 与 CRLF / LF；`set` 输出不回显值。

use std::io::Read;
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use fcmd_core::paths::machine_path;
use fcmd_core::textfile::TextFile;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::Serialize;

pub const NAME: &str = "ini";

#[derive(Debug, Args)]
pub struct IniArgs {
    #[command(subcommand)]
    pub command: IniCommand,
}

#[derive(Debug, Subcommand)]
pub enum IniCommand {
    /// 读取一个键的值
    Get {
        /// INI 文件；`-` 表示标准输入
        #[arg(value_name = "FILE")]
        file: PathBuf,
        /// 段名
        section: String,
        /// 键名
        key: String,
    },
    /// 列出全部段名（按文件顺序）
    List {
        /// INI 文件；`-` 表示标准输入
        #[arg(value_name = "FILE")]
        file: PathBuf,
    },
    /// 列出一个段里的键名（按文件顺序，去重）
    Keys {
        /// INI 文件；`-` 表示标准输入
        #[arg(value_name = "FILE")]
        file: PathBuf,
        /// 段名
        section: String,
    },
    /// 设置一个键（输出不回显值）
    Set {
        /// INI 文件（必须落盘，不接受 -）
        #[arg(value_name = "FILE", value_parser = parse_writable_file)]
        file: PathBuf,
        /// 段名
        section: String,
        /// 键名
        key: String,
        /// 要写入的值；空串写成空值
        #[arg(value_name = "VALUE", allow_hyphen_values = true)]
        value: String,
        /// 只输出计划，不写盘
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SectionInfo {
    name: String,
    header_line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    section: String,
    key: String,
    value: String,
    line: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Document {
    sections: Vec<SectionInfo>,
    entries: Vec<Entry>,
}

impl Document {
    fn has_section(&self, section: &str) -> bool {
        self.sections.iter().any(|info| info.name == section)
    }

    fn get(&self, section: &str, key: &str) -> Option<&Entry> {
        self.entries
            .iter()
            .rev()
            .find(|entry| entry.section == section && entry.key == key)
    }

    fn keys(&self, section: &str) -> Vec<String> {
        let mut keys: Vec<String> = Vec::new();
        for entry in &self.entries {
            if entry.section == section && !keys.contains(&entry.key) {
                keys.push(entry.key.clone());
            }
        }
        keys
    }
}

#[derive(Debug, Serialize)]
struct GetReport {
    action: &'static str,
    file: String,
    section: String,
    key: String,
    value: String,
}

#[derive(Debug, Serialize)]
struct ListReport {
    action: &'static str,
    file: String,
    sections: Vec<String>,
}

#[derive(Debug, Serialize)]
struct KeysReport {
    action: &'static str,
    file: String,
    section: String,
    keys: Vec<String>,
}

#[derive(Debug, Serialize)]
struct SetReport {
    action: &'static str,
    file: String,
    section: String,
    key: String,
    changed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    dry_run: Option<bool>,
}

fn parse_writable_file(raw: &str) -> Result<PathBuf, String> {
    if raw == "-" {
        Err("INI 文件必须落盘，不接受 -".to_string())
    } else {
        Ok(PathBuf::from(raw))
    }
}

pub fn run(ctx: &Ctx, args: &IniArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);

    match &args.command {
        IniCommand::Get { file, section, key } => {
            validate_section_name(section)?;
            validate_key_name(key)?;
            let (content, file_value) = load(file)?;
            let document = parse(&file_value, &content)?;
            if !document.has_section(section) {
                return Err(missing_section_error(&file_value, section));
            }
            let Some(entry) = document.get(section, key) else {
                return Err(missing_key_error(&file_value, section, key));
            };
            if printer.is_json() {
                printer.data(&GetReport {
                    action: "get",
                    file: file_value,
                    section: section.clone(),
                    key: key.clone(),
                    value: entry.value.clone(),
                });
            } else {
                printer.line(&entry.value);
            }
        }
        IniCommand::List { file } => {
            let (content, file_value) = load(file)?;
            let document = parse(&file_value, &content)?;
            let sections: Vec<String> = document
                .sections
                .iter()
                .map(|info| info.name.clone())
                .collect();
            if printer.is_json() {
                printer.data(&ListReport {
                    action: "list",
                    file: file_value,
                    sections,
                });
            } else {
                for section in sections {
                    printer.line(section);
                }
            }
        }
        IniCommand::Keys { file, section } => {
            validate_section_name(section)?;
            let (content, file_value) = load(file)?;
            let document = parse(&file_value, &content)?;
            if !document.has_section(section) {
                return Err(missing_section_error(&file_value, section));
            }
            let keys = document.keys(section);
            if printer.is_json() {
                printer.data(&KeysReport {
                    action: "keys",
                    file: file_value,
                    section: section.clone(),
                    keys,
                });
            } else {
                for key in keys {
                    printer.line(key);
                }
            }
        }
        IniCommand::Set {
            file,
            section,
            key,
            value,
            dry_run,
        } => {
            validate_section_name(section)?;
            validate_key_name(key)?;
            validate_value(value)?;
            let display = file.display().to_string();
            let file_value = machine_path(file);
            let original = load_file(file, &display)?;
            let (updated, changed) = set_text(&display, &original, section, key, value)?;
            if changed && !dry_run {
                write_file(file, &display, &updated)?;
            }
            if printer.is_json() {
                printer.data(&SetReport {
                    action: "set",
                    file: file_value,
                    section: section.clone(),
                    key: key.clone(),
                    changed,
                    dry_run: dry_run.then_some(true),
                });
            } else if *dry_run {
                if changed {
                    printer.line(format!("将设置 [{section}] {key}"));
                } else {
                    printer.line(format!("[{section}] {key} 已是目标值，不会改动 {display}"));
                }
            } else if changed {
                printer.ok(format!("已设置 [{section}] {key}"));
                printer.detail(ctx.verbosity, format!("写入 {display}"));
            } else {
                printer.line(format!("[{section}] {key} 已是目标值，未改动 {display}"));
            }
        }
    }

    Ok(())
}

fn invalid_line(source: &str, line: usize, reason: &str) -> FcmdError {
    FcmdError::data(format!(
        "{source} 第 {} 行不是合法 INI：{reason}",
        line + 1
    ))
    .with_code("ini.invalid-line")
    .with_hint("INI 只支持 [段]、key=value（读取兼容 key: value）与整行 ; / # 注释，不支持多行值、行尾注释或重复段")
}

fn invalid_name(message: String) -> FcmdError {
    FcmdError::data(message)
        .with_code("ini.invalid-name")
        .with_hint("段名与键名首尾不能有空白；段名不能含 [ ]，键名不能含 = : [ ] 或以 ; / # 开头")
}

fn validate_section_name(section: &str) -> Result<(), FcmdError> {
    if section.is_empty() || section.trim() != section {
        return Err(invalid_name(format!(
            "段名不能为空或带首尾空白：{section:?}"
        )));
    }
    if section
        .chars()
        .any(|ch| matches!(ch, '\r' | '\n' | '\0' | '[' | ']'))
    {
        return Err(invalid_name(format!("段名不合法：{section:?}")));
    }
    Ok(())
}

fn validate_key_name(key: &str) -> Result<(), FcmdError> {
    if key.is_empty() || key.trim() != key {
        return Err(invalid_name(format!("键名不能为空或带首尾空白：{key:?}")));
    }
    if key
        .chars()
        .any(|ch| matches!(ch, '\r' | '\n' | '\0' | '=' | ':' | '[' | ']'))
        || key.starts_with(';')
        || key.starts_with('#')
    {
        return Err(invalid_name(format!("键名不合法：{key:?}")));
    }
    Ok(())
}

fn validate_value(value: &str) -> Result<(), FcmdError> {
    if value.contains(['\r', '\n', '\0']) {
        return Err(FcmdError::data("值不能包含换行、回车或 NUL")
            .with_code("ini.invalid-value")
            .with_hint("改成不含换行、回车或 NUL 的单行值后重试"));
    }
    if value.trim() != value {
        return Err(FcmdError::data("值首尾不能有空白（INI 解析时会裁剪）")
            .with_code("ini.invalid-value")
            .with_hint("去掉值首尾的空白字符后重试"));
    }
    Ok(())
}

/// 解析整份 INI 文本；任何一行不合法都带行号报错。
fn parse(source: &str, text: &str) -> Result<Document, FcmdError> {
    let body = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut sections: Vec<SectionInfo> = Vec::new();
    let mut entries: Vec<Entry> = Vec::new();
    let mut current_section: Option<String> = None;

    for (index, raw_line) in body.lines().enumerate() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') {
            if !trimmed.ends_with(']') {
                return Err(invalid_line(source, index, "段头缺少结尾的 ]"));
            }
            let name = trimmed[1..trimmed.len() - 1].trim();
            if name.is_empty() {
                return Err(invalid_line(source, index, "段名为空"));
            }
            if name.contains(['[', ']', '\0']) {
                return Err(invalid_line(source, index, "段名不能包含 [ ] 或 NUL"));
            }
            if sections.iter().any(|info| info.name == name) {
                return Err(invalid_line(source, index, &format!("段名 {name:?} 重复")));
            }
            sections.push(SectionInfo {
                name: name.to_string(),
                header_line: index,
            });
            current_section = Some(name.to_string());
            continue;
        }
        let Some(section) = current_section.as_deref() else {
            return Err(invalid_line(source, index, "键值对出现在任何段之前"));
        };
        let Some(delimiter) = trimmed.find(['=', ':']) else {
            return Err(invalid_line(source, index, "缺少 = 或 :"));
        };
        let key = trimmed[..delimiter].trim();
        if key.is_empty() {
            return Err(invalid_line(source, index, "键名为空"));
        }
        if key.contains(['\0', '[', ']']) {
            return Err(invalid_line(source, index, "键名不能包含 [ ] 或 NUL"));
        }
        let value = trimmed[delimiter + 1..].trim();
        if value.contains('\0') {
            return Err(invalid_line(source, index, "值不能包含 NUL"));
        }
        entries.push(Entry {
            section: section.to_string(),
            key: key.to_string(),
            value: value.to_string(),
            line: index,
        });
    }

    Ok(Document { sections, entries })
}

fn render_line(key: &str, value: &str) -> String {
    if value.is_empty() {
        format!("{key} =")
    } else {
        format!("{key} = {value}")
    }
}

/// 计划一次 `set`：返回更新后的文本与是否有实际变化；不写盘。
fn set_text(
    source: &str,
    original: &str,
    section: &str,
    key: &str,
    value: &str,
) -> Result<(String, bool), FcmdError> {
    validate_section_name(section)?;
    validate_key_name(key)?;
    validate_value(value)?;
    let document = parse(source, original)?;
    let mut file = TextFile::parse(original);

    let matches: Vec<&Entry> = document
        .entries
        .iter()
        .filter(|entry| entry.section == section && entry.key == key)
        .collect();
    if let Some(first) = matches.first() {
        if matches.len() == 1 && first.value == value {
            return Ok((original.to_string(), false));
        }
        file.lines[first.line] = render_line(key, value);
        for duplicate in matches.iter().skip(1).rev() {
            file.lines.remove(duplicate.line);
        }
        let updated = file.render();
        let changed = updated != original;
        return Ok((updated, changed));
    }

    let Some(section_info) = document.sections.iter().find(|info| info.name == section) else {
        if !file.lines.is_empty() && !file.lines.last().is_some_and(|line| line.trim().is_empty()) {
            file.lines.push(String::new());
        }
        file.lines.push(format!("[{section}]"));
        file.lines.push(render_line(key, value));
        let updated = file.render();
        let changed = updated != original;
        return Ok((updated, changed));
    };

    let next_header = document
        .sections
        .iter()
        .filter(|info| info.header_line > section_info.header_line)
        .map(|info| info.header_line)
        .min()
        .unwrap_or(file.lines.len());
    let mut insert_at = section_info.header_line + 1;
    for (line_index, line) in file
        .lines
        .iter()
        .enumerate()
        .take(next_header)
        .skip(section_info.header_line + 1)
    {
        let trimmed = line.trim();
        if !trimmed.is_empty() && !trimmed.starts_with(';') && !trimmed.starts_with('#') {
            insert_at = line_index + 1;
        }
    }
    file.lines.insert(insert_at, render_line(key, value));
    let updated = file.render();
    let changed = updated != original;
    Ok((updated, changed))
}

fn invalid_utf8(display: &str) -> FcmdError {
    FcmdError::data(format!("INI 文件 {display} 不是合法 UTF-8"))
        .with_code("ini.invalid-utf8")
        .with_hint("把文件保存为 UTF-8 编码后重试")
}

fn missing_file_error(display: &str) -> FcmdError {
    FcmdError::precondition(format!("INI 文件 {display} 不存在"))
        .with_code("ini.missing-file")
        .with_hint("检查文件路径后重试；set 不会自动创建文件")
}

fn missing_section_error(display: &str, section: &str) -> FcmdError {
    FcmdError::precondition(format!("段 [{section}] 未在 {display} 中定义"))
        .with_code("ini.missing-section")
        .with_hint("用 fcmd ini list 查看已有段")
}

fn missing_key_error(display: &str, section: &str, key: &str) -> FcmdError {
    FcmdError::precondition(format!("键 {key} 未在 {display} 的段 [{section}] 中定义"))
        .with_code("ini.missing-key")
        .with_hint("用 fcmd ini keys 查看该段的键")
}

fn resolve_for_read(path: &Path, display: &str) -> Result<PathBuf, FcmdError> {
    fcmd_core::fsutil::resolve_target(path).map_err(|err| {
        let message = format!("无法读取 INI 文件 {display}：{err}");
        if err.is_symlink_precondition() {
            FcmdError::precondition(message)
                .with_code("ini.read-failed")
                .with_hint("检查目标路径的符号链接后重试")
        } else {
            FcmdError::failure(message)
                .with_code("ini.read-failed")
                .with_hint("确认文件存在且有读取权限后重试")
        }
    })
}

/// 读取可落盘的 INI 文件；文件不存在时退出 3。
fn load_file(path: &Path, display: &str) -> Result<String, FcmdError> {
    let target = resolve_for_read(path, display)?;
    match std::fs::read(&target) {
        Ok(bytes) => String::from_utf8(bytes).map_err(|_| invalid_utf8(display)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Err(missing_file_error(display)),
        Err(err) => Err(
            FcmdError::failure(format!("无法读取 INI 文件 {display}：{err}"))
                .with_code("ini.read-failed")
                .with_hint("确认文件存在且有读取权限后重试"),
        ),
    }
}

/// 读取输入文件；路径为 `-` 时读标准输入。返回（内容，JSON 里展示的来源）。
fn load(path: &Path) -> Result<(String, String), FcmdError> {
    if path == Path::new("-") {
        let mut bytes = Vec::new();
        std::io::stdin()
            .lock()
            .read_to_end(&mut bytes)
            .map_err(|err| {
                FcmdError::failure(format!("读取标准输入失败：{err}"))
                    .with_code("ini.read-failed")
                    .with_hint("检查标准输入是否可读后重试")
            })?;
        let content = String::from_utf8(bytes).map_err(|_| invalid_utf8("-"))?;
        return Ok((content, "-".to_string()));
    }
    let display = path.display().to_string();
    let content = load_file(path, &display)?;
    Ok((content, machine_path(path)))
}

fn resolve_for_write(path: &Path, display: &str) -> Result<PathBuf, FcmdError> {
    fcmd_core::fsutil::resolve_target(path).map_err(|err| {
        let message = format!("无法写入 INI 文件 {display}：{err}");
        if err.is_symlink_precondition() {
            FcmdError::precondition(message)
                .with_code("ini.write-failed")
                .with_hint("检查目标路径的符号链接后重试")
        } else {
            FcmdError::failure(message)
                .with_code("ini.write-failed")
                .with_hint("检查目标目录权限与占用后重试")
        }
    })
}

fn write_file(path: &Path, display: &str, content: &str) -> Result<(), FcmdError> {
    // 先解析目标上的符号链接，把错误归类为读取/写入失败。
    let _ = resolve_for_write(path, display)?;
    fcmd_core::fsutil::write_atomic(path, content.as_bytes()).map_err(|err| {
        let message = format!("无法写入 INI 文件 {display}：{err}");
        if err.is_symlink_precondition() {
            FcmdError::precondition(message)
                .with_code("ini.write-failed")
                .with_hint("检查目标路径的符号链接后重试")
        } else {
            FcmdError::failure(message)
                .with_code("ini.write-failed")
                .with_hint("检查目标目录权限与占用后重试")
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sections_comments_and_delimiters() {
        let text = "\u{feff}; 顶部注释\r\n[server]\r\nhost = example.com\r\nport: 8080 # 不是行尾注释\r\n\r\n# 注释\r\n[logs]\r\npath=app;keep=1\r\n";
        let doc = parse("app.ini", text).expect("合法 INI");
        let sections: Vec<&str> = doc.sections.iter().map(|info| info.name.as_str()).collect();
        assert_eq!(sections, vec!["server", "logs"]);
        assert_eq!(
            doc.get("server", "host").expect("host").value,
            "example.com"
        );
        assert_eq!(
            doc.get("server", "port").expect("port").value,
            "8080 # 不是行尾注释"
        );
        assert_eq!(doc.get("logs", "path").expect("path").value, "app;keep=1");
    }

    #[test]
    fn duplicate_keys_last_wins_and_keys_are_unique_in_order() {
        let doc = parse("a.ini", "[s]\nb = 1\na = 2\nb = 3\n").expect("重复键");
        assert_eq!(doc.get("s", "b").expect("b").value, "3");
        assert_eq!(doc.keys("s"), vec!["b", "a"]);
        assert!(!doc.has_section("missing"));
    }

    #[test]
    fn rejects_invalid_lines_with_line_numbers() {
        let cases = [
            ("key = value\n", "第 1 行"),
            ("[section\n", "第 1 行"),
            ("[]\n", "第 1 行"),
            ("[a]\nno delimiter\n", "第 2 行"),
            ("[a]\n=1\n", "第 2 行"),
            ("[a]\n[a]\n", "第 2 行"),
            ("[a\n]\n", "第 1 行"),
            ("[a]\na[b=1\n", "第 2 行"),
            ("[a]\nk=\0bad\n", "第 2 行"),
        ];
        for (text, expected_line) in cases {
            let err = parse("bad.ini", text).expect_err("非法 INI");
            assert_eq!(err.exit_code().as_i32(), 4, "{text:?}");
            assert_eq!(err.code(), Some("ini.invalid-line"), "{text:?}");
            assert!(err.to_string().contains(expected_line), "{text:?} -> {err}");
        }
    }

    #[test]
    fn validates_names_and_values() {
        assert!(validate_section_name("server").is_ok());
        assert!(validate_section_name("服务器").is_ok());
        for bad in ["", " server", "a b ", "[x]", "a]b", "a\nb"] {
            assert_eq!(
                validate_section_name(bad).expect_err("非法段名").code(),
                Some("ini.invalid-name"),
                "{bad:?}"
            );
        }
        assert!(validate_key_name("log_level").is_ok());
        for bad in ["", " key", "a=b", "a:b", "[k]", ";c", "#c", "k\n"] {
            assert_eq!(
                validate_key_name(bad).expect_err("非法键名").code(),
                Some("ini.invalid-name"),
                "{bad:?}"
            );
        }
        for bad in ["a\nb", "a\rb", "a\0b", " padded", "padded ", " "] {
            assert_eq!(
                validate_value(bad).expect_err("非法值").code(),
                Some("ini.invalid-value"),
                "{bad:?}"
            );
        }
        assert!(validate_value("").is_ok());
        assert!(validate_value("a=b:c#d;e").is_ok());
    }

    #[test]
    fn set_updates_existing_line_and_preserves_format() {
        let original = "\u{feff}; 注释\r\n[server]\r\nhost = old\r\n\r\n[other]\r\nx=1\r\n";
        let (updated, changed) =
            set_text("app.ini", original, "server", "host", "new").expect("set");
        assert!(changed);
        assert_eq!(
            updated,
            "\u{feff}; 注释\r\n[server]\r\nhost = new\r\n\r\n[other]\r\nx=1\r\n"
        );
    }

    #[test]
    fn set_noop_keeps_original_format_when_value_matches() {
        let original = "[s]\nkey:  value\n";
        let (updated, changed) = set_text("a.ini", original, "s", "key", "value").expect("noop");
        assert!(!changed);
        assert_eq!(updated, original);
    }

    #[test]
    fn set_collapses_duplicate_keys_in_section() {
        let original = "[s]\n# top\nk = 1\na = keep\nK = other\nk = 2\n\n[t]\nk = 3\n";
        let (updated, changed) = set_text("a.ini", original, "s", "k", "9").expect("折叠重复键");
        assert!(changed);
        assert_eq!(
            updated,
            "[s]\n# top\nk = 9\na = keep\nK = other\n\n[t]\nk = 3\n"
        );
    }

    #[test]
    fn set_inserts_new_key_at_end_of_section_content() {
        let original = "[s]\na = 1\n\n# 下一段说明\n[t]\nb = 2\n";
        let (updated, changed) = set_text("a.ini", original, "s", "c", "3").expect("插入键");
        assert!(changed);
        assert_eq!(updated, "[s]\na = 1\nc = 3\n\n# 下一段说明\n[t]\nb = 2\n");

        let empty_section = "[s]\n\n[t]\na = 1\n";
        let (updated, changed) =
            set_text("a.ini", empty_section, "s", "k", "").expect("空段插入空值");
        assert!(changed);
        assert_eq!(updated, "[s]\nk =\n\n[t]\na = 1\n");
    }

    #[test]
    fn set_appends_new_section_at_eof() {
        let original = "[s]\na = 1";
        let (updated, changed) = set_text("a.ini", original, "t", "b", "2").expect("追加段");
        assert!(changed);
        assert_eq!(updated, "[s]\na = 1\n\n[t]\nb = 2");

        let (updated, changed) = set_text("a.ini", "[s]\na = 1\n", "t", "b", "2").expect("追加段");
        assert!(changed);
        assert_eq!(updated, "[s]\na = 1\n\n[t]\nb = 2\n");
    }

    #[test]
    fn set_new_empty_file_uses_lf_without_bom() {
        let (updated, changed) = set_text("a.ini", "", "s", "k", "v").expect("空文件");
        assert!(changed);
        assert_eq!(updated, "[s]\nk = v\n");
    }

    #[test]
    fn set_rejects_invalid_existing_file_without_producing_text() {
        let err = set_text("a.ini", "[s]\nk = 1\nBROKEN\n", "s", "x", "2").expect_err("坏文件");
        assert!(err.to_string().contains("第 3 行"), "{err}");
        let err = set_text("a.ini", "", "s", "x", "line1\nline2").expect_err("换行值");
        assert_eq!(err.code(), Some("ini.invalid-value"));
    }

    #[test]
    fn set_report_has_no_value_field() {
        let report = SetReport {
            action: "set",
            file: "app.ini".to_string(),
            section: "s".to_string(),
            key: "k".to_string(),
            changed: true,
            dry_run: None,
        };
        let text = serde_json::to_string(&report).expect("序列化");
        assert_eq!(
            text,
            r#"{"action":"set","file":"app.ini","section":"s","key":"k","changed":true}"#
        );
        let dry = SetReport {
            dry_run: Some(true),
            ..report
        };
        let text = serde_json::to_string(&dry).expect("序列化");
        assert!(
            text.ends_with(r#""changed":true,"dry_run":true}"#),
            "{text}"
        );
    }
}
