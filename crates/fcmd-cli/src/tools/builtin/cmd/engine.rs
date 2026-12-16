//! 步骤编排与执行：计划、占位符展开、条件判断、重试与结果汇总。

use super::*;

use fcmd_core::process::decode_output;

pub(super) fn expand_argv(
    argv: &[String],
    extra: &[String],
    name: &str,
) -> Result<Vec<String>, FcmdError> {
    let (expanded, has_placeholder) = expand_tokens(argv, extra);
    if !has_placeholder && !extra.is_empty() {
        return Err(unexpected_args_error(name));
    }
    Ok(expanded)
}

pub(super) fn check_args_placeholder(
    steps: &[Step],
    extra: &[String],
    name: &str,
) -> Result<(), FcmdError> {
    let has_placeholder = steps.iter().any(step_has_args_placeholder);
    if !has_placeholder && !extra.is_empty() {
        return Err(unexpected_args_error(name));
    }
    Ok(())
}

pub(super) fn step_has_args_placeholder(step: &Step) -> bool {
    step.argv()
        .is_some_and(|argv| argv.iter().any(|token| token == ARGS_PLACEHOLDER))
}

pub(super) fn plan_steps(
    steps: &[Step],
    extra: &[String],
    name: &str,
) -> Result<Vec<PlannedStep>, FcmdError> {
    check_args_placeholder(steps, extra, name)?;
    Ok(steps
        .iter()
        .enumerate()
        .map(|(idx, step)| PlannedStep {
            index: idx + 1,
            id: step.id.clone(),
            fcmd: step.fcmd.as_ref().map(|argv| preview_tokens(argv, extra)),
            exec: step.exec.as_ref().map(|argv| preview_tokens(argv, extra)),
            stdin: step.stdin.clone(),
            timeout_ms: step.timeout_ms,
            when: step.when.clone(),
            retry: step.retry.clone(),
            allow_failure: step.allow_failure,
        })
        .collect())
}

pub(super) fn preview_tokens(argv: &[String], extra: &[String]) -> Vec<String> {
    expand_tokens(argv, extra).0
}

pub(super) fn render_step_line(index: usize, step: &Step) -> String {
    let mut line = format!("步骤 {index}：");
    if let Some(id) = &step.id {
        line.push_str(&format!("[{id}] "));
    }
    if let Some(fcmd) = &step.fcmd {
        line.push_str(&format!("fcmd {}", fcmd.join(" ")));
    } else if let Some(exec) = &step.exec {
        line.push_str(&format!("exec {}", exec.join(" ")));
    }
    if let Some(stdin) = &step.stdin {
        line.push_str(&format!(" stdin={stdin}"));
    }
    if let Some(timeout_ms) = step.timeout_ms {
        line.push_str(&format!(" timeout_ms={timeout_ms}"));
    }
    if let Some(retry) = &step.retry {
        line.push_str(&format!(
            " retry={}x/{}ms",
            retry.max_attempts, retry.delay_ms
        ));
    }
    if step.allow_failure == Some(true) {
        line.push_str(" allow_failure");
    }
    if let Some(when) = &step.when {
        line.push_str(&format!(" when={}", render_condition(when)));
    }
    line
}

pub(super) fn render_condition(condition: &Condition) -> String {
    let value = match &condition.value {
        ConditionValue::Int(value) => value.to_string(),
        ConditionValue::Text(value) => format!("{value:?}"),
    };
    format!(
        "{}.{} {} {}",
        condition.step, condition.field, condition.op, value
    )
}

pub(super) fn expand_tokens(argv: &[String], extra: &[String]) -> (Vec<String>, bool) {
    let mut has_placeholder = false;
    let mut expanded = Vec::new();
    for token in argv {
        if token == ARGS_PLACEHOLDER {
            has_placeholder = true;
            expanded.extend(extra.iter().cloned());
        } else {
            expanded.push(token.clone());
        }
    }
    (expanded, has_placeholder)
}

pub(super) fn unexpected_args_error(name: &str) -> FcmdError {
    FcmdError::data(format!(
        "命令 `{name}` 没有 {ARGS_PLACEHOLDER} 占位符，不能传附加参数"
    ))
    .with_code("cmd.unexpected-args")
    .with_hint("在命令定义里加 {args} 占位符，或去掉 -- 后的附加参数")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StepStatus {
    Ok,
    Failed,
    Skipped,
}

#[derive(Debug, Clone)]
pub(super) struct StepState {
    pub(super) status: StepStatus,
    pub(super) exit_code: Option<i32>,
    pub(super) stdout: Option<Vec<u8>>,
    pub(super) stderr: Option<Vec<u8>>,
    pub(super) truncated: bool,
}

impl StepState {
    pub(super) fn skipped() -> Self {
        Self {
            status: StepStatus::Skipped,
            exit_code: None,
            stdout: None,
            stderr: None,
            truncated: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AttemptKind {
    Ok,
    Failed,
    Clap(ExitCode),
}

#[derive(Debug)]
pub(super) struct AttemptOutcome {
    pub(super) kind: AttemptKind,
    pub(super) exit_code: i32,
    pub(super) error_kind: &'static str,
    pub(super) message: String,
    pub(super) error: Option<Value>,
    pub(super) tool: Option<&'static str>,
    pub(super) data: Option<Value>,
    pub(super) reported_inner: bool,
    pub(super) stdout: Option<Vec<u8>>,
    pub(super) stderr: Option<Vec<u8>>,
    pub(super) truncated: bool,
    pub(super) attempts: usize,
}

impl AttemptOutcome {
    pub(super) fn ok(
        tool: Option<&'static str>,
        data: Option<Value>,
        stdout: Option<Vec<u8>>,
        stderr: Option<Vec<u8>>,
        truncated: bool,
    ) -> Self {
        Self {
            kind: AttemptKind::Ok,
            exit_code: 0,
            error_kind: "ok",
            message: String::new(),
            error: None,
            tool,
            data,
            reported_inner: false,
            stdout,
            stderr,
            truncated,
            attempts: 0,
        }
    }

    pub(super) fn from_error(
        err: &FcmdError,
        tool: Option<&'static str>,
        data: Option<Value>,
        stdout: Option<Vec<u8>>,
        stderr: Option<Vec<u8>>,
        truncated: bool,
    ) -> Self {
        Self {
            kind: AttemptKind::Failed,
            exit_code: err.exit_code().as_i32(),
            error_kind: err.kind(),
            message: err.to_string(),
            error: Some(err.to_json()),
            tool,
            data,
            reported_inner: false,
            stdout,
            stderr,
            truncated,
            attempts: 0,
        }
    }

    pub(super) fn failed_capture(
        tool: &'static str,
        exit_code: i32,
        error_kind: &'static str,
        message: String,
        error: Option<Value>,
    ) -> Self {
        let error = error.unwrap_or_else(|| FcmdError::from_kind(error_kind, &message).to_json());
        Self {
            kind: AttemptKind::Failed,
            exit_code,
            error_kind,
            message,
            error: Some(error),
            tool: Some(tool),
            data: None,
            reported_inner: false,
            stdout: None,
            stderr: None,
            truncated: false,
            attempts: 0,
        }
    }

    pub(super) fn failed_inner_reported(exit: ExitCode) -> Self {
        Self {
            kind: AttemptKind::Failed,
            exit_code: exit.as_i32(),
            error_kind: exit.error_kind(),
            message: format!("内层工具返回退出码 {}", exit.as_i32()),
            error: None,
            tool: None,
            data: None,
            reported_inner: true,
            stdout: None,
            stderr: None,
            truncated: false,
            attempts: 0,
        }
    }

    pub(super) fn clap(exit_code: ExitCode) -> Self {
        Self {
            kind: AttemptKind::Clap(exit_code),
            exit_code: exit_code.as_i32(),
            error_kind: "failure",
            message: String::new(),
            error: None,
            tool: None,
            data: None,
            reported_inner: false,
            stdout: None,
            stderr: None,
            truncated: false,
            attempts: 0,
        }
    }
}

pub(super) enum StepAttempt {
    Skipped(&'static str),
    PreError {
        argv: Vec<String>,
        outcome: AttemptOutcome,
    },
    Executed {
        argv: Vec<String>,
        outcome: AttemptOutcome,
    },
}

pub(super) fn run_steps_json(
    ctx: &Ctx,
    printer: &Printer,
    command: &Command,
    steps: &[Step],
    extra: &[String],
) -> ToolResult {
    run_steps_engine(ctx, printer, command, steps, extra)
}

pub(super) fn run_steps_text(
    ctx: &Ctx,
    command: &Command,
    steps: &[Step],
    extra: &[String],
) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    run_steps_engine(ctx, &printer, command, steps, extra)
}

pub(super) fn run_steps_engine(
    ctx: &Ctx,
    printer: &Printer,
    command: &Command,
    steps: &[Step],
    extra: &[String],
) -> ToolResult {
    check_args_placeholder(steps, extra, &command.name)?;
    let json_mode = printer.is_json();
    let total = steps.len();
    let mut outcomes: BTreeMap<String, StepState> = BTreeMap::new();
    let mut records: Vec<Value> = Vec::with_capacity(total);
    let mut ok_count = 0usize;
    let mut failed_count = 0usize;
    let mut skipped_count = 0usize;

    for (idx, step) in steps.iter().enumerate() {
        let index = idx + 1;
        let kind = step.kind().ok_or_else(|| {
            FcmdError::internal(format!(
                "命令 `{}` 第 {index} 步缺少 fcmd/exec",
                command.name
            ))
        })?;

        let attempt = 'step: {
            if let Some(condition) = &step.when {
                match eval_condition(condition, &outcomes) {
                    Ok(true) => {}
                    Ok(false) => break 'step StepAttempt::Skipped("condition"),
                    Err(err) => {
                        let argv = preview_step_argv(step, extra);
                        break 'step StepAttempt::PreError {
                            argv,
                            outcome: AttemptOutcome::from_error(
                                &err, None, None, None, None, false,
                            ),
                        };
                    }
                }
            }

            let resolved = resolve_inputs(step, kind, extra, &outcomes);
            let (argv, stdin) = match resolved {
                Ok(value) => value,
                Err(err) => {
                    let argv = preview_step_argv(step, extra);
                    break 'step StepAttempt::PreError {
                        argv,
                        outcome: AttemptOutcome::from_error(&err, None, None, None, None, false),
                    };
                }
            };

            let max_attempts = step
                .retry
                .as_ref()
                .map(|retry| retry.max_attempts as usize)
                .unwrap_or(1);
            let delay_ms = step.retry.as_ref().map(|retry| retry.delay_ms).unwrap_or(0);
            let mut attempts = 0usize;
            loop {
                attempts += 1;
                let mut outcome =
                    execute_step_once(ctx, step, kind, &argv, stdin.as_deref(), json_mode)?;
                if let AttemptKind::Clap(exit_code) = outcome.kind {
                    return Err(FcmdError::already_reported(exit_code));
                }
                if outcome.kind == AttemptKind::Failed && attempts < max_attempts {
                    if delay_ms > 0 {
                        std::thread::sleep(Duration::from_millis(delay_ms));
                    }
                    continue;
                }
                outcome.attempts = attempts;
                break 'step StepAttempt::Executed { argv, outcome };
            }
        };

        match attempt {
            StepAttempt::Skipped(reason) => {
                if let Some(id) = &step.id {
                    outcomes.insert(id.clone(), StepState::skipped());
                }
                records.push(skipped_step_record(index, step, extra, reason));
                skipped_count += 1;
                continue;
            }
            StepAttempt::PreError { argv, outcome } | StepAttempt::Executed { argv, outcome } => {
                let is_exec = kind == StepKind::Exec;
                if !json_mode && is_exec {
                    if !ctx.quiet
                        && let Some(bytes) = &outcome.stdout
                    {
                        let _ = io::stdout().write_all(bytes);
                        let _ = io::stdout().flush();
                    }
                    if let Some(bytes) = &outcome.stderr {
                        let _ = io::stderr().write_all(bytes);
                        let _ = io::stderr().flush();
                    }
                }

                records.push(executed_step_record(index, step, &argv, &outcome));
                let state = StepState {
                    status: match outcome.kind {
                        AttemptKind::Ok => StepStatus::Ok,
                        AttemptKind::Failed => StepStatus::Failed,
                        AttemptKind::Clap(_) => StepStatus::Failed,
                    },
                    exit_code: Some(outcome.exit_code),
                    stdout: outcome.stdout.clone(),
                    stderr: outcome.stderr.clone(),
                    truncated: outcome.truncated,
                };
                if let Some(id) = &step.id {
                    outcomes.insert(id.clone(), state);
                }

                match outcome.kind {
                    AttemptKind::Ok => {
                        ok_count += 1;
                    }
                    AttemptKind::Clap(_) => {
                        return Err(FcmdError::internal("clap 结果不应进入步骤汇总"));
                    }
                    AttemptKind::Failed => {
                        failed_count += 1;
                        if step.allow_failure.unwrap_or(false) {
                            if !json_mode && is_exec {
                                printer.fail(format!(
                                    "命令 `{}` 第 {index} 步失败（allow_failure）：{}",
                                    command.name, outcome.message
                                ));
                            }
                            continue;
                        }
                        if json_mode {
                            for (skip_idx, skip_step) in steps.iter().enumerate().skip(idx + 1) {
                                records.push(skipped_step_record(
                                    skip_idx + 1,
                                    skip_step,
                                    extra,
                                    "upstream-failed",
                                ));
                            }
                        }
                        let outer_message = format!(
                            "命令 `{}` 第 {index} 步失败：{}",
                            command.name, outcome.message
                        );
                        if !json_mode && outcome.reported_inner {
                            return Err(FcmdError::already_reported(ExitCode::from_i32(
                                outcome.exit_code,
                            )));
                        }
                        return Err(step_failed_error(
                            outcome.error_kind,
                            outer_message,
                            Value::Array(records),
                        ));
                    }
                }
            }
        }
    }

    if json_mode {
        printer.data(&json!({
            "action": "run",
            "name": command.name.as_str(),
            "source": command.source.as_str(),
            "steps": records,
            "summary": {
                "total": total,
                "ok": ok_count,
                "failed": failed_count,
                "skipped": skipped_count,
            },
        }));
    }
    Ok(())
}

pub(super) fn execute_step_once(
    ctx: &Ctx,
    step: &Step,
    kind: StepKind,
    argv: &[String],
    stdin: Option<&[u8]>,
    json_mode: bool,
) -> Result<AttemptOutcome, FcmdError> {
    match kind {
        StepKind::Fcmd => {
            if json_mode {
                Ok(match crate::run_embedded_capture(ctx, argv) {
                    crate::EmbeddedCapture::Ok { tool, data } => {
                        AttemptOutcome::ok(Some(tool), Some(data), None, None, false)
                    }
                    crate::EmbeddedCapture::Failed {
                        tool,
                        exit_code,
                        kind,
                        message,
                        error,
                    } => AttemptOutcome::failed_capture(
                        tool,
                        exit_code.as_i32(),
                        kind,
                        message,
                        error,
                    ),
                    crate::EmbeddedCapture::Clap { exit_code } => AttemptOutcome::clap(exit_code),
                })
            } else {
                match crate::run_embedded(ctx, argv) {
                    Ok(()) => Ok(AttemptOutcome::ok(None, None, None, None, false)),
                    Err(err) => {
                        if let Some(exit) = err.reported_exit() {
                            if exit == ExitCode::Ok {
                                Ok(AttemptOutcome::ok(None, None, None, None, false))
                            } else if exit == ExitCode::Usage {
                                Ok(AttemptOutcome::clap(ExitCode::Usage))
                            } else {
                                Ok(AttemptOutcome::failed_inner_reported(exit))
                            }
                        } else {
                            Err(err)
                        }
                    }
                }
            }
        }
        StepKind::Exec => run_exec_once(step, argv, stdin),
    }
}

pub(super) fn run_exec_once(
    step: &Step,
    argv: &[String],
    stdin: Option<&[u8]>,
) -> Result<AttemptOutcome, FcmdError> {
    let Some(program) = argv.first() else {
        return Err(FcmdError::internal("exec 步骤缺少程序名"));
    };
    let timeout_ms = step.timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS);
    let mut command = std::process::Command::new(program);
    command.args(&argv[1..]);
    match fcmd_core::process::output_limited(
        &mut command,
        Duration::from_millis(timeout_ms),
        EXEC_CAPTURE_LIMIT,
        stdin,
    ) {
        Err(err) => {
            let error = FcmdError::precondition(format!("启动外部程序 `{program}` 失败：{err}"))
                .with_code("cmd.external-spawn-failed")
                .with_hint("确认程序存在且可执行，或改成绝对路径后重试");
            Ok(AttemptOutcome::from_error(
                &error,
                Some("exec"),
                None,
                None,
                None,
                false,
            ))
        }
        Ok(output) => {
            let data = json!({
                "stdout": decode_output(&output.stdout),
                "stderr": decode_output(&output.stderr),
                "program_exit_code": output.code,
                "timed_out": output.timed_out,
                "truncated": output.truncated,
            });
            let stdout = Some(output.stdout.clone());
            let stderr = Some(output.stderr.clone());
            if output.timed_out {
                let error =
                    FcmdError::failure(format!("外部程序 `{program}` 超时（{timeout_ms} ms）"))
                        .with_code("cmd.external-timeout")
                        .with_hint("调大 timeout_ms 或检查外部程序是否卡住后重试");
                Ok(AttemptOutcome::from_error(
                    &error,
                    Some("exec"),
                    Some(data),
                    stdout,
                    stderr,
                    output.truncated,
                ))
            } else if output.code == Some(0) {
                Ok(AttemptOutcome::ok(
                    Some("exec"),
                    Some(data),
                    stdout,
                    stderr,
                    output.truncated,
                ))
            } else {
                let detail = match output.code {
                    Some(code) => format!("退出码 {code}"),
                    None => "被信号终止".to_string(),
                };
                let error = FcmdError::failure(format!("外部程序 `{program}` {detail}"))
                    .with_code("cmd.external-failed")
                    .with_hint("检查外部程序的退出码与 stderr 后修复命令或重试");
                Ok(AttemptOutcome::from_error(
                    &error,
                    Some("exec"),
                    Some(data),
                    stdout,
                    stderr,
                    output.truncated,
                ))
            }
        }
    }
}

pub(super) fn resolve_inputs(
    step: &Step,
    kind: StepKind,
    extra: &[String],
    outcomes: &BTreeMap<String, StepState>,
) -> Result<(Vec<String>, Option<Vec<u8>>), FcmdError> {
    let source = step
        .argv()
        .ok_or_else(|| FcmdError::internal("步骤缺少 fcmd 或 exec"))?;
    let argv = resolve_argv(source, extra, outcomes)?;
    let stdin = if kind == StepKind::Exec {
        resolve_stdin(step, outcomes)?
    } else {
        None
    };
    Ok((argv, stdin))
}

pub(super) fn resolve_argv(
    argv: &[String],
    extra: &[String],
    outcomes: &BTreeMap<String, StepState>,
) -> Result<Vec<String>, FcmdError> {
    let mut resolved = Vec::new();
    for token in argv {
        if token == ARGS_PLACEHOLDER {
            resolved.extend(extra.iter().cloned());
            continue;
        }
        if let Some((id, field)) = parse_step_ref(token) {
            let state = outcomes
                .get(id)
                .filter(|state| state.status == StepStatus::Ok)
                .ok_or_else(|| step_value_unavailable(id))?;
            if state.truncated {
                return Err(step_output_invalid(id, "输出超过 1 MiB 捕获上限，已截断"));
            }
            let bytes = match field {
                "stdout" => state.stdout.as_deref(),
                "stderr" => state.stderr.as_deref(),
                _ => None,
            }
            .unwrap_or(&[]);
            let text = std::str::from_utf8(bytes)
                .map_err(|_| step_output_invalid(id, "输出不是合法 UTF-8"))?;
            resolved.push(trim_trailing_newlines(text).to_string());
            continue;
        }
        resolved.push(token.clone());
    }
    Ok(resolved)
}

pub(super) fn resolve_stdin(
    step: &Step,
    outcomes: &BTreeMap<String, StepState>,
) -> Result<Option<Vec<u8>>, FcmdError> {
    let Some(reference) = &step.stdin else {
        return Ok(None);
    };
    let id = parse_stdin_ref(reference)
        .ok_or_else(|| FcmdError::internal("stdin 引用格式未通过加载校验"))?;
    let state = outcomes
        .get(id)
        .filter(|state| state.status == StepStatus::Ok)
        .ok_or_else(|| step_value_unavailable(id))?;
    if state.truncated {
        return Err(step_output_invalid(id, "输出超过 1 MiB 捕获上限，已截断"));
    }
    Ok(Some(state.stdout.clone().unwrap_or_default()))
}

pub(super) fn eval_condition(
    condition: &Condition,
    outcomes: &BTreeMap<String, StepState>,
) -> Result<bool, FcmdError> {
    let Some(state) = outcomes.get(&condition.step) else {
        return Err(FcmdError::internal(format!(
            "when 引用的步骤 `{}` 没有运行记录",
            condition.step
        )));
    };
    if state.status == StepStatus::Skipped {
        return Ok(false);
    }
    match condition.field.as_str() {
        "exit_code" => {
            let actual = state.exit_code.unwrap_or(0) as i64;
            let ConditionValue::Int(expected) = &condition.value else {
                return Err(FcmdError::internal("exit_code 条件值不是整数"));
            };
            Ok(match condition.op.as_str() {
                "eq" => actual == *expected,
                "ne" => actual != *expected,
                _ => false,
            })
        }
        "stdout" | "stderr" => {
            let text = state_text(state, &condition.field, &condition.step)?;
            let ConditionValue::Text(expected) = &condition.value else {
                return Err(FcmdError::internal("文本条件值不是字符串"));
            };
            Ok(match condition.op.as_str() {
                "eq" => text == *expected,
                "ne" => text != *expected,
                "contains" => text.contains(expected.as_str()),
                "starts_with" => text.starts_with(expected.as_str()),
                "ends_with" => text.ends_with(expected.as_str()),
                _ => false,
            })
        }
        _ => Err(FcmdError::internal("when 条件字段未通过加载校验")),
    }
}

pub(super) fn state_text(state: &StepState, field: &str, id: &str) -> Result<String, FcmdError> {
    if state.truncated {
        return Err(step_output_invalid(id, "输出超过 1 MiB 捕获上限，已截断"));
    }
    let bytes = match field {
        "stdout" => state.stdout.as_deref(),
        "stderr" => state.stderr.as_deref(),
        _ => None,
    }
    .unwrap_or(&[]);
    let text =
        std::str::from_utf8(bytes).map_err(|_| step_output_invalid(id, "输出不是合法 UTF-8"))?;
    Ok(trim_trailing_newlines(text).to_string())
}

pub(super) fn trim_trailing_newlines(text: &str) -> &str {
    text.trim_end_matches(['\r', '\n'])
}

pub(super) fn parse_step_ref(token: &str) -> Option<(&str, &str)> {
    let rest = token.strip_prefix("{steps.")?;
    let rest = rest.strip_suffix('}')?;
    let (id, field) = rest.split_once('.')?;
    if field == "stdout" || field == "stderr" {
        Some((id, field))
    } else {
        None
    }
}

pub(super) fn parse_stdin_ref(reference: &str) -> Option<&str> {
    let (id, field) = parse_step_ref(reference)?;
    if field == "stdout" { Some(id) } else { None }
}

pub(super) fn preview_step_argv(step: &Step, extra: &[String]) -> Vec<String> {
    step.argv()
        .map(|argv| preview_tokens(argv, extra))
        .unwrap_or_default()
}

pub(super) fn executed_step_record(
    index: usize,
    step: &Step,
    argv: &[String],
    outcome: &AttemptOutcome,
) -> Value {
    let mut map = Map::new();
    map.insert("index".to_string(), json!(index));
    if let Some(id) = &step.id {
        map.insert("id".to_string(), json!(id));
    }
    if step.fcmd.is_some() {
        map.insert("fcmd".to_string(), json!(argv));
    } else {
        map.insert("exec".to_string(), json!(argv));
    }
    if let Some(tool) = outcome.tool {
        map.insert("tool".to_string(), json!(tool));
    }
    map.insert(
        "status".to_string(),
        json!(if outcome.kind == AttemptKind::Ok {
            "ok"
        } else {
            "failed"
        }),
    );
    map.insert("attempts".to_string(), json!(outcome.attempts));
    map.insert("exit_code".to_string(), json!(outcome.exit_code));
    if let Some(data) = &outcome.data {
        map.insert("data".to_string(), data.clone());
    }
    if let Some(error) = &outcome.error {
        map.insert("error".to_string(), error.clone());
    }
    Value::Object(map)
}

pub(super) fn skipped_step_record(
    index: usize,
    step: &Step,
    extra: &[String],
    reason: &str,
) -> Value {
    let mut map = Map::new();
    map.insert("index".to_string(), json!(index));
    if let Some(id) = &step.id {
        map.insert("id".to_string(), json!(id));
    }
    if let Some(fcmd) = &step.fcmd {
        map.insert("fcmd".to_string(), json!(preview_tokens(fcmd, extra)));
    } else if let Some(exec) = &step.exec {
        map.insert("exec".to_string(), json!(preview_tokens(exec, extra)));
    }
    map.insert("status".to_string(), json!("skipped"));
    map.insert("reason".to_string(), json!(reason));
    Value::Object(map)
}

pub(super) fn step_value_unavailable(id: &str) -> FcmdError {
    FcmdError::data(format!(
        "无法引用步骤 `{id}` 的值：该步骤未成功执行或不可用"
    ))
    .with_code("cmd.step-value-unavailable")
    .with_hint("只引用已成功执行且声明了 id 的前置 exec 步骤")
}

pub(super) fn step_output_invalid(id: &str, detail: &str) -> FcmdError {
    FcmdError::data(format!("无法引用步骤 `{id}` 的输出：{detail}"))
        .with_code("cmd.step-output-invalid")
        .with_hint("确保引用步骤的输出是合法 UTF-8 且未超过 1 MiB 捕获上限")
}

pub(super) fn step_failed_error(
    kind: &str,
    message: String,
    details: serde_json::Value,
) -> FcmdError {
    FcmdError::from_kind(kind, message)
        .with_details(details)
        .with_code("cmd.step-failed")
        .with_hint("查看 error.details 中失败步骤的输出并修复后重试")
}

pub(super) fn unknown_command_error(name: &str) -> FcmdError {
    FcmdError::data(format!("命令 `{name}` 不存在"))
        .with_code("cmd.unknown-command")
        .with_hint("先用 fcmd cmd list 查看已有自定义命令")
}
