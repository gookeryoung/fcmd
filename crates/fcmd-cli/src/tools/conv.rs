//! `fcmd conv`：长度、重量、温度与数据大小换算。
//!
//! 换算表与旧版 `convtool` 对齐；长度 / 重量单位区分大小写，温度与数据大小单位
//! 不区分大小写。温度低于绝对零度按数据错误拒绝。

use clap::{Args, ValueEnum};
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde_json::json;

pub const NAME: &str = "conv";

const LENGTH_UNITS: &[(&str, f64)] = &[
    ("m", 1.0),
    ("km", 1000.0),
    ("cm", 0.01),
    ("mm", 0.001),
    ("mile", 1609.344),
    ("ft", 0.3048),
    ("in", 0.0254),
    ("yd", 0.9144),
];

const WEIGHT_UNITS: &[(&str, f64)] = &[
    ("g", 1.0),
    ("kg", 1000.0),
    ("mg", 0.001),
    ("t", 1_000_000.0),
    ("lb", 453.59237),
    ("oz", 28.349523125),
];

const TEMPERATURE_UNITS: &[&str] = &["C", "F", "K"];
const DATASIZE_UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB", "PB"];

#[derive(Debug, Args)]
pub struct ConvArgs {
    #[command(subcommand)]
    pub command: ConvCommand,
}

#[derive(Debug, Subcommand)]
pub enum ConvCommand {
    /// 长度换算
    Length(ConvertArgs),
    /// 重量换算
    Weight(ConvertArgs),
    /// 温度换算（C / F / K）
    Temp(ConvertArgs),
    /// 数据大小换算（B / KB / MB / GB / TB / PB）
    Datasize(DataSizeArgs),
}

use clap::Subcommand;

#[derive(Debug, Args)]
pub struct ConvertArgs {
    /// 待换算的数值
    #[arg(value_name = "VALUE", allow_hyphen_values = true)]
    pub value: f64,
    /// 源单位
    #[arg(value_name = "FROM")]
    pub from: String,
    /// 目标单位
    #[arg(value_name = "TO")]
    pub to: String,
}

#[derive(Debug, Args)]
pub struct DataSizeArgs {
    #[command(flatten)]
    pub convert: ConvertArgs,
    /// 进制基础：binary=1024，decimal=1000
    #[arg(long, value_enum, default_value = "binary")]
    pub base: Base,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Base {
    Binary,
    Decimal,
}

impl Base {
    fn as_str(self) -> &'static str {
        match self {
            Self::Binary => "binary",
            Self::Decimal => "decimal",
        }
    }

    fn factor(self) -> f64 {
        match self {
            Self::Binary => 1024.0,
            Self::Decimal => 1000.0,
        }
    }
}

pub fn run(ctx: &Ctx, args: &ConvArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);

    match &args.command {
        ConvCommand::Length(convert) => {
            let result = convert_length(convert.value, &convert.from, &convert.to)?;
            emit(
                &printer,
                json!({
                    "action": "length",
                    "value": convert.value,
                    "from": convert.from,
                    "to": convert.to,
                    "result": result,
                }),
                result,
            );
        }
        ConvCommand::Weight(convert) => {
            let result = convert_weight(convert.value, &convert.from, &convert.to)?;
            emit(
                &printer,
                json!({
                    "action": "weight",
                    "value": convert.value,
                    "from": convert.from,
                    "to": convert.to,
                    "result": result,
                }),
                result,
            );
        }
        ConvCommand::Temp(convert) => {
            let result = convert_temperature(convert.value, &convert.from, &convert.to)?;
            emit(
                &printer,
                json!({
                    "action": "temp",
                    "value": convert.value,
                    "from": convert.from,
                    "to": convert.to,
                    "result": result,
                }),
                result,
            );
        }
        ConvCommand::Datasize(data) => {
            let result = convert_datasize(
                data.convert.value,
                &data.convert.from,
                &data.convert.to,
                data.base,
            )?;
            emit(
                &printer,
                json!({
                    "action": "datasize",
                    "value": data.convert.value,
                    "from": data.convert.from,
                    "to": data.convert.to,
                    "base": data.base.as_str(),
                    "result": result,
                }),
                result,
            );
        }
    }

    Ok(())
}

fn emit(printer: &Printer, data: serde_json::Value, result: f64) {
    if printer.is_json() {
        printer.data(&data);
    } else {
        printer.line(format_float(result));
    }
}

fn convert_length(value: f64, from: &str, to: &str) -> Result<f64, FcmdError> {
    convert_by_table(value, from, to, LENGTH_UNITS, "长度")
}

fn convert_weight(value: f64, from: &str, to: &str) -> Result<f64, FcmdError> {
    convert_by_table(value, from, to, WEIGHT_UNITS, "重量")
}

fn convert_by_table(
    value: f64,
    from: &str,
    to: &str,
    table: &[(&str, f64)],
    label: &str,
) -> Result<f64, FcmdError> {
    ensure_finite(value, "输入值")?;
    let from_factor = factor_of(table, from, label)?;
    let to_factor = factor_of(table, to, label)?;
    let result = value * from_factor / to_factor;
    ensure_finite(result, "换算结果")?;
    Ok(result)
}

fn factor_of(table: &[(&str, f64)], unit: &str, label: &str) -> Result<f64, FcmdError> {
    table
        .iter()
        .find(|(name, _)| *name == unit)
        .map(|(_, factor)| *factor)
        .ok_or_else(|| {
            let supported = table
                .iter()
                .map(|(name, _)| *name)
                .collect::<Vec<_>>()
                .join(", ");
            FcmdError::data(format!("不支持的{label}单位: {unit}，支持: {supported}"))
        })
}

fn convert_temperature(value: f64, from: &str, to: &str) -> Result<f64, FcmdError> {
    ensure_finite(value, "输入值")?;
    let from = from.to_ascii_uppercase();
    let to = to.to_ascii_uppercase();
    if !TEMPERATURE_UNITS.contains(&from.as_str()) {
        return Err(FcmdError::data(format!(
            "不支持的温度单位: {from}，支持: C, F, K"
        )));
    }
    if !TEMPERATURE_UNITS.contains(&to.as_str()) {
        return Err(FcmdError::data(format!(
            "不支持的温度单位: {to}，支持: C, F, K"
        )));
    }

    if from == to {
        return Ok(value);
    }

    let celsius = match from.as_str() {
        "C" => value,
        "F" => (value - 32.0) * 5.0 / 9.0,
        "K" => value - 273.15,
        _ => unreachable!("温度单位已校验"),
    };

    // 浮点换算在绝对零度附近会有 1e-13 量级误差，留一点容差避免误杀 -459.67°F。
    if celsius < -273.15 - 1e-9 {
        return Err(FcmdError::data(format!(
            "温度低于绝对零度（-273.15°C）: {value}{from}"
        )));
    }

    let result = match to.as_str() {
        "C" => celsius,
        "F" => celsius * 9.0 / 5.0 + 32.0,
        "K" => celsius + 273.15,
        _ => unreachable!("温度单位已校验"),
    };
    ensure_finite(result, "换算结果")?;
    Ok(result)
}

fn convert_datasize(value: f64, from: &str, to: &str, base: Base) -> Result<f64, FcmdError> {
    ensure_finite(value, "输入值")?;
    let from = from.to_ascii_uppercase();
    let to = to.to_ascii_uppercase();
    let from_index = datasize_index(&from)?;
    let to_index = datasize_index(&to)?;
    let factor = base.factor();
    let result = value * factor.powi(from_index) / factor.powi(to_index);
    ensure_finite(result, "换算结果")?;
    Ok(result)
}

fn datasize_index(unit: &str) -> Result<i32, FcmdError> {
    DATASIZE_UNITS
        .iter()
        .position(|name| *name == unit)
        .map(|index| index as i32)
        .ok_or_else(|| {
            FcmdError::data(format!(
                "不支持的数据大小单位: {unit}，支持: {}",
                DATASIZE_UNITS.join(", ")
            ))
        })
}

fn ensure_finite(value: f64, label: &str) -> Result<(), FcmdError> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(FcmdError::data(format!("{label}不是有限数值")))
    }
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

    fn close(left: f64, right: f64) {
        assert!(
            (left - right).abs() < 1e-9,
            "{left} 与 {right} 的差超过容差"
        );
    }

    #[test]
    fn length_matches_old_vectors() {
        close(convert_length(1.0, "m", "ft").unwrap(), 3.280839895013123);
        close(
            convert_length(1.0, "km", "mile").unwrap(),
            0.621_371_192_237_334,
        );
        assert_eq!(convert_length(5.0, "m", "m").unwrap(), 5.0);
        assert_eq!(convert_length(1.0, "cm", "mm").unwrap(), 10.0);
        close(convert_length(1.0, "in", "cm").unwrap(), 2.54);
        close(convert_length(1.0, "yd", "m").unwrap(), 0.9144);
    }

    #[test]
    fn weight_matches_old_vectors() {
        close(convert_weight(1.0, "kg", "lb").unwrap(), 2.2046226218487757);
        assert_eq!(convert_weight(5.0, "g", "g").unwrap(), 5.0);
        assert_eq!(convert_weight(1.0, "kg", "g").unwrap(), 1000.0);
        close(convert_weight(1.0, "oz", "g").unwrap(), 28.349523125);
        assert_eq!(convert_weight(1.0, "t", "kg").unwrap(), 1000.0);
        close(convert_weight(1.0, "lb", "oz").unwrap(), 16.0);
    }

    #[test]
    fn unknown_units_are_data_errors() {
        assert!(convert_length(1.0, "nope", "m").is_err());
        assert!(convert_length(1.0, "m", "nope").is_err());
        assert!(convert_weight(1.0, "nope", "g").is_err());
        assert!(convert_temperature(0.0, "X", "C").is_err());
        assert!(convert_datasize(1.0, "XB", "B", Base::Binary).is_err());
    }

    #[test]
    fn temperature_matches_old_vectors() {
        assert_eq!(convert_temperature(100.0, "C", "F").unwrap(), 212.0);
        assert_eq!(convert_temperature(32.0, "F", "C").unwrap(), 0.0);
        close(convert_temperature(0.0, "C", "K").unwrap(), 273.15);
        close(convert_temperature(273.15, "K", "C").unwrap(), 0.0);
        close(convert_temperature(32.0, "F", "K").unwrap(), 273.15);
        close(convert_temperature(273.15, "K", "F").unwrap(), 32.0);
        assert_eq!(convert_temperature(25.0, "C", "C").unwrap(), 25.0);
        assert_eq!(convert_temperature(100.0, "c", "f").unwrap(), 212.0);
        assert_eq!(convert_temperature(100.0, "C", "f").unwrap(), 212.0);
    }

    #[test]
    fn temperature_rejects_below_absolute_zero() {
        assert!(convert_temperature(-300.0, "C", "F").is_err());
        assert!(convert_temperature(-500.0, "F", "C").is_err());
        assert!(convert_temperature(-1.0, "K", "C").is_err());
    }

    #[test]
    fn datasize_supports_binary_and_decimal() {
        assert_eq!(
            convert_datasize(1.0, "GB", "MB", Base::Binary).unwrap(),
            1024.0
        );
        assert_eq!(
            convert_datasize(1.0, "GB", "MB", Base::Decimal).unwrap(),
            1000.0
        );
        assert_eq!(convert_datasize(5.0, "B", "B", Base::Binary).unwrap(), 5.0);
        assert_eq!(
            convert_datasize(1.0, "tb", "gb", Base::Binary).unwrap(),
            1024.0
        );
    }

    #[test]
    fn non_finite_values_are_rejected() {
        assert!(convert_length(f64::INFINITY, "m", "ft").is_err());
        assert!(convert_length(f64::NAN, "m", "ft").is_err());
    }
}
