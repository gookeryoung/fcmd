//! `fcmd cmd`：持久化用户命令库（ADR 0031）。
//!
//! 命令库位于 `$FCMD_HOME`：
//! - `commands.yaml`：单文件聚合，顶层只允许 `commands:` 映射；
//! - `commands/<name>.yaml`：一命令一文件，文件名主干即命令名。
//!
//! 每条命令是内置 fcmd 工具调用的命名预设（`fcmd: [tool, args...]`），
//! `cmd run` 经同一棵 clap 命令树做进程内转派：不启 shell、不调子进程，
//! 输出、JSON 信封的 `tool` 字段与退出码与直接调用保持一致。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use fcmd_core::paths::machine_path;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::Serialize;
use serde_json::json;
use serde_yaml_ng::Value as YamlValue;

use crate::tools::common;

pub const NAME: &str = "cmd";

const COMMANDS_FILE: &str = "commands.yaml";
const COMMANDS_DIR: &str = "commands";
const ARGS_PLACEHOLDER: &str = "{args}";

#[derive(Debug, Args)]
pub struct CmdArgs {
    #[command(subcommand)]
    command: CmdCommand,
}

#[derive(Debug, Subcommand)]
enum CmdCommand {
    /// 打印命令库的两个存储位置（不解析命令）
    Path,
    /// 列出全部自定义命令，按名称排序
    List,
    /// 显示单个命令的解析结果
    Show {
        /// 命令名
        name: String,
    },
    /// 校验整个命令库并汇总问题
    Validate,
    /// 运行自定义命令（进程内转派到内置工具）
    Run {
        /// 命令名
        name: String,
        /// 只打印展开后的命令，不执行
        #[arg(long)]
        dry_run: bool,
        /// 传给命令里 {args} 占位符的附加参数（写在 -- 之后）
        #[arg(last = true, value_name = "ARG")]
        args: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Command {
    name: String,
    description: Option<String>,
    source: String,
    fcmd: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
struct Problem {
    file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    rule: &'static str,
    message: String,
}

impl Problem {
    fn new(
        file: impl Into<String>,
        name: Option<String>,
        rule: &'static str,
        message: impl Into<String>,
    ) -> Self {
        Self {
            file: file.into(),
            name,
            rule,
            message: message.into(),
        }
    }

    fn code(&self) -> String {
        format!("{NAME}.{}", self.rule)
    }

    fn hint(&self) -> &'static str {
        match self.rule {
            "invalid-utf8" => "把命令文件另存为 UTF-8 编码后重试",
            "invalid-yaml" => "检查 YAML 缩进、冒号后空格与括号是否配对后重试",
            "invalid-schema" => {
                "按 schema 修正命令定义：description 可选单行文本，fcmd 必填且为非空字符串数组"
            }
            "invalid-name" => "命令名需匹配 ^[a-z][a-z0-9_-]{0,31}$，改键名或文件名后重试",
            "reserved-name" => "换一个不与内置工具、可见别名或 help 重名的命令名",
            "unknown-tool" => "把 fcmd 的第一项改成 fcmd tools 里存在的工具名",
            "duplicate-name" => "删除或重命名重复的命令，commands.yaml 与 commands/ 中不能同名",
            _ => "修复命令库后重试 fcmd cmd validate",
        }
    }

    fn render(&self) -> String {
        format!("{}：{}", self.file, self.message)
    }

    fn into_error(self) -> FcmdError {
        let code = self.code();
        let hint = self.hint();
        FcmdError::data(self.render())
            .with_code(code)
            .with_hint(hint)
    }
}

#[derive(Debug)]
struct CommandBody {
    description: Option<String>,
    fcmd: Vec<String>,
}

#[derive(Debug)]
struct Loaded {
    commands: BTreeMap<String, Command>,
    problems: Vec<Problem>,
}

struct ToolSets {
    targets: BTreeSet<String>,
    reserved: BTreeSet<String>,
}

#[derive(Serialize)]
struct PathInfo {
    path: String,
    exists: bool,
}

#[derive(Serialize)]
struct PathReport {
    home: String,
    file: PathInfo,
    dir: PathInfo,
}

#[derive(Serialize)]
struct ListReport {
    commands: Vec<Command>,
}

pub fn run(ctx: &Ctx, args: &CmdArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    match &args.command {
        CmdCommand::Path => {
            let file = ctx.home.join(COMMANDS_FILE);
            let dir = ctx.home.join(COMMANDS_DIR);
            if printer.is_json() {
                printer.data(&PathReport {
                    home: machine_path(&ctx.home),
                    file: PathInfo {
                        path: machine_path(&file),
                        exists: file.exists(),
                    },
                    dir: PathInfo {
                        path: machine_path(&dir),
                        exists: dir.exists(),
                    },
                });
            } else {
                printer.line(file.display().to_string());
                printer.line(dir.display().to_string());
            }
            Ok(())
        }
        CmdCommand::List => {
            let commands: Vec<Command> = load_strict(&ctx.home)?.into_values().collect();
            if printer.is_json() {
                printer.data(&ListReport { commands });
            } else if commands.is_empty() {
                printer.line("无自定义命令");
            } else {
                for command in &commands {
                    let mut parts = vec![command.name.clone()];
                    if let Some(description) = &command.description
                        && !description.is_empty()
                    {
                        parts.push(description.clone());
                    }
                    parts.push(format!("[{}]", command.source));
                    printer.line(parts.join("  "));
                }
            }
            Ok(())
        }
        CmdCommand::Show { name } => {
            let commands = load_strict(&ctx.home)?;
            let Some(command) = commands.get(name) else {
                return Err(unknown_command_error(name));
            };
            if printer.is_json() {
                printer.data(command);
            } else {
                printer.line(format!("命令：{}", command.name));
                printer.line(format!("来源：{}", command.source));
                if let Some(description) = &command.description {
                    printer.line(format!("说明：{description}"));
                }
                printer.line(format!("调用：fcmd {}", command.fcmd.join(" ")));
            }
            Ok(())
        }
        CmdCommand::Validate => {
            let loaded = load_library(&ctx.home)?;
            if loaded.problems.is_empty() {
                let count = loaded.commands.len();
                if printer.is_json() {
                    printer.data(&json!({"valid": true, "count": count}));
                } else {
                    printer.ok(format!("命令库校验通过：{count} 条命令"));
                }
                return Ok(());
            }
            if !printer.is_json() {
                for problem in &loaded.problems {
                    printer.fail(problem.render());
                }
            }
            let details = serde_json::to_value(&loaded.problems)
                .map_err(|err| FcmdError::internal(format!("序列化命令库校验明细失败：{err}")))?;
            Err(FcmdError::data_with_details(
                format!("命令库校验未通过：{} 个问题", loaded.problems.len()),
                details,
            )
            .with_code("cmd.validate-failed")
            .with_hint("按 error.details 修复命令定义后重试 fcmd cmd validate"))
        }
        CmdCommand::Run {
            name,
            dry_run,
            args: extra,
        } => {
            let commands = load_strict(&ctx.home)?;
            let Some(command) = commands.get(name) else {
                return Err(unknown_command_error(name));
            };
            let expanded = expand_command(command, extra)?;
            if *dry_run {
                if printer.is_json() {
                    printer.data(&json!({
                        "action": "run",
                        "name": command.name.as_str(),
                        "source": command.source.as_str(),
                        "dry_run": true,
                        "fcmd": &expanded,
                    }));
                } else {
                    printer.line(format!("fcmd {}", expanded.join(" ")));
                }
                return Ok(());
            }
            crate::run_embedded(ctx, &expanded)
        }
    }
}

fn load_strict(home: &Path) -> Result<BTreeMap<String, Command>, FcmdError> {
    let loaded = load_library(home)?;
    if let Some(problem) = loaded.problems.first() {
        return Err(problem.clone().into_error());
    }
    Ok(loaded.commands)
}

fn expand_command(command: &Command, extra: &[String]) -> Result<Vec<String>, FcmdError> {
    let has_placeholder = command.fcmd.iter().any(|token| token == ARGS_PLACEHOLDER);
    if !has_placeholder && !extra.is_empty() {
        return Err(FcmdError::data(format!(
            "命令 `{}` 没有 {ARGS_PLACEHOLDER} 占位符，不能传附加参数",
            command.name
        ))
        .with_code("cmd.unexpected-args")
        .with_hint("在命令定义的 fcmd 数组里加 {args} 占位符，或去掉 -- 后的附加参数"));
    }
    let mut expanded = Vec::new();
    for token in &command.fcmd {
        if token == ARGS_PLACEHOLDER {
            expanded.extend(extra.iter().cloned());
        } else {
            expanded.push(token.clone());
        }
    }
    Ok(expanded)
}

fn unknown_command_error(name: &str) -> FcmdError {
    FcmdError::data(format!("命令 `{name}` 不存在"))
        .with_code("cmd.unknown-command")
        .with_hint("先用 fcmd cmd list 查看已有自定义命令")
}

fn load_library(home: &Path) -> Result<Loaded, FcmdError> {
    let tools = tool_sets();
    let mut loaded = Loaded {
        commands: BTreeMap::new(),
        problems: Vec::new(),
    };

    let aggregate_path = home.join(COMMANDS_FILE);
    match fs::metadata(&aggregate_path) {
        Ok(meta) if meta.is_dir() => {
            return Err(invalid_path_error(
                &aggregate_path,
                "commands.yaml 必须是普通文件，不能是目录",
            ));
        }
        Ok(_) => {
            let bytes =
                fs::read(&aggregate_path).map_err(|err| read_error(&aggregate_path, &err))?;
            load_aggregate(&bytes, &tools, &mut loaded);
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(read_error(&aggregate_path, &err)),
    }

    let dir_path = home.join(COMMANDS_DIR);
    match fs::metadata(&dir_path) {
        Ok(meta) if !meta.is_dir() => {
            return Err(invalid_path_error(
                &dir_path,
                "commands 必须是目录，不能是普通文件",
            ));
        }
        Ok(_) => load_dir(&dir_path, &tools, &mut loaded)?,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(read_error(&dir_path, &err)),
    }

    Ok(loaded)
}

fn load_aggregate(bytes: &[u8], tools: &ToolSets, loaded: &mut Loaded) {
    let source = COMMANDS_FILE;
    let Some(text) = decode_utf8(bytes, source, &mut loaded.problems) else {
        return;
    };
    let Some(document) = parse_yaml(text, source, true, &mut loaded.problems) else {
        return;
    };
    let YamlValue::Mapping(mapping) = &document else {
        loaded.problems.push(Problem::new(
            source,
            None,
            "invalid-schema",
            "顶层必须是包含 commands 的映射",
        ));
        return;
    };

    let mut commands_value = None;
    for (key, value) in mapping {
        match yaml_str(key) {
            Some("commands") => commands_value = Some(value),
            Some(other) => loaded.problems.push(Problem::new(
                source,
                None,
                "invalid-schema",
                format!("未知顶层字段 `{other}`"),
            )),
            None => loaded.problems.push(Problem::new(
                source,
                None,
                "invalid-schema",
                "顶层字段名必须是字符串",
            )),
        }
    }
    let Some(commands_value) = commands_value else {
        loaded.problems.push(Problem::new(
            source,
            None,
            "invalid-schema",
            "缺少 commands 字段",
        ));
        return;
    };
    let YamlValue::Mapping(commands) = commands_value else {
        loaded.problems.push(Problem::new(
            source,
            None,
            "invalid-schema",
            "commands 必须是映射",
        ));
        return;
    };

    for (key, value) in commands {
        let Some(raw_name) = yaml_str(key) else {
            loaded.problems.push(Problem::new(
                source,
                None,
                "invalid-name",
                "命令名必须是字符串",
            ));
            continue;
        };
        let name = raw_name.to_string();
        if !validate_name(&name, source, tools, &mut loaded.problems) {
            continue;
        }
        let Some(body) = parse_body(value, source, &name, tools, &mut loaded.problems) else {
            continue;
        };
        insert_command(
            loaded,
            Command {
                name,
                description: body.description,
                source: source.to_string(),
                fcmd: body.fcmd,
            },
        );
    }
}

fn load_dir(dir: &Path, tools: &ToolSets, loaded: &mut Loaded) -> Result<(), FcmdError> {
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    for entry in fs::read_dir(dir).map_err(|err| read_error(dir, &err))? {
        let entry = entry.map_err(|err| read_error(dir, &err))?;
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str().map(str::to_string) else {
            loaded.problems.push(Problem::new(
                format!("{COMMANDS_DIR}/{}", file_name.to_string_lossy()),
                None,
                "invalid-name",
                "命令文件名必须是 UTF-8 字符串",
            ));
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let is_file = fs::metadata(&path)
            .map(|meta| meta.is_file())
            .unwrap_or(false);
        if !is_file {
            continue;
        }
        let is_yaml = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("yaml"));
        if !is_yaml {
            continue;
        }
        files.push((name, path));
    }
    files.sort_by(|left, right| left.0.cmp(&right.0));

    for (filename, path) in files {
        let source = format!("{COMMANDS_DIR}/{filename}");
        let stem = path
            .file_stem()
            .and_then(|value| value.to_str())
            .unwrap_or("")
            .to_string();
        let bytes = fs::read(&path).map_err(|err| read_error(&path, &err))?;
        let Some(text) = decode_utf8(&bytes, &source, &mut loaded.problems) else {
            continue;
        };
        let Some(document) = parse_yaml(text, &source, false, &mut loaded.problems) else {
            continue;
        };
        if !validate_name(&stem, &source, tools, &mut loaded.problems) {
            continue;
        }
        let Some(body) = parse_body(&document, &source, &stem, tools, &mut loaded.problems) else {
            continue;
        };
        insert_command(
            loaded,
            Command {
                name: stem,
                description: body.description,
                source,
                fcmd: body.fcmd,
            },
        );
    }
    Ok(())
}

fn decode_utf8<'a>(bytes: &'a [u8], source: &str, problems: &mut Vec<Problem>) -> Option<&'a str> {
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text),
        Err(_) => {
            problems.push(Problem::new(
                source,
                None,
                "invalid-utf8",
                "文件不是合法 UTF-8",
            ));
            None
        }
    }
}

fn parse_yaml(
    text: &str,
    source: &str,
    aggregate: bool,
    problems: &mut Vec<Problem>,
) -> Option<YamlValue> {
    match serde_yaml_ng::from_str::<YamlValue>(common::strip_bom(text)) {
        Ok(value) => Some(value),
        Err(err) => {
            let raw = err.to_string();
            let (rule, message) = if raw.contains("duplicate entry") {
                let schema_key = ["commands", "description", "fcmd"]
                    .iter()
                    .any(|key| raw.contains(&format!("with key \"{key}\"")));
                if aggregate && !schema_key {
                    ("duplicate-name", format!("命令名重复：{raw}"))
                } else {
                    ("invalid-schema", format!("字段重复：{raw}"))
                }
            } else {
                ("invalid-yaml", format!("不是合法 YAML：{raw}"))
            };
            problems.push(Problem::new(source, None, rule, message));
            None
        }
    }
}

fn validate_name(name: &str, source: &str, tools: &ToolSets, problems: &mut Vec<Problem>) -> bool {
    if !valid_name(name) {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-name",
            format!("命令名 `{name}` 不合法：需匹配 ^[a-z][a-z0-9_-]{{0,31}}$"),
        ));
        return false;
    }
    if tools.reserved.contains(name) {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "reserved-name",
            format!("命令名 `{name}` 与内置工具、可见别名或 help 重名"),
        ));
        return false;
    }
    true
}

fn parse_body(
    value: &YamlValue,
    source: &str,
    name: &str,
    tools: &ToolSets,
    problems: &mut Vec<Problem>,
) -> Option<CommandBody> {
    let before = problems.len();
    let YamlValue::Mapping(mapping) = value else {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 必须是映射"),
        ));
        return None;
    };

    let mut description = None;
    let mut fcmd_value = None;
    for (key, value) in mapping {
        let Some(field) = yaml_str(key) else {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 的字段名必须是字符串"),
            ));
            continue;
        };
        match field {
            "description" => match yaml_str(value) {
                Some(text) => {
                    if text.contains('\n') || text.contains('\r') {
                        problems.push(Problem::new(
                            source,
                            Some(name.to_string()),
                            "invalid-schema",
                            format!("命令 `{name}` 的 description 必须是单行文本"),
                        ));
                    } else {
                        let trimmed = text.trim();
                        description = if trimmed.is_empty() {
                            None
                        } else {
                            Some(trimmed.to_string())
                        };
                    }
                }
                None => problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!("命令 `{name}` 的 description 必须是字符串"),
                )),
            },
            "fcmd" => fcmd_value = Some(value),
            other => problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 含未知字段 `{other}`"),
            )),
        }
    }

    let fcmd = match fcmd_value {
        None => {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 缺少 fcmd 字段"),
            ));
            None
        }
        Some(value) => parse_argv(value, source, name, problems),
    };
    if problems.len() > before {
        return None;
    }
    let fcmd = fcmd?;

    let target = &fcmd[0];
    if target == NAME {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的 fcmd 不能指向 `cmd` 自身"),
        ));
        return None;
    }
    if !tools.targets.contains(target) {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "unknown-tool",
            format!("命令 `{name}` 引用了当前构建未编译或不存在的工具 `{target}`"),
        ));
        return None;
    }
    Some(CommandBody { description, fcmd })
}

fn parse_argv(
    value: &YamlValue,
    source: &str,
    name: &str,
    problems: &mut Vec<Problem>,
) -> Option<Vec<String>> {
    let YamlValue::Sequence(items) = value else {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的 fcmd 必须是字符串数组"),
        ));
        return None;
    };
    if items.is_empty() {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的 fcmd 不能为空数组"),
        ));
        return None;
    }
    let mut argv = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        match yaml_str(item) {
            Some(text) => argv.push(text.to_string()),
            None => {
                problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!("命令 `{name}` 的 fcmd 第 {} 项必须是字符串", index + 1),
                ));
                return None;
            }
        }
    }
    Some(argv)
}

fn yaml_str(value: &YamlValue) -> Option<&str> {
    match value {
        YamlValue::String(text) => Some(text),
        _ => None,
    }
}

fn valid_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > 32 {
        return false;
    }
    if !bytes[0].is_ascii_lowercase() {
        return false;
    }
    bytes.iter().all(|byte| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_' || *byte == b'-'
    })
}

fn tool_sets() -> ToolSets {
    let mut targets = BTreeSet::new();
    for sub in crate::command().get_subcommands() {
        if sub.get_name() == "help" {
            continue;
        }
        targets.insert(sub.get_name().to_string());
        for alias in sub.get_visible_aliases() {
            targets.insert(alias.to_string());
        }
    }
    let mut reserved = targets.clone();
    reserved.insert("help".to_string());
    ToolSets { targets, reserved }
}

fn insert_command(loaded: &mut Loaded, command: Command) {
    if let Some(existing) = loaded.commands.get(&command.name) {
        let existing_source = existing.source.clone();
        let source = command.source.clone();
        let name = command.name.clone();
        loaded.problems.push(Problem::new(
            source.clone(),
            Some(name.clone()),
            "duplicate-name",
            format!("命令 `{name}` 重复定义：{existing_source} 与 {source}"),
        ));
        return;
    }
    loaded.commands.insert(command.name.clone(), command);
}

fn read_error(path: &Path, err: &std::io::Error) -> FcmdError {
    FcmdError::failure(format!("读取命令库失败 {}：{err}", path.display()))
        .with_code("cmd.read-failed")
        .with_hint("检查命令库路径与读取权限后重试")
}

fn invalid_path_error(path: &Path, detail: &str) -> FcmdError {
    FcmdError::precondition(format!("{}：{detail}", path.display()))
        .with_code("cmd.invalid-path")
        .with_hint("commands 必须是目录、commands.yaml 必须是普通文件；修正路径类型后重试")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempHome(PathBuf);

    impl TempHome {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "fcmd-cmd-unit-{}-{label}-{}",
                std::process::id(),
                SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("建临时目录");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }

        fn write(&self, relative: &str, content: &str) {
            let path = self.0.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("建父目录");
            }
            fs::write(path, content).expect("写文件");
        }

        fn write_bytes(&self, relative: &str, content: &[u8]) {
            let path = self.0.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("建父目录");
            }
            fs::write(path, content).expect("写文件");
        }
    }

    impl Drop for TempHome {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn rules(problems: &[Problem]) -> Vec<&'static str> {
        problems.iter().map(|problem| problem.rule).collect()
    }

    #[test]
    fn both_layouts_merge_and_dir_file_stem_is_name() {
        let home = TempHome::new("both");
        home.write(
            "commands.yaml",
            "commands:\n  zeta:\n    description: 最后\n    fcmd: [hash, README.md]\n",
        );
        home.write("commands/alpha.yaml", "description: 最前\nfcmd: [check]\n");

        let loaded = load_library(home.path()).expect("加载命令库");
        assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
        let names: Vec<&str> = loaded.commands.keys().map(String::as_str).collect();
        assert_eq!(names, ["alpha", "zeta"]);
        assert_eq!(loaded.commands["alpha"].source, "commands/alpha.yaml");
        assert_eq!(loaded.commands["zeta"].source, "commands.yaml");
        assert_eq!(
            loaded.commands["alpha"].description.as_deref(),
            Some("最前")
        );
        assert_eq!(loaded.commands["zeta"].fcmd, ["hash", "README.md"]);
    }

    #[test]
    fn bom_crlf_and_missing_description_are_accepted() {
        let home = TempHome::new("bom");
        home.write_bytes(
            "commands.yaml",
            b"\xef\xbb\xbfcommands:\r\n  ok:\r\n    fcmd: [hash, README.md]\r\n",
        );
        let loaded = load_library(home.path()).expect("加载命令库");
        assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
        assert_eq!(loaded.commands["ok"].description, None);
    }

    #[test]
    fn missing_library_is_an_empty_library() {
        let home = TempHome::new("empty");
        let loaded = load_library(home.path()).expect("加载命令库");
        assert!(loaded.problems.is_empty());
        assert!(loaded.commands.is_empty());
    }

    #[test]
    fn unknown_fields_missing_fields_and_bad_types_are_schema_errors() {
        let home = TempHome::new("schema");
        home.write(
            "commands.yaml",
            "commands:\n  extra:\n    fcmd: [hash]\n    color: red\n  missing: {}\n  empty:\n    fcmd: []\n  notlist:\n    fcmd: hash\n  number:\n    fcmd: [json, 2]\n  multiline:\n    description: |\n      a\n      b\n    fcmd: [hash]\n",
        );
        let loaded = load_library(home.path()).expect("加载命令库");
        assert_eq!(rules(&loaded.problems), ["invalid-schema"; 6]);
        assert!(loaded.commands.is_empty());
        assert!(loaded.problems.iter().all(|problem| problem.name.is_some()));
    }

    #[test]
    fn target_tool_must_be_compiled_and_not_cmd_itself() {
        let home = TempHome::new("target");
        home.write(
            "commands.yaml",
            "commands:\n  missing:\n    fcmd: [no-such-tool]\n  recursive:\n    fcmd: [cmd, list]\n  alias:\n    fcmd: [filesearch]\n",
        );
        let loaded = load_library(home.path()).expect("加载命令库");
        assert_eq!(rules(&loaded.problems), ["unknown-tool", "invalid-schema"]);
        assert!(loaded.commands.contains_key("alias"));
    }

    #[test]
    fn names_must_match_ascii_lowercase_pattern_and_not_shadow_builtins() {
        let home = TempHome::new("names");
        home.write(
            "commands.yaml",
            "commands:\n  Upper:\n    fcmd: [hash]\n  1abc:\n    fcmd: [hash]\n  a.b:\n    fcmd: [hash]\n  this-name-is-way-too-long-to-be-valid-x:\n    fcmd: [hash]\n  hash:\n    fcmd: [hash]\n  filesearch:\n    fcmd: [search]\n  help:\n    fcmd: [hash]\n  cmd:\n    fcmd: [hash]\n  good-name_1:\n    fcmd: [hash]\n",
        );
        let loaded = load_library(home.path()).expect("加载命令库");
        let names: BTreeSet<&str> = loaded
            .problems
            .iter()
            .filter_map(|p| p.name.as_deref())
            .collect();
        assert_eq!(
            names,
            BTreeSet::from([
                "Upper",
                "1abc",
                "a.b",
                "this-name-is-way-too-long-to-be-valid-x",
                "hash",
                "filesearch",
                "help",
                "cmd",
            ])
        );
        assert_eq!(loaded.problems.len(), 8);
        assert!(loaded.commands.contains_key("good-name_1"));
    }

    #[test]
    fn invalid_yaml_and_invalid_utf8_have_stable_rules() {
        let home = TempHome::new("syntax");
        home.write("commands.yaml", "commands: [unclosed\n");
        let loaded = load_library(home.path()).expect("加载命令库");
        assert_eq!(rules(&loaded.problems), ["invalid-yaml"]);

        let home = TempHome::new("utf8");
        home.write_bytes("commands/todo.yaml", &[0xff, 0xfe, 0x00]);
        let loaded = load_library(home.path()).expect("加载命令库");
        assert_eq!(rules(&loaded.problems), ["invalid-utf8"]);
    }

    #[test]
    fn duplicate_names_are_errors_without_silent_override() {
        let home = TempHome::new("dup-same");
        home.write(
            "commands.yaml",
            "commands:\n  todo:\n    fcmd: [hash]\n  todo:\n    fcmd: [wc]\n",
        );
        let loaded = load_library(home.path()).expect("加载命令库");
        assert_eq!(rules(&loaded.problems), ["duplicate-name"]);
        assert!(loaded.commands.is_empty());

        let home = TempHome::new("dup-cross");
        home.write("commands.yaml", "commands:\n  todo:\n    fcmd: [hash]\n");
        home.write("commands/todo.yaml", "fcmd: [wc]\n");
        let loaded = load_library(home.path()).expect("加载命令库");
        assert_eq!(rules(&loaded.problems), ["duplicate-name"]);
        assert_eq!(loaded.commands["todo"].source, "commands.yaml");
        assert!(
            loaded.problems[0].message.contains("commands.yaml")
                && loaded.problems[0].message.contains("commands/todo.yaml")
        );
    }

    #[test]
    fn directory_scan_ignores_other_files_and_rejects_bad_stems() {
        let home = TempHome::new("dir");
        home.write("commands/good.yaml", "fcmd: [hash]\n");
        home.write("commands/ignore.txt", "fcmd: [hash]\n");
        home.write("commands/.hidden.yaml", "fcmd: [hash]\n");
        home.write("commands/nested/child.yaml", "fcmd: [hash]\n");
        let loaded = load_library(home.path()).expect("加载命令库");
        assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
        assert_eq!(loaded.commands.len(), 1);
        assert!(loaded.commands.contains_key("good"));

        let home = TempHome::new("dir-bad");
        home.write("commands/Bad.yaml", "fcmd: [hash]\n");
        let loaded = load_library(home.path()).expect("加载命令库");
        assert_eq!(rules(&loaded.problems), ["invalid-name"]);
    }

    #[test]
    fn wrong_path_types_are_precondition_errors() {
        let home = TempHome::new("path");
        fs::create_dir_all(home.path().join("commands.yaml")).expect("建目录");
        let err = load_library(home.path()).expect_err("commands.yaml 是目录应失败");
        assert_eq!(err.code(), Some("cmd.invalid-path"));
        assert_eq!(err.exit_code().as_i32(), 3);

        let home = TempHome::new("path-2");
        home.write("commands", "not a directory");
        let err = load_library(home.path()).expect_err("commands 是文件应失败");
        assert_eq!(err.code(), Some("cmd.invalid-path"));
        assert_eq!(err.exit_code().as_i32(), 3);
    }

    #[test]
    fn strict_load_returns_first_problem_as_data_error() {
        let home = TempHome::new("strict");
        home.write("commands.yaml", "commands:\n  ok:\n    fcmd: [hash]\n");
        home.write("commands/bad.yaml", "fcmd: [no-such-tool]\n");
        let err = load_strict(home.path()).expect_err("坏命令应失败");
        assert_eq!(err.code(), Some("cmd.unknown-tool"));
        assert_eq!(err.kind(), "data");
        assert_eq!(err.exit_code().as_i32(), 4);
        assert!(err.hint().is_some());
    }

    #[test]
    fn expand_command_replaces_whole_args_tokens() {
        let command = Command {
            name: "pretty".to_string(),
            description: None,
            source: "commands/pretty.yaml".to_string(),
            fcmd: vec![
                "json".to_string(),
                "--indent".to_string(),
                "2".to_string(),
                "{args}".to_string(),
            ],
        };
        let expanded = expand_command(&command, &["a.json".to_string(), "b.json".to_string()])
            .expect("展开成功");
        assert_eq!(expanded, ["json", "--indent", "2", "a.json", "b.json"]);
        let expanded = expand_command(&command, &[]).expect("无附加参数可展开");
        assert_eq!(expanded, ["json", "--indent", "2"]);

        let twice = Command {
            fcmd: vec![
                "json".to_string(),
                "{args}".to_string(),
                "--get".to_string(),
                "{args}".to_string(),
            ],
            ..command.clone()
        };
        let expanded = expand_command(&twice, &["x".to_string()]).expect("多处占位符都可展开");
        assert_eq!(expanded, ["json", "x", "--get", "x"]);

        let fixed = Command {
            fcmd: vec!["hash".to_string(), "README.md".to_string()],
            ..command
        };
        let err =
            expand_command(&fixed, &["extra".to_string()]).expect_err("无占位符应拒绝附加参数");
        assert_eq!(err.code(), Some("cmd.unexpected-args"));
        assert_eq!(err.kind(), "data");
        assert_eq!(err.exit_code().as_i32(), 4);
        assert!(expand_command(&fixed, &[]).is_ok());
    }

    #[test]
    fn problem_codes_keep_tool_prefix_and_hints() {
        let problem = Problem::new(
            "commands/x.yaml",
            Some("x".to_string()),
            "invalid-yaml",
            "bad",
        );
        let err = problem.into_error();
        assert_eq!(err.code(), Some("cmd.invalid-yaml"));
        assert_eq!(err.kind(), "data");
        assert_eq!(err.exit_code().as_i32(), 4);
        assert!(err.hint().is_some());
    }
}
