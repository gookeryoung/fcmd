//! 输出契约：人看的文本走 stdout，诊断走 stderr，`--json` 走稳定信封。
//!
//! 信封形状（S0001，改动属于契约变更）：
//! ```json
//! {"ok":true,"tool":"hash","version":"0.1.0","data":{...}}
//! {"ok":false,"tool":"hash","version":"0.1.0","error":{"kind":"data","message":"..."}}
//! ```
//! `kind` 与退出码一一对应，是脚本唯一该用来分支的字段；`message` 允许改文案。
//!
//! 着色只作用于人读文本：`--json` 的字节里永远没有 ANSI。写终端时经过 `anstream`，
//! 由它负责 Windows 旧控制台的 ANSI → Win32 转换；`color` 为假时直接写，零额外开销。

use std::cell::RefCell;
use std::io::{self, Write};

use anstream::{AutoStream, ColorChoice};
use serde::Serialize;

use crate::VERSION;
use crate::context::Ctx;
use crate::error::FcmdError;
use crate::style::Style;

thread_local! {
    /// `cmd run` 多步执行的 JSON 聚合：捕获每步原本要写到 stdout 的信封行。
    static CAPTURE: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

/// 在 `f` 执行期间捕获 `--json` 信封文本（不写 stdout），返回 `(f 的返回值, 信封行)`。
///
/// 仅供 `fcmd-cli` 的 `cmd run` 多步执行在进程内汇聚原样信封；普通输出路径不启用捕获。
pub fn capture_json<T>(f: impl FnOnce() -> T) -> (T, Vec<String>) {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            CAPTURE.with(|cell| {
                let _ = cell.borrow_mut().take();
            });
        }
    }

    let _reset = Reset;
    CAPTURE.with(|cell| *cell.borrow_mut() = Some(Vec::new()));
    let value = f();
    let lines = CAPTURE.with(|cell| cell.borrow_mut().take().unwrap_or_default());
    (value, lines)
}

fn capture_line(text: &str) -> bool {
    CAPTURE.with(|cell| {
        let mut slot = cell.borrow_mut();
        if let Some(lines) = slot.as_mut() {
            lines.push(text.to_string());
            true
        } else {
            false
        }
    })
}

pub struct Printer {
    json: bool,
    quiet: bool,
    color: bool,
    tool: &'static str,
}

#[derive(Serialize)]
struct OkEnvelope<'a, T: Serialize> {
    ok: bool,
    tool: &'a str,
    version: &'a str,
    data: T,
}

#[derive(Serialize)]
struct ErrorBody<'a> {
    kind: &'a str,
    message: &'a str,
    /// 稳定机器码：可选，未分类错误不输出（ADR 0028）。
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<&'a str>,
    /// 可执行提示：可选，未提供不输出（ADR 0028）。
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<&'a str>,
    /// 可选明细：只有需要结构化定位的工具会填（ADR 0015）。
    #[serde(skip_serializing_if = "Option::is_none")]
    details: Option<&'a serde_json::Value>,
}

#[derive(Serialize)]
struct ErrorEnvelope<'a> {
    ok: bool,
    tool: &'a str,
    version: &'a str,
    error: ErrorBody<'a>,
}

impl Printer {
    pub fn new(ctx: &Ctx, tool: &'static str) -> Self {
        Self {
            json: ctx.json,
            quiet: ctx.quiet,
            color: ctx.color,
            tool,
        }
    }

    pub fn is_json(&self) -> bool {
        self.json
    }

    /// 输出成功信封（仅 `--json`）。
    pub fn data<T: Serialize>(&self, data: &T) {
        let envelope = OkEnvelope {
            ok: true,
            tool: self.tool,
            version: VERSION,
            data,
        };
        match serde_json::to_string(&envelope) {
            Ok(text) => {
                let line = format!("{text}\n");
                if self.json && capture_line(&line) {
                    return;
                }
                self.write_stdout(&line);
            }
            Err(err) => {
                let _ = writeln!(io::stderr(), "[fcmd] 序列化输出失败：{err}");
            }
        }
    }

    /// 按输出模式二选一：`--json` 时写成功信封，否则把输出交给 `text` 闭包。
    ///
    /// 用于把一个动作的「结构化结果 + 人读文本」放在同一处，避免各工具重复写
    /// `if printer.is_json() { printer.data(...); return Ok(()); }` 分支。
    pub fn emit<T: Serialize>(&self, data: &T, text: impl FnOnce(&Printer)) {
        if self.json {
            self.data(data);
        } else {
            text(self);
        }
    }

    /// 一行给人看的正文。
    pub fn line(&self, message: impl AsRef<str>) {
        if self.quiet || self.json {
            return;
        }
        self.write_stdout(&format!("{}\n", message.as_ref()));
    }

    /// 一段已排版好的多行文本（自行保证结尾换行），`--quiet` 与 `--json` 下不输出。
    pub fn block(&self, text: &str) {
        if self.quiet || self.json {
            return;
        }
        self.write_stdout(text);
    }

    /// 与 [`block`](Self::block) 相同，但走 stderr；用于「没给子命令」这类用法提示。
    pub fn block_err(&self, text: &str) {
        self.write_stderr(text);
    }

    /// 按当前颜色开关给文本上色；关闭时原样返回。
    pub fn paint(&self, style: Style, text: &str) -> String {
        style.paint(text, self.color)
    }

    /// 成功标记行（带绿色 ✓，`--quiet` 与 `--json` 下不输出）。
    pub fn ok(&self, message: impl AsRef<str>) {
        if self.quiet || self.json {
            return;
        }
        let mark = self.paint(Style::SUCCESS, "✓");
        self.write_stdout(&format!("{mark} {}\n", message.as_ref()));
    }

    /// 失败标记行（带红色 ✗，`--quiet` 下仍输出，因为这是错误）。
    pub fn fail(&self, message: impl AsRef<str>) {
        if self.json {
            return;
        }
        let mark = self.paint(Style::FAILURE, "✗");
        self.write_stderr(&format!("{mark} {}\n", message.as_ref()));
    }

    /// 只在 `-v` 下出现的补充信息。
    pub fn detail(&self, verbosity: u8, message: impl AsRef<str>) {
        if self.quiet || self.json || verbosity == 0 {
            return;
        }
        let prefix = self.paint(Style::MUTED, "  ·");
        self.write_stdout(&format!("{prefix} {}\n", message.as_ref()));
    }

    /// 统一的错误出口：`--json` 打信封，否则打一行到 stderr。
    pub fn error(&self, err: &FcmdError) {
        if self.json {
            let envelope = ErrorEnvelope {
                ok: false,
                tool: self.tool,
                version: VERSION,
                error: ErrorBody {
                    kind: err.kind(),
                    message: &err.to_string(),
                    code: err.code(),
                    hint: err.hint(),
                    details: err.details(),
                },
            };
            if let Ok(text) = serde_json::to_string(&envelope) {
                let line = format!("{text}\n");
                if self.json && capture_line(&line) {
                    return;
                }
                self.write_stdout(&line);
            }
            return;
        }
        self.fail(err.to_string());
        if let Some(hint) = err.hint() {
            self.write_stderr(&format!("  提示：{hint}\n"));
        }
    }

    fn write_stdout(&self, text: &str) {
        if self.color {
            let mut stream = AutoStream::new(io::stdout(), ColorChoice::Always);
            let _ = stream.write_all(text.as_bytes());
        } else {
            let _ = io::stdout().write_all(text.as_bytes());
        }
    }

    fn write_stderr(&self, text: &str) {
        if self.color {
            let mut stream = AutoStream::new(io::stderr(), ColorChoice::Always);
            let _ = stream.write_all(text.as_bytes());
        } else {
            let _ = io::stderr().write_all(text.as_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quiet_ctx() -> Ctx {
        Ctx::without_config(false, true, 0, Some(crate::context::ColorMode::Never))
    }

    #[test]
    fn quiet_printer_suppresses_lines() {
        // 只验证不 panic；真正的输出断言由 cli_e2e 覆盖。
        let printer = Printer::new(&quiet_ctx(), "test");
        assert!(!printer.is_json());
        printer.line("不会输出");
        printer.ok("不会输出");
        printer.block("不会输出\n");
    }

    #[test]
    fn emit_picks_json_or_text_branch() {
        let json_ctx = Ctx::without_config(true, false, 0, Some(crate::context::ColorMode::Never));
        let ((), lines) = capture_json(|| {
            let printer = Printer::new(&json_ctx, "hash");
            printer.emit(&serde_json::json!({"items": [1]}), |_| {
                panic!("--json 分支不该调用文本闭包");
            });
        });
        assert_eq!(lines.len(), 1);
        let value: serde_json::Value = serde_json::from_str(lines[0].trim()).expect("成功信封");
        assert_eq!(value["tool"], "hash");
        assert_eq!(value["data"]["items"], serde_json::json!([1]));

        let text_ctx = Ctx::without_config(false, false, 0, Some(crate::context::ColorMode::Never));
        let printer = Printer::new(&text_ctx, "hash");
        let mut called = false;
        printer.emit(&serde_json::json!({"items": [1]}), |printer| {
            assert!(!printer.is_json());
            called = true;
        });
        assert!(called);
    }

    #[test]
    fn paint_is_plain_when_color_is_off() {
        let printer = Printer::new(&quiet_ctx(), "test");
        assert_eq!(printer.paint(Style::SUCCESS, "✓"), "✓");
    }

    #[test]
    fn capture_json_collects_data_and_error_envelopes() {
        let ctx = Ctx::without_config(true, false, 0, Some(crate::context::ColorMode::Never));
        let ((), lines) = capture_json(|| {
            let printer = Printer::new(&ctx, "hash");
            printer.data(&serde_json::json!({"items": []}));
            printer.error(&FcmdError::data("坏了"));
        });
        assert_eq!(lines.len(), 2);
        let first: serde_json::Value = serde_json::from_str(lines[0].trim()).expect("成功信封");
        assert_eq!(first["ok"], true);
        assert_eq!(first["tool"], "hash");
        assert_eq!(first["data"]["items"], serde_json::json!([]));
        let second: serde_json::Value = serde_json::from_str(lines[1].trim()).expect("错误信封");
        assert_eq!(second["ok"], false);
        assert_eq!(second["tool"], "hash");
        assert_eq!(second["error"]["kind"], "data");
        assert_eq!(second["error"]["message"], "坏了");
    }

    #[test]
    fn error_body_omits_absent_code_and_hint() {
        let body = ErrorBody {
            kind: "data",
            message: "坏了",
            code: None,
            hint: None,
            details: None,
        };
        assert_eq!(
            serde_json::to_string(&body).unwrap(),
            r#"{"kind":"data","message":"坏了"}"#
        );
    }

    #[test]
    fn error_body_serializes_code_hint_and_details_in_order() {
        let details = serde_json::json!([{"rule": "x"}]);
        let body = ErrorBody {
            kind: "check_failed",
            message: "未通过",
            code: Some("check.failed"),
            hint: Some("修复后重试"),
            details: Some(&details),
        };
        assert_eq!(
            serde_json::to_string(&body).unwrap(),
            r#"{"kind":"check_failed","message":"未通过","code":"check.failed","hint":"修复后重试","details":[{"rule":"x"}]}"#
        );
    }
}
