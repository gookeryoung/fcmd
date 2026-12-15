//! `fcmd stat`：从文本数据计算均值、中位数、百分位、样本方差与标准差。
//!
//! 输入格式与旧版 `stattool` 一致：每行一个数字，空行与 `#` 注释行忽略。
//! 支持文件、`-` 和管道；百分位采用线性插值（与 numpy 默认 `linear` 一致）。

use std::io::{self, IsTerminal, Read};
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde_json::json;

pub const NAME: &str = "stat";

#[derive(Debug, Args)]
pub struct StatArgs {
    #[command(subcommand)]
    pub command: StatCommand,
}

#[derive(Debug, Subcommand)]
pub enum StatCommand {
    /// 算术平均值
    Mean(StatInput),
    /// 中位数
    Median(StatInput),
    /// 线性插值百分位数（0–100）
    Percentile(PercentileArgs),
    /// 样本标准差
    Stddev(StatInput),
    /// 样本方差
    Variance(StatInput),
    /// 完整统计摘要
    Summarize(StatInput),
}

#[derive(Debug, Args)]
pub struct StatInput {
    /// 数据文件路径；`-` 表示标准输入
    #[arg(value_name = "FILE")]
    pub file: Option<PathBuf>,

    /// 从标准输入读取（没有 FILE 且管道有输入时自动启用）
    #[arg(long, conflicts_with = "file")]
    pub stdin: bool,
}

#[derive(Debug, Args)]
pub struct PercentileArgs {
    #[command(flatten)]
    pub input: StatInput,

    /// 百分位数（0–100）
    #[arg(long, default_value_t = 50.0)]
    pub p: f64,
}

#[derive(Debug)]
struct Summary {
    count: usize,
    sum: f64,
    mean: f64,
    median: f64,
    min: f64,
    max: f64,
    stddev: f64,
    variance: f64,
}

pub fn run(ctx: &Ctx, args: &StatArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);

    match &args.command {
        StatCommand::Mean(input) => {
            let numbers = load_numbers(input)?;
            let value = mean(&numbers)?;
            emit_value(&printer, "mean", numbers.len(), value)
        }
        StatCommand::Median(input) => {
            let numbers = load_numbers(input)?;
            let value = median(&numbers)?;
            emit_value(&printer, "median", numbers.len(), value)
        }
        StatCommand::Percentile(args) => {
            let numbers = load_numbers(&args.input)?;
            let value = percentile(&numbers, args.p)?;
            if printer.is_json() {
                printer.data(&json!({
                    "action": "percentile",
                    "p": args.p,
                    "count": numbers.len(),
                    "result": value,
                }));
            } else {
                printer.line(format_float(value));
            }
            Ok(())
        }
        StatCommand::Stddev(input) => {
            let numbers = load_numbers(input)?;
            let value = stddev(&numbers)?;
            emit_value(&printer, "stddev", numbers.len(), value)
        }
        StatCommand::Variance(input) => {
            let numbers = load_numbers(input)?;
            let value = variance(&numbers)?;
            emit_value(&printer, "variance", numbers.len(), value)
        }
        StatCommand::Summarize(input) => {
            let numbers = load_numbers(input)?;
            let summary = summarize(&numbers)?;
            if printer.is_json() {
                printer.data(&json!({
                    "action": "summarize",
                    "count": summary.count,
                    "sum": summary.sum,
                    "mean": summary.mean,
                    "median": summary.median,
                    "min": summary.min,
                    "max": summary.max,
                    "stddev": summary.stddev,
                    "variance": summary.variance,
                }));
            } else {
                printer.line(format!("count: {}", summary.count));
                printer.line(format!("sum: {:.4}", summary.sum));
                printer.line(format!("mean: {:.4}", summary.mean));
                printer.line(format!("median: {:.4}", summary.median));
                printer.line(format!("min: {:.4}", summary.min));
                printer.line(format!("max: {:.4}", summary.max));
                printer.line(format!("stddev: {:.4}", summary.stddev));
                printer.line(format!("variance: {:.4}", summary.variance));
            }
            Ok(())
        }
    }
}

fn emit_value(printer: &Printer, action: &str, count: usize, value: f64) -> ToolResult {
    if printer.is_json() {
        printer.data(&json!({
            "action": action,
            "count": count,
            "result": value,
        }));
    } else {
        printer.line(format_float(value));
    }
    Ok(())
}

fn load_numbers(input: &StatInput) -> Result<Vec<f64>, FcmdError> {
    let text = read_text(input)?;
    parse_numbers(&text)
}

fn read_text(input: &StatInput) -> Result<String, FcmdError> {
    if let Some(path) = &input.file
        && path != Path::new("-")
    {
        return std::fs::read_to_string(path)
            .map_err(|err| FcmdError::failure(format!("无法读取 {}：{err}", path.display())));
    }

    let use_stdin = input.stdin
        || input.file.as_deref() == Some(Path::new("-"))
        || input.file.is_none() && !io::stdin().is_terminal();

    if !use_stdin {
        return Err(FcmdError::data(
            "没有输入：传入一个 FILE，或用 `-` / 管道喂数据",
        ));
    }

    let mut text = String::new();
    io::stdin()
        .lock()
        .read_to_string(&mut text)
        .map_err(|err| FcmdError::failure(format!("读取标准输入失败：{err}")))?;
    Ok(text)
}

fn parse_numbers(text: &str) -> Result<Vec<f64>, FcmdError> {
    let mut numbers = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let value: f64 = line
            .parse()
            .map_err(|_| FcmdError::data(format!("第 {} 行无法解析为数字: {line:?}", index + 1)))?;
        if !value.is_finite() {
            return Err(FcmdError::data(format!(
                "第 {} 行的数字不是有限值: {line:?}",
                index + 1
            )));
        }
        numbers.push(value);
    }
    if numbers.is_empty() {
        return Err(FcmdError::data("数据为空：至少需要一个数字"));
    }
    Ok(numbers)
}

fn mean(numbers: &[f64]) -> Result<f64, FcmdError> {
    if numbers.is_empty() {
        return Err(FcmdError::data("数据列表为空，无法计算平均值"));
    }
    Ok(numbers.iter().sum::<f64>() / numbers.len() as f64)
}

fn median(numbers: &[f64]) -> Result<f64, FcmdError> {
    if numbers.is_empty() {
        return Err(FcmdError::data("数据列表为空，无法计算中位数"));
    }
    let mut ordered = numbers.to_vec();
    ordered.sort_by(f64::total_cmp);
    let middle = ordered.len() / 2;
    if ordered.len().is_multiple_of(2) {
        Ok((ordered[middle - 1] + ordered[middle]) / 2.0)
    } else {
        Ok(ordered[middle])
    }
}

fn percentile(numbers: &[f64], percent: f64) -> Result<f64, FcmdError> {
    if numbers.is_empty() {
        return Err(FcmdError::data("数据列表为空，无法计算百分位数"));
    }
    if !(0.0..=100.0).contains(&percent) {
        return Err(FcmdError::data(format!(
            "百分位数必须在 0 到 100 之间，当前: {percent}"
        )));
    }
    let mut ordered = numbers.to_vec();
    ordered.sort_by(f64::total_cmp);
    let position = (ordered.len() - 1) as f64 * percent / 100.0;
    let lower = position.floor() as usize;
    let upper = position.ceil() as usize;
    if lower == upper {
        return Ok(ordered[lower]);
    }
    let weight = position - lower as f64;
    Ok(ordered[lower] * (1.0 - weight) + ordered[upper] * weight)
}

fn variance(numbers: &[f64]) -> Result<f64, FcmdError> {
    if numbers.len() < 2 {
        return Err(FcmdError::data("样本方差需要至少 2 个数据点"));
    }
    let average = mean(numbers)?;
    let squared = numbers
        .iter()
        .map(|value| (value - average).powi(2))
        .sum::<f64>();
    Ok(squared / (numbers.len() - 1) as f64)
}

fn stddev(numbers: &[f64]) -> Result<f64, FcmdError> {
    if numbers.len() < 2 {
        return Err(FcmdError::data("样本标准差需要至少 2 个数据点"));
    }
    Ok(variance(numbers)?.sqrt())
}

fn summarize(numbers: &[f64]) -> Result<Summary, FcmdError> {
    if numbers.is_empty() {
        return Err(FcmdError::data("数据列表为空，无法生成统计摘要"));
    }
    let mut ordered = numbers.to_vec();
    ordered.sort_by(f64::total_cmp);
    let average = mean(numbers)?;
    let (deviation, spread) = if numbers.len() >= 2 {
        let var = variance(numbers)?;
        (var.sqrt(), var)
    } else {
        (0.0, 0.0)
    };
    Ok(Summary {
        count: numbers.len(),
        sum: numbers.iter().sum(),
        mean: average,
        median: median(&ordered)?,
        min: ordered[0],
        max: ordered[ordered.len() - 1],
        stddev: deviation,
        variance: spread,
    })
}

fn format_float(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{value:.1}")
    } else {
        format!("{value}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parser_skips_blank_and_comment_lines() {
        let numbers = parse_numbers("# 注释\n1\n\n2.5\r\n").unwrap();
        assert_eq!(numbers, vec![1.0, 2.5]);
    }

    #[test]
    fn parser_reports_line_number() {
        let err = parse_numbers("1\nnope\n").unwrap_err();
        assert_eq!(err.kind(), "data");
        assert!(err.to_string().contains("第 2 行"));
    }

    #[test]
    fn mean_median_and_percentile() {
        let numbers = vec![1.0, 2.0, 3.0, 4.0];
        assert_eq!(mean(&numbers).unwrap(), 2.5);
        assert_eq!(median(&numbers).unwrap(), 2.5);
        assert_eq!(percentile(&numbers, 50.0).unwrap(), 2.5);
        assert_eq!(percentile(&numbers, 0.0).unwrap(), 1.0);
        assert_eq!(percentile(&numbers, 100.0).unwrap(), 4.0);
    }

    #[test]
    fn sample_variance_uses_n_minus_one() {
        let numbers = vec![1.0, 2.0, 3.0];
        assert!((variance(&numbers).unwrap() - 1.0).abs() < 1e-12);
        assert!((stddev(&numbers).unwrap() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn single_value_summary_is_zero_spread() {
        let summary = summarize(&[42.0]).unwrap();
        assert_eq!(summary.count, 1);
        assert_eq!(summary.stddev, 0.0);
        assert_eq!(summary.variance, 0.0);
    }

    #[test]
    fn percentile_rejects_out_of_range() {
        let err = percentile(&[1.0], 101.0).unwrap_err();
        assert_eq!(err.kind(), "data");
    }
}
