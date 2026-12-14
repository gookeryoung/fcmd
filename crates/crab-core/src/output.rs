//! 输出契约：人看的文本走 stdout，诊断走 stderr，`--json` 走稳定信封。
//!
//! 信封形状（S0001，改动属于契约变更）：
//! ```json
//! {"ok":true,"tool":"hash","version":"0.1.0","data":{...}}
//! {"ok":false,"tool":"hash","version":"0.1.0","error":{"kind":"data","message":"..."}}
//! ```
//! `kind` 与退出码一一对应，是脚本唯一该用来分支的字段；`message` 允许改文案。

use std::io::{self, Write};

use serde::Serialize;

use crate::context::Ctx;
use crate::error::CrabError;

const VERSION: &str = env!("CARGO_PKG_VERSION");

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
                let _ = writeln!(io::stdout(), "{text}");
            }
            Err(err) => {
                let _ = writeln!(io::stderr(), "[crab] 序列化输出失败：{err}");
            }
        }
    }

    /// 一行给人看的正文。
    pub fn line(&self, message: impl AsRef<str>) {
        if self.quiet || self.json {
            return;
        }
        let _ = writeln!(io::stdout(), "{}", message.as_ref());
    }

    /// 成功标记行（带绿色 ✓，`--quiet` 与 `--json` 下不输出）。
    pub fn ok(&self, message: impl AsRef<str>) {
        if self.quiet || self.json {
            return;
        }
        let mark = self.paint("32", "✓");
        let _ = writeln!(io::stdout(), "{mark} {}", message.as_ref());
    }

    /// 失败标记行（带红色 ✗，`--quiet` 下仍输出，因为这是错误）。
    pub fn fail(&self, message: impl AsRef<str>) {
        if self.json {
            return;
        }
        let mark = self.paint("31", "✗");
        let _ = writeln!(io::stderr(), "{mark} {}", message.as_ref());
    }

    /// 只在 `-v` 下出现的补充信息。
    pub fn detail(&self, verbosity: u8, message: impl AsRef<str>) {
        if self.quiet || self.json || verbosity == 0 {
            return;
        }
        let prefix = self.paint("2", "  ·");
        let _ = writeln!(io::stdout(), "{prefix} {}", message.as_ref());
    }

    /// 统一的错误出口：`--json` 打信封，否则打一行到 stderr。
    pub fn error(&self, err: &CrabError) {
        if self.json {
            let envelope = ErrorEnvelope {
                ok: false,
                tool: self.tool,
                version: VERSION,
                error: ErrorBody {
                    kind: err.kind(),
                    message: &err.to_string(),
                },
            };
            if let Ok(text) = serde_json::to_string(&envelope) {
                let _ = writeln!(io::stdout(), "{text}");
            }
            return;
        }
        self.fail(err.to_string());
    }

    fn paint(&self, code: &str, text: &str) -> String {
        if self.color {
            format!("\u{1b}[{code}m{text}\u{1b}[0m")
        } else {
            text.to_string()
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
    }
}
