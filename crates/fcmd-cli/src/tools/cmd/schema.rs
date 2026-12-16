//! 命令库加载：按文件 / 聚合目录读取 YAML，并校验步骤、条件与占位符。

use super::*;

pub(super) fn load_strict(home: &Path) -> Result<BTreeMap<String, Command>, FcmdError> {
    let loaded = load_library(home)?;
    if let Some(problem) = loaded.problems.first() {
        return Err(problem.clone().into_error());
    }
    Ok(loaded.commands)
}

pub(super) fn load_library(home: &Path) -> Result<Loaded, FcmdError> {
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

pub(super) fn load_aggregate(bytes: &[u8], tools: &ToolSets, loaded: &mut Loaded) {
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
                steps: body.steps,
            },
        );
    }
}

pub(super) fn load_dir(dir: &Path, tools: &ToolSets, loaded: &mut Loaded) -> Result<(), FcmdError> {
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
                steps: body.steps,
            },
        );
    }
    Ok(())
}

pub(super) fn decode_utf8<'a>(
    bytes: &'a [u8],
    source: &str,
    problems: &mut Vec<Problem>,
) -> Option<&'a str> {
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

pub(super) fn parse_yaml(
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
                let schema_key = [
                    "commands",
                    "description",
                    "fcmd",
                    "steps",
                    "id",
                    "exec",
                    "stdin",
                    "timeout_ms",
                    "when",
                    "retry",
                    "allow_failure",
                    "step",
                    "field",
                    "op",
                    "value",
                    "max_attempts",
                    "delay_ms",
                ]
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

pub(super) fn validate_name(
    name: &str,
    source: &str,
    tools: &ToolSets,
    problems: &mut Vec<Problem>,
) -> bool {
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

pub(super) fn parse_body(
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
    let mut steps_value = None;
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
            "fcmd" => {
                if fcmd_value.replace(value).is_some() {
                    problems.push(Problem::new(
                        source,
                        Some(name.to_string()),
                        "invalid-schema",
                        format!("命令 `{name}` 重复定义 fcmd 字段"),
                    ));
                }
            }
            "steps" => {
                if steps_value.replace(value).is_some() {
                    problems.push(Problem::new(
                        source,
                        Some(name.to_string()),
                        "invalid-schema",
                        format!("命令 `{name}` 重复定义 steps 字段"),
                    ));
                }
            }
            other => problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 含未知字段 `{other}`"),
            )),
        }
    }

    let (fcmd, steps) = match (fcmd_value, steps_value) {
        (Some(_), Some(_)) => {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 不能同时定义 fcmd 与 steps 字段"),
            ));
            return None;
        }
        (None, None) => {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 缺少 fcmd 或 steps 字段"),
            ));
            return None;
        }
        (Some(value), None) => {
            let argv = parse_argv(value, source, name, "fcmd", problems)?;
            validate_target(&argv, source, name, None, tools, problems);
            (Some(argv), None)
        }
        (None, Some(value)) => {
            let steps = parse_steps(value, source, name, tools, problems)?;
            (None, Some(steps))
        }
    };
    if problems.len() > before {
        return None;
    }
    Some(CommandBody {
        description,
        fcmd,
        steps,
    })
}

pub(super) fn parse_steps(
    value: &YamlValue,
    source: &str,
    name: &str,
    tools: &ToolSets,
    problems: &mut Vec<Problem>,
) -> Option<Vec<Step>> {
    let before = problems.len();
    let YamlValue::Sequence(items) = value else {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的 steps 必须是数组"),
        ));
        return None;
    };
    if items.is_empty() {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的 steps 不能为空数组"),
        ));
        return None;
    }
    let mut steps = Vec::with_capacity(items.len());
    let mut seen: BTreeMap<String, StepKind> = BTreeMap::new();
    for (index, item) in items.iter().enumerate() {
        let step_no = index + 1;
        if let Some(step) = parse_step(item, source, name, step_no, tools, &seen, problems) {
            if let (Some(id), Some(kind)) = (&step.id, step.kind()) {
                seen.insert(id.clone(), kind);
            }
            steps.push(step);
        }
    }
    if problems.len() > before {
        None
    } else {
        Some(steps)
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn parse_step(
    value: &YamlValue,
    source: &str,
    name: &str,
    step_no: usize,
    tools: &ToolSets,
    seen: &BTreeMap<String, StepKind>,
    problems: &mut Vec<Problem>,
) -> Option<Step> {
    let before = problems.len();
    let YamlValue::Mapping(mapping) = value else {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的第 {step_no} 步必须是映射"),
        ));
        return None;
    };
    let mut id_value = None;
    let mut fcmd_value = None;
    let mut exec_value = None;
    let mut stdin_value = None;
    let mut timeout_value = None;
    let mut when_value = None;
    let mut retry_value = None;
    let mut allow_value = None;
    for (key, value) in mapping {
        let Some(field) = yaml_str(key) else {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 的第 {step_no} 步字段名必须是字符串"),
            ));
            continue;
        };
        let slot = match field {
            "id" => &mut id_value,
            "fcmd" => &mut fcmd_value,
            "exec" => &mut exec_value,
            "stdin" => &mut stdin_value,
            "timeout_ms" => &mut timeout_value,
            "when" => &mut when_value,
            "retry" => &mut retry_value,
            "allow_failure" => &mut allow_value,
            other => {
                problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!("命令 `{name}` 的第 {step_no} 步含未知字段 `{other}`"),
                ));
                continue;
            }
        };
        if slot.replace(value).is_some() {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 的第 {step_no} 步重复定义 {field} 字段"),
            ));
        }
    }

    let id = if let Some(raw) = id_value {
        match yaml_str(raw) {
            Some(text) if valid_name(text) => {
                if seen.contains_key(text) {
                    problems.push(Problem::new(
                        source,
                        Some(name.to_string()),
                        "invalid-schema",
                        format!("命令 `{name}` 的第 {step_no} 步 id `{text}` 与前面步骤重复"),
                    ));
                    None
                } else {
                    Some(text.to_string())
                }
            }
            Some(text) => {
                problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!(
                        "命令 `{name}` 的第 {step_no} 步 id `{text}` 不合法：需匹配 ^[a-z][a-z0-9_-]{{0,31}}$"
                    ),
                ));
                None
            }
            None => {
                problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!("命令 `{name}` 的第 {step_no} 步 id 必须是字符串"),
                ));
                None
            }
        }
    } else {
        None
    };

    let (fcmd, exec, kind) = match (fcmd_value, exec_value) {
        (Some(_), Some(_)) => {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 的第 {step_no} 步不能同时定义 fcmd 与 exec"),
            ));
            (None, None, None)
        }
        (None, None) => {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 的第 {step_no} 步缺少 fcmd 或 exec 字段"),
            ));
            (None, None, None)
        }
        (Some(raw), None) => {
            let label = format!("第 {step_no} 步 fcmd");
            let argv = parse_argv(raw, source, name, &label, problems);
            if let Some(argv) = &argv {
                if let Some(target) = argv.first()
                    && is_placeholder_program(target)
                {
                    problems.push(Problem::new(
                        source,
                        Some(name.to_string()),
                        "invalid-schema",
                        format!(
                            "命令 `{name}` 的第 {step_no} 步 fcmd 第 1 项必须是工具名，不能是占位符：`{target}`"
                        ),
                    ));
                } else {
                    validate_target(argv, source, name, Some(step_no), tools, problems);
                }
                validate_step_placeholders(argv, source, name, step_no, seen, problems);
            }
            let kind = argv.as_ref().map(|_| StepKind::Fcmd);
            (argv, None, kind)
        }
        (None, Some(raw)) => {
            let label = format!("第 {step_no} 步 exec");
            let argv = parse_argv(raw, source, name, &label, problems);
            if let Some(argv) = &argv {
                if let Some(program) = argv.first()
                    && is_placeholder_program(program)
                {
                    problems.push(Problem::new(
                        source,
                        Some(name.to_string()),
                        "invalid-schema",
                        format!(
                            "命令 `{name}` 的第 {step_no} 步 exec 程序名不能是占位符：`{program}`"
                        ),
                    ));
                }
                validate_step_placeholders(argv, source, name, step_no, seen, problems);
            }
            let kind = argv.as_ref().map(|_| StepKind::Exec);
            (None, argv, kind)
        }
    };

    let timeout_ms = match timeout_value {
        Some(raw) => match kind {
            Some(StepKind::Fcmd) => {
                problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!("命令 `{name}` 的第 {step_no} 步 timeout_ms 仅 exec 步骤可用"),
                ));
                None
            }
            Some(StepKind::Exec) => match yaml_u64(raw) {
                Some(value) if (1..=MAX_TIMEOUT_MS).contains(&value) => Some(value),
                _ => {
                    problems.push(Problem::new(
                        source,
                        Some(name.to_string()),
                        "invalid-schema",
                        format!(
                            "命令 `{name}` 的第 {step_no} 步 timeout_ms 必须是 1..={MAX_TIMEOUT_MS} 的整数"
                        ),
                    ));
                    None
                }
            },
            None => None,
        },
        None => None,
    };

    let stdin = match stdin_value {
        Some(raw) => match kind {
            Some(StepKind::Fcmd) => {
                problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!("命令 `{name}` 的第 {step_no} 步 stdin 仅 exec 步骤可用"),
                ));
                None
            }
            Some(StepKind::Exec) => match yaml_str(raw) {
                Some(reference) => match parse_stdin_ref(reference) {
                    Some(id) => match seen.get(id) {
                        Some(StepKind::Exec) => Some(reference.to_string()),
                        Some(StepKind::Fcmd) => {
                            problems.push(Problem::new(
                                source,
                                Some(name.to_string()),
                                "invalid-schema",
                                format!(
                                    "命令 `{name}` 的第 {step_no} 步 stdin 只能引用前置 exec 步骤 `{id}` 的输出"
                                ),
                            ));
                            None
                        }
                        None => {
                            problems.push(Problem::new(
                                source,
                                Some(name.to_string()),
                                "invalid-schema",
                                format!(
                                    "命令 `{name}` 的第 {step_no} 步 stdin 引用了未声明或更晚的步骤 id `{id}`"
                                ),
                            ));
                            None
                        }
                    },
                    None => {
                        problems.push(Problem::new(
                            source,
                            Some(name.to_string()),
                            "invalid-schema",
                            format!(
                                "命令 `{name}` 的第 {step_no} 步 stdin 必须是 {{steps.<id>.stdout}} 形式的完整占位符"
                            ),
                        ));
                        None
                    }
                },
                None => {
                    problems.push(Problem::new(
                        source,
                        Some(name.to_string()),
                        "invalid-schema",
                        format!("命令 `{name}` 的第 {step_no} 步 stdin 必须是字符串"),
                    ));
                    None
                }
            },
            None => None,
        },
        None => None,
    };

    let when =
        when_value.and_then(|raw| parse_condition(raw, source, name, step_no, seen, problems));
    let retry = retry_value.and_then(|raw| parse_retry(raw, source, name, step_no, problems));
    let allow_failure = match allow_value {
        Some(raw) => match raw {
            YamlValue::Bool(value) => Some(*value),
            _ => {
                problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!("命令 `{name}` 的第 {step_no} 步 allow_failure 必须是布尔值"),
                ));
                None
            }
        },
        None => None,
    };

    if problems.len() > before {
        return None;
    }
    Some(Step {
        id,
        fcmd,
        exec,
        stdin,
        timeout_ms,
        when,
        retry,
        allow_failure,
    })
}

pub(super) fn is_placeholder_program(program: &str) -> bool {
    program.contains(ARGS_PLACEHOLDER) || program.contains("{steps.")
}

pub(super) fn validate_step_placeholders(
    argv: &[String],
    source: &str,
    name: &str,
    step_no: usize,
    seen: &BTreeMap<String, StepKind>,
    problems: &mut Vec<Problem>,
) {
    for (idx, token) in argv.iter().enumerate().skip(1) {
        if token == ARGS_PLACEHOLDER || !token.contains("{steps.") {
            continue;
        }
        let Some((id, _field)) = parse_step_ref(token) else {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!(
                    "命令 `{name}` 的第 {step_no} 步第 {} 项占位符必须独占一个 argv 元素且格式为 {{steps.<id>.stdout}} 或 {{steps.<id>.stderr}}",
                    idx + 1
                ),
            ));
            continue;
        };
        match seen.get(id) {
            Some(StepKind::Exec) => {}
            Some(StepKind::Fcmd) => problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 的第 {step_no} 步只能引用前置 exec 步骤 `{id}` 的输出"),
            )),
            None => problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 的第 {step_no} 步引用了未声明或更晚的步骤 id `{id}`"),
            )),
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn parse_condition(
    value: &YamlValue,
    source: &str,
    name: &str,
    step_no: usize,
    seen: &BTreeMap<String, StepKind>,
    problems: &mut Vec<Problem>,
) -> Option<Condition> {
    let before = problems.len();
    let YamlValue::Mapping(mapping) = value else {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的第 {step_no} 步 when 必须是映射"),
        ));
        return None;
    };
    let mut step_value = None;
    let mut field_value = None;
    let mut op_value = None;
    let mut val_value = None;
    for (key, value) in mapping {
        let Some(field) = yaml_str(key) else {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 的第 {step_no} 步 when 字段名必须是字符串"),
            ));
            continue;
        };
        let slot = match field {
            "step" => &mut step_value,
            "field" => &mut field_value,
            "op" => &mut op_value,
            "value" => &mut val_value,
            other => {
                problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!("命令 `{name}` 的第 {step_no} 步 when 含未知字段 `{other}`"),
                ));
                continue;
            }
        };
        if slot.replace(value).is_some() {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 的第 {step_no} 步 when 重复定义 {field} 字段"),
            ));
        }
    }
    let Some(step_id) = step_value.and_then(yaml_str) else {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的第 {step_no} 步 when 需要字符串 step 字段"),
        ));
        return None;
    };
    let Some(field) = field_value.and_then(yaml_str) else {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的第 {step_no} 步 when 需要字符串 field 字段"),
        ));
        return None;
    };
    let Some(op) = op_value.and_then(yaml_str) else {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的第 {step_no} 步 when 需要字符串 op 字段"),
        ));
        return None;
    };
    let Some(raw_value) = val_value else {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的第 {step_no} 步 when 缺少 value 字段"),
        ));
        return None;
    };
    match seen.get(step_id) {
        None => problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的第 {step_no} 步 when 引用了未声明或更晚的步骤 id `{step_id}`"),
        )),
        Some(StepKind::Fcmd) if field == "stdout" || field == "stderr" => {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!(
                    "命令 `{name}` 的第 {step_no} 步 when 的 {field} 只能引用 exec 步骤 `{step_id}`"
                ),
            ));
        }
        Some(_) => {}
    }
    let condition_value = match field {
        "exit_code" => {
            if op != "eq" && op != "ne" {
                problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!("命令 `{name}` 的第 {step_no} 步 when 在 exit_code 字段只支持 eq/ne"),
                ));
            }
            match yaml_i64(raw_value) {
                Some(value) => Some(ConditionValue::Int(value)),
                None => {
                    problems.push(Problem::new(
                        source,
                        Some(name.to_string()),
                        "invalid-schema",
                        format!(
                            "命令 `{name}` 的第 {step_no} 步 when 在 exit_code 字段的 value 必须是整数"
                        ),
                    ));
                    None
                }
            }
        }
        "stdout" | "stderr" => {
            if !matches!(op, "eq" | "ne" | "contains" | "starts_with" | "ends_with") {
                problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!(
                        "命令 `{name}` 的第 {step_no} 步 when 在 {field} 字段只支持 eq/ne/contains/starts_with/ends_with"
                    ),
                ));
            }
            match yaml_str(raw_value) {
                Some(text) => Some(ConditionValue::Text(text.to_string())),
                None => {
                    problems.push(Problem::new(
                        source,
                        Some(name.to_string()),
                        "invalid-schema",
                        format!(
                            "命令 `{name}` 的第 {step_no} 步 when 在 {field} 字段的 value 必须是字符串"
                        ),
                    ));
                    None
                }
            }
        }
        other => {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!(
                    "命令 `{name}` 的第 {step_no} 步 when 的 field `{other}` 不合法：只能是 exit_code/stdout/stderr"
                ),
            ));
            None
        }
    };
    if problems.len() > before {
        return None;
    }
    Some(Condition {
        step: step_id.to_string(),
        field: field.to_string(),
        op: op.to_string(),
        value: condition_value?,
    })
}

pub(super) fn parse_retry(
    value: &YamlValue,
    source: &str,
    name: &str,
    step_no: usize,
    problems: &mut Vec<Problem>,
) -> Option<Retry> {
    let before = problems.len();
    let YamlValue::Mapping(mapping) = value else {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的第 {step_no} 步 retry 必须是映射"),
        ));
        return None;
    };
    let mut max_value = None;
    let mut delay_value = None;
    for (key, value) in mapping {
        let Some(field) = yaml_str(key) else {
            problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!("命令 `{name}` 的第 {step_no} 步 retry 字段名必须是字符串"),
            ));
            continue;
        };
        match field {
            "max_attempts" => {
                if max_value.replace(value).is_some() {
                    problems.push(Problem::new(
                        source,
                        Some(name.to_string()),
                        "invalid-schema",
                        format!("命令 `{name}` 的第 {step_no} 步 retry 重复定义 max_attempts 字段"),
                    ));
                }
            }
            "delay_ms" => {
                if delay_value.replace(value).is_some() {
                    problems.push(Problem::new(
                        source,
                        Some(name.to_string()),
                        "invalid-schema",
                        format!("命令 `{name}` 的第 {step_no} 步 retry 重复定义 delay_ms 字段"),
                    ));
                }
            }
            other => problems.push(Problem::new(
                source,
                Some(name.to_string()),
                "invalid-schema",
                format!(
                    "命令 `{name}` 的第 {step_no} 步 retry 含未知字段 `{other}`：只支持 max_attempts/delay_ms"
                ),
            )),
        }
    }
    let max_attempts = match max_value {
        Some(raw) => match yaml_u64(raw) {
            Some(value) if (1..=MAX_RETRY_ATTEMPTS as u64).contains(&value) => value as u8,
            _ => {
                problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!(
                        "命令 `{name}` 的第 {step_no} 步 retry.max_attempts 必须是 1..={MAX_RETRY_ATTEMPTS} 的整数"
                    ),
                ));
                DEFAULT_RETRY_ATTEMPTS
            }
        },
        None => DEFAULT_RETRY_ATTEMPTS,
    };
    let delay_ms = match delay_value {
        Some(raw) => match yaml_u64(raw) {
            Some(value) if value <= MAX_RETRY_DELAY_MS => value,
            _ => {
                problems.push(Problem::new(
                    source,
                    Some(name.to_string()),
                    "invalid-schema",
                    format!(
                        "命令 `{name}` 的第 {step_no} 步 retry.delay_ms 必须是 0..={MAX_RETRY_DELAY_MS} 的整数"
                    ),
                ));
                DEFAULT_RETRY_DELAY_MS
            }
        },
        None => DEFAULT_RETRY_DELAY_MS,
    };
    if problems.len() > before {
        return None;
    }
    Some(Retry {
        max_attempts,
        delay_ms,
    })
}

pub(super) fn yaml_u64(value: &YamlValue) -> Option<u64> {
    match value {
        YamlValue::Number(number) => number.as_u64().or_else(|| {
            number
                .as_i64()
                .filter(|value| *value >= 0)
                .map(|v| v as u64)
        }),
        _ => None,
    }
}

pub(super) fn yaml_i64(value: &YamlValue) -> Option<i64> {
    match value {
        YamlValue::Number(number) => number.as_i64(),
        _ => None,
    }
}

pub(super) fn validate_target(
    argv: &[String],
    source: &str,
    name: &str,
    step: Option<usize>,
    tools: &ToolSets,
    problems: &mut Vec<Problem>,
) {
    let Some(target) = argv.first() else {
        return;
    };
    let location = match step {
        Some(step_no) => format!("第 {step_no} 步 fcmd"),
        None => "fcmd".to_string(),
    };
    if target == NAME {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的 {location} 不能指向 `cmd` 自身"),
        ));
        return;
    }
    if !tools.targets.contains(target) {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "unknown-tool",
            format!("命令 `{name}` 的 {location} 引用了当前构建未编译或不存在的工具 `{target}`"),
        ));
    }
}

pub(super) fn parse_argv(
    value: &YamlValue,
    source: &str,
    name: &str,
    label: &str,
    problems: &mut Vec<Problem>,
) -> Option<Vec<String>> {
    let YamlValue::Sequence(items) = value else {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的 {label} 必须是字符串数组"),
        ));
        return None;
    };
    if items.is_empty() {
        problems.push(Problem::new(
            source,
            Some(name.to_string()),
            "invalid-schema",
            format!("命令 `{name}` 的 {label} 不能为空数组"),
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
                    format!("命令 `{name}` 的 {label} 第 {} 项必须是字符串", index + 1),
                ));
                return None;
            }
        }
    }
    Some(argv)
}

pub(super) fn yaml_str(value: &YamlValue) -> Option<&str> {
    match value {
        YamlValue::String(text) => Some(text),
        _ => None,
    }
}

pub(super) fn valid_name(name: &str) -> bool {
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

pub(super) fn tool_sets() -> ToolSets {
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

pub(super) fn insert_command(loaded: &mut Loaded, command: Command) {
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

pub(super) fn read_error(path: &Path, err: &std::io::Error) -> FcmdError {
    FcmdError::failure(format!("读取命令库失败 {}：{err}", path.display()))
        .with_code("cmd.read-failed")
        .with_hint("检查命令库路径与读取权限后重试")
}

pub(super) fn invalid_path_error(path: &Path, detail: &str) -> FcmdError {
    FcmdError::precondition(format!("{}：{detail}", path.display()))
        .with_code("cmd.invalid-path")
        .with_hint("commands 必须是目录、commands.yaml 必须是普通文件；修正路径类型后重试")
}
