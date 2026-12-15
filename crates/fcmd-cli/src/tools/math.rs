//! `fcmd math`：安全表达式求值、平方根、幂与阶乘。
//!
//! 表达式只支持数字字面量、括号、`+ - * / // % **` 与一元正负号，不执行函数调用、
//! 变量或属性访问。内部用 `f64`，因此极大整数会损失精度；`factorial` 单独限制在
//! `0..=20`，避免静默溢出。

use clap::{Args, Subcommand};
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde_json::json;

pub const NAME: &str = "math";

const MAX_FACTORIAL: u32 = 20;

#[derive(Debug, Args)]
pub struct MathArgs {
    #[command(subcommand)]
    pub command: MathCommand,
}

#[derive(Debug, Subcommand)]
pub enum MathCommand {
    /// 求值数学表达式
    Eval {
        /// 表达式，如 `1 + 2 * 3`
        #[arg(value_name = "EXPR", allow_hyphen_values = true)]
        expr: String,
    },
    /// 计算平方根
    Sqrt {
        /// 非负数
        #[arg(value_name = "X", allow_hyphen_values = true)]
        x: f64,
    },
    /// 计算 base 的 exp 次幂
    Pow {
        /// 底数
        #[arg(value_name = "BASE", allow_hyphen_values = true)]
        base: f64,
        /// 指数
        #[arg(value_name = "EXP", allow_hyphen_values = true)]
        exp: f64,
    },
    /// 计算阶乘
    Factorial {
        /// 0 到 20 的整数
        #[arg(value_name = "N", allow_hyphen_values = true)]
        n: String,
    },
}

pub fn run(ctx: &Ctx, args: &MathArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);

    match &args.command {
        MathCommand::Eval { expr } => {
            let value = eval_expr(expr)?;
            if printer.is_json() {
                printer.data(&json!({
                    "action": "eval",
                    "expr": expr,
                    "result": json_number(value),
                }));
            } else {
                printer.line(format_eval(value));
            }
        }
        MathCommand::Sqrt { x } => {
            let value = sqrt_value(*x)?;
            if printer.is_json() {
                printer.data(&json!({
                    "action": "sqrt",
                    "value": x,
                    "result": value,
                }));
            } else {
                printer.line(format_float(value));
            }
        }
        MathCommand::Pow { base, exp } => {
            let value = power(*base, *exp)?;
            if printer.is_json() {
                printer.data(&json!({
                    "action": "pow",
                    "base": base,
                    "exp": exp,
                    "result": value,
                }));
            } else {
                printer.line(format_float(value));
            }
        }
        MathCommand::Factorial { n } => {
            let input = parse_factorial_input(n)?;
            let value = factorial_value(input)?;
            if printer.is_json() {
                printer.data(&json!({
                    "action": "factorial",
                    "value": input,
                    "result": value,
                }));
            } else {
                printer.line(value.to_string());
            }
        }
    }

    Ok(())
}

fn eval_expr(expr: &str) -> Result<f64, FcmdError> {
    let mut parser = Parser::new(expr);
    let value = parser.expression()?;
    parser.skip_whitespace();
    if parser.position != parser.input.len() {
        return Err(parser.syntax_error("表达式末尾还有无法识别的内容"));
    }
    Ok(value)
}

fn sqrt_value(x: f64) -> Result<f64, FcmdError> {
    ensure_finite(x, "sqrt 的输入")?;
    if x < 0.0 {
        return Err(FcmdError::data(format!("sqrt 要求非负数，当前: {x}")));
    }
    Ok(x.sqrt())
}

fn power(base: f64, exp: f64) -> Result<f64, FcmdError> {
    ensure_finite(base, "pow 的底数")?;
    ensure_finite(exp, "pow 的指数")?;
    let result = base.powf(exp);
    ensure_finite(result, "pow 的结果")
}

fn parse_factorial_input(input: &str) -> Result<u32, FcmdError> {
    let text = input.trim();
    let digits = text.strip_prefix('+').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(FcmdError::data(format!(
            "factorial 要求 0..={MAX_FACTORIAL} 的整数，当前: {input:?}"
        )));
    }
    digits.parse::<u32>().map_err(|_| {
        FcmdError::data(format!(
            "factorial 要求 0..={MAX_FACTORIAL} 的整数，当前: {input:?}"
        ))
    })
}

fn factorial_value(n: u32) -> Result<u64, FcmdError> {
    if n > MAX_FACTORIAL {
        return Err(FcmdError::data(format!(
            "factorial 只支持 0..={MAX_FACTORIAL}，当前: {n}"
        )));
    }
    let mut result = 1_u64;
    for value in 2..=n {
        result = result
            .checked_mul(u64::from(value))
            .ok_or_else(|| FcmdError::data(format!("factorial 结果溢出 u64：{n}!")))?;
    }
    Ok(result)
}

fn ensure_finite(value: f64, label: &str) -> Result<f64, FcmdError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(FcmdError::data(format!("{label}不是有限数值")))
    }
}

fn json_number(value: f64) -> serde_json::Value {
    if value.is_finite() && value.fract() == 0.0 && value.abs() <= i64::MAX as f64 {
        json!(value as i64)
    } else {
        json!(value)
    }
}

fn format_eval(value: f64) -> String {
    let value = if value == 0.0 { 0.0 } else { value };
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{value:.0}")
    } else {
        format!("{value}")
    }
}

fn format_float(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{value:.1}")
    } else {
        format!("{value}")
    }
}

struct Parser<'a> {
    input: &'a [u8],
    position: usize,
}

impl<'a> Parser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            input: input.as_bytes(),
            position: 0,
        }
    }

    fn expression(&mut self) -> Result<f64, FcmdError> {
        let mut value = self.term()?;
        loop {
            self.skip_whitespace();
            match self.peek() {
                Some(b'+') => {
                    self.position += 1;
                    value += self.term()?;
                }
                Some(b'-') => {
                    self.position += 1;
                    value -= self.term()?;
                }
                _ => break,
            }
            ensure_finite(value, "表达式结果")?;
        }
        Ok(value)
    }

    fn term(&mut self) -> Result<f64, FcmdError> {
        let mut value = self.unary()?;
        loop {
            self.skip_whitespace();
            match self.peek() {
                Some(b'*') if !self.starts_with(b"**") => {
                    self.position += 1;
                    value = ensure_finite(value * self.unary()?, "乘法结果")?;
                }
                Some(b'/') if self.starts_with(b"//") => {
                    self.position += 2;
                    value = floor_divide(value, self.unary()?)?;
                }
                Some(b'/') => {
                    self.position += 1;
                    value = divide(value, self.unary()?)?;
                }
                Some(b'%') => {
                    self.position += 1;
                    value = modulo(value, self.unary()?)?;
                }
                _ => break,
            }
        }
        Ok(value)
    }

    fn unary(&mut self) -> Result<f64, FcmdError> {
        self.skip_whitespace();
        if self.consume(b'+') {
            self.unary()
        } else if self.consume(b'-') {
            Ok(-self.unary()?)
        } else {
            self.power()
        }
    }

    fn power(&mut self) -> Result<f64, FcmdError> {
        let base = self.primary()?;
        self.skip_whitespace();
        if self.starts_with(b"**") {
            self.position += 2;
            let exp = self.unary()?;
            return ensure_finite(base.powf(exp), "幂运算结果");
        }
        Ok(base)
    }

    fn primary(&mut self) -> Result<f64, FcmdError> {
        self.skip_whitespace();
        if self.consume(b'(') {
            let value = self.expression()?;
            self.skip_whitespace();
            if !self.consume(b')') {
                return Err(self.syntax_error("缺少右括号"));
            }
            return Ok(value);
        }

        match self.peek() {
            Some(byte) if byte.is_ascii_digit() || byte == b'.' => self.number(),
            Some(_) => Err(self.syntax_error("这里需要数字或左括号")),
            None => Err(self.syntax_error("表达式不完整")),
        }
    }

    fn number(&mut self) -> Result<f64, FcmdError> {
        let start = self.position;
        let mut digits = 0;

        while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            self.position += 1;
            digits += 1;
        }
        if self.peek() == Some(b'.') {
            self.position += 1;
            while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                self.position += 1;
                digits += 1;
            }
        }
        if digits == 0 {
            return Err(self.syntax_error("小数点前后至少要有一位数字"));
        }

        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.position += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.position += 1;
            }
            let exponent_start = self.position;
            while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                self.position += 1;
            }
            if self.position == exponent_start {
                return Err(self.syntax_error("科学计数法缺少指数"));
            }
        }

        let raw = std::str::from_utf8(&self.input[start..self.position])
            .map_err(|_| self.syntax_error("数字不是有效的 UTF-8"))?;
        let value = raw
            .parse::<f64>()
            .map_err(|_| self.syntax_error("数字格式不正确"))?;
        ensure_finite(value, "数字字面量")
    }

    fn skip_whitespace(&mut self) {
        while self.peek().is_some_and(|byte| byte.is_ascii_whitespace()) {
            self.position += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.input.get(self.position).copied()
    }

    fn starts_with(&self, needle: &[u8]) -> bool {
        self.input[self.position..].starts_with(needle)
    }

    fn consume(&mut self, byte: u8) -> bool {
        if self.peek() == Some(byte) {
            self.position += 1;
            true
        } else {
            false
        }
    }

    fn syntax_error(&self, message: &str) -> FcmdError {
        FcmdError::data(format!(
            "表达式语法错误：{message}（位置 {}）",
            self.position + 1
        ))
    }
}

fn divide(left: f64, right: f64) -> Result<f64, FcmdError> {
    if right == 0.0 {
        return Err(FcmdError::data("除数不能为 0"));
    }
    ensure_finite(left / right, "除法结果")
}

fn floor_divide(left: f64, right: f64) -> Result<f64, FcmdError> {
    if right == 0.0 {
        return Err(FcmdError::data("除数不能为 0"));
    }
    ensure_finite((left / right).floor(), "整除结果")
}

fn modulo(left: f64, right: f64) -> Result<f64, FcmdError> {
    if right == 0.0 {
        return Err(FcmdError::data("除数不能为 0"));
    }
    let quotient = (left / right).floor();
    ensure_finite(left - quotient * right, "取模结果")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(left: f64, right: f64) {
        assert!(
            (left - right).abs() < 1e-9,
            "{left} 与 {right} 的差超过容差"
        );
    }

    #[test]
    fn eval_arithmetic_and_parentheses() {
        close(eval_expr("1 + 2 * 3").unwrap(), 7.0);
        close(eval_expr("(1 + 2) * 3").unwrap(), 9.0);
        close(eval_expr("-5 + 3").unwrap(), -2.0);
        close(eval_expr("10 / 4").unwrap(), 2.5);
        close(eval_expr("1e3 + .5").unwrap(), 1000.5);
    }

    #[test]
    fn power_is_right_associative_and_binds_tighter_than_unary_minus() {
        close(eval_expr("2 ** 10").unwrap(), 1024.0);
        close(eval_expr("2 ** 3 ** 2").unwrap(), 512.0);
        close(eval_expr("-2 ** 2").unwrap(), -4.0);
        close(eval_expr("2 ** -1").unwrap(), 0.5);
        close(eval_expr("4 ** 0.5").unwrap(), 2.0);
    }

    #[test]
    fn floor_division_and_modulo_follow_python() {
        close(eval_expr("10 // 4").unwrap(), 2.0);
        close(eval_expr("-10 // 4").unwrap(), -3.0);
        close(eval_expr("10 % -4").unwrap(), -2.0);
        close(eval_expr("-10 % 4").unwrap(), 2.0);
    }

    #[test]
    fn eval_rejects_syntax_and_division_by_zero() {
        for expr in ["1 +", "__import__('os')", "2(3)", "1..2", "1e", ""] {
            assert!(eval_expr(expr).is_err(), "{expr:?} 不该被接受");
        }
        assert!(eval_expr("1 / 0").is_err());
        assert!(eval_expr("1 // 0").is_err());
        assert!(eval_expr("1 % 0").is_err());
        assert!(eval_expr("0 ** -1").is_err());
    }

    #[test]
    fn sqrt_matches_old_vectors() {
        close(sqrt_value(16.0).unwrap(), 4.0);
        close(sqrt_value(0.0).unwrap(), 0.0);
        assert!(sqrt_value(-1.0).is_err());
        assert!(sqrt_value(f64::NAN).is_err());
    }

    #[test]
    fn power_matches_old_vectors() {
        close(power(2.0, 10.0).unwrap(), 1024.0);
        close(power(4.0, 0.5).unwrap(), 2.0);
        close(power(2.0, -1.0).unwrap(), 0.5);
        assert!(power(0.0, -1.0).is_err());
    }

    #[test]
    fn factorial_limits_and_values() {
        assert_eq!(factorial_value(0).unwrap(), 1);
        assert_eq!(factorial_value(5).unwrap(), 120);
        assert_eq!(factorial_value(20).unwrap(), 2_432_902_008_176_640_000);
        assert!(factorial_value(21).is_err());
        assert!(parse_factorial_input("-1").is_err());
        assert!(parse_factorial_input("3.5").is_err());
        assert!(parse_factorial_input("+5").is_ok());
    }

    #[test]
    fn eval_text_formatting_keeps_integers_clean() {
        assert_eq!(format_eval(7.0), "7");
        assert_eq!(format_eval(2.5), "2.5");
        assert_eq!(format_float(4.0), "4.0");
    }
}
