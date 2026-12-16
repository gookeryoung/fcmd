//! `fcmd color`：HEX / RGB / HSL 颜色换算。
//!
//! 纯公式实现，不依赖旧版的可选 `coloraide`；HEX 接受带或不带 `#` 的 6 位写法，
//! RGB 与 HSL 分量越界或非有限数按数据错误拒绝。

use clap::{Args, Subcommand};
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde_json::json;

pub const NAME: &str = "color";

#[derive(Debug, Args)]
pub struct ColorArgs {
    #[command(subcommand)]
    pub command: ColorCommand,
}

#[derive(Debug, Subcommand)]
pub enum ColorCommand {
    /// HEX 转 RGB
    #[command(name = "hex2rgb")]
    Hex2Rgb {
        /// 十六进制颜色（#RRGGBB 或 RRGGBB）
        hex: String,
    },
    /// RGB 转 HEX
    #[command(name = "rgb2hex")]
    Rgb2Hex {
        /// 红色分量（0-255）
        #[arg(allow_hyphen_values = true)]
        r: i64,
        /// 绿色分量（0-255）
        #[arg(allow_hyphen_values = true)]
        g: i64,
        /// 蓝色分量（0-255）
        #[arg(allow_hyphen_values = true)]
        b: i64,
    },
    /// RGB 转 HSL
    #[command(name = "rgb2hsl")]
    Rgb2Hsl {
        /// 红色分量（0-255）
        #[arg(allow_hyphen_values = true)]
        r: i64,
        /// 绿色分量（0-255）
        #[arg(allow_hyphen_values = true)]
        g: i64,
        /// 蓝色分量（0-255）
        #[arg(allow_hyphen_values = true)]
        b: i64,
    },
    /// HSL 转 RGB
    #[command(name = "hsl2rgb")]
    Hsl2Rgb {
        /// 色相（0-360）
        #[arg(allow_hyphen_values = true)]
        h: f64,
        /// 饱和度（0-100）
        #[arg(allow_hyphen_values = true)]
        s: f64,
        /// 亮度（0-100）
        #[arg(allow_hyphen_values = true)]
        l: f64,
    },
}

pub fn run(ctx: &Ctx, args: &ColorArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);

    match &args.command {
        ColorCommand::Hex2Rgb { hex } => {
            let (r, g, b) = parse_hex(hex)?;
            if printer.is_json() {
                printer.data(&json!({
                    "action": "hex2rgb",
                    "hex": format!("#{r:02x}{g:02x}{b:02x}"),
                    "r": r,
                    "g": g,
                    "b": b,
                }));
            } else {
                printer.line(format!("{r} {g} {b}"));
            }
        }
        ColorCommand::Rgb2Hex { r, g, b } => {
            let (r, g, b) = (
                validate_rgb_component("r", *r)?,
                validate_rgb_component("g", *g)?,
                validate_rgb_component("b", *b)?,
            );
            let hex = format!("#{r:02x}{g:02x}{b:02x}");
            if printer.is_json() {
                printer.data(&json!({
                    "action": "rgb2hex",
                    "r": r,
                    "g": g,
                    "b": b,
                    "hex": hex,
                }));
            } else {
                printer.line(hex);
            }
        }
        ColorCommand::Rgb2Hsl { r, g, b } => {
            let (r, g, b) = (
                validate_rgb_component("r", *r)?,
                validate_rgb_component("g", *g)?,
                validate_rgb_component("b", *b)?,
            );
            let (h, s, l) = rgb_to_hsl(r, g, b);
            if printer.is_json() {
                printer.data(&json!({
                    "action": "rgb2hsl",
                    "r": r,
                    "g": g,
                    "b": b,
                    "h": h,
                    "s": s,
                    "l": l,
                }));
            } else {
                printer.line(format!("{} {} {}", fmt_num(h), fmt_num(s), fmt_num(l)));
            }
        }
        ColorCommand::Hsl2Rgb { h, s, l } => {
            let (h, s, l) = validate_hsl(*h, *s, *l)?;
            let (r, g, b) = hsl_to_rgb(h, s, l);
            if printer.is_json() {
                printer.data(&json!({
                    "action": "hsl2rgb",
                    "h": h,
                    "s": s,
                    "l": l,
                    "r": r,
                    "g": g,
                    "b": b,
                }));
            } else {
                printer.line(format!("{r} {g} {b}"));
            }
        }
    }

    Ok(())
}

fn invalid_hex(input: &str) -> FcmdError {
    FcmdError::data(format!(
        "HEX 颜色须为 6 位十六进制（#RRGGBB 或 RRGGBB），收到：{input:?}"
    ))
    .with_code("color.invalid-hex")
    .with_hint("使用 #RRGGBB 或 RRGGBB 形式，例如 #1a2b3c")
}

fn parse_hex(input: &str) -> Result<(u8, u8, u8), FcmdError> {
    let trimmed = input.trim();
    let digits = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(invalid_hex(input));
    }
    let r = u8::from_str_radix(&digits[0..2], 16).map_err(|_| invalid_hex(input))?;
    let g = u8::from_str_radix(&digits[2..4], 16).map_err(|_| invalid_hex(input))?;
    let b = u8::from_str_radix(&digits[4..6], 16).map_err(|_| invalid_hex(input))?;
    Ok((r, g, b))
}

fn invalid_component(message: String) -> FcmdError {
    FcmdError::data(message)
        .with_code("color.invalid-component")
        .with_hint("RGB 分量须为 0-255 的整数；HSL 的 h 为 0-360、s/l 为 0-100")
}

fn validate_rgb_component(name: &str, value: i64) -> Result<u8, FcmdError> {
    if (0..=255).contains(&value) {
        Ok(value as u8)
    } else {
        Err(invalid_component(format!(
            "{name} 分量须在 0-255 内，当前：{value}"
        )))
    }
}

fn validate_hsl(h: f64, s: f64, l: f64) -> Result<(f64, f64, f64), FcmdError> {
    for (name, value) in [("h", h), ("s", s), ("l", l)] {
        if !value.is_finite() {
            return Err(invalid_component(format!(
                "{name} 分量必须是有限数，当前：{value}"
            )));
        }
    }
    if !(0.0..=360.0).contains(&h) {
        return Err(invalid_component(format!("h 须在 0-360 范围内，当前：{h}")));
    }
    if !(0.0..=100.0).contains(&s) {
        return Err(invalid_component(format!("s 须在 0-100 范围内，当前：{s}")));
    }
    if !(0.0..=100.0).contains(&l) {
        return Err(invalid_component(format!("l 须在 0-100 范围内，当前：{l}")));
    }
    Ok((h, s, l))
}

/// RGB（0-255）转 HSL（h: 0-360，s/l: 0-100），四舍五入到两位小数；灰阶色相归零。
fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (f64, f64, f64) {
    let r = f64::from(r) / 255.0;
    let g = f64::from(g) / 255.0;
    let b = f64::from(b) / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let light = (max + min) / 2.0;
    let delta = max - min;
    if delta == 0.0 {
        return (0.0, 0.0, round2(light * 100.0));
    }
    let sat = if light > 0.5 {
        delta / (2.0 - max - min)
    } else {
        delta / (max + min)
    };
    let hue = if max == r {
        60.0 * ((g - b) / delta).rem_euclid(6.0)
    } else if max == g {
        60.0 * (((b - r) / delta) + 2.0)
    } else {
        60.0 * (((r - g) / delta) + 4.0)
    };
    let mut hue = round2(hue.rem_euclid(360.0));
    if hue >= 360.0 {
        hue = 0.0;
    }
    (hue, round2(sat * 100.0), round2(light * 100.0))
}

/// HSL 转 RGB（0-255），分量四舍五入到整数。
fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (u8, u8, u8) {
    let h = if h >= 360.0 { 0.0 } else { h };
    let s = s / 100.0;
    let l = l / 100.0;
    let chroma = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h / 60.0;
    let x = chroma * (1.0 - ((hp % 2.0) - 1.0).abs());
    let (r1, g1, b1) = match hp as i32 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let m = l - chroma / 2.0;
    let quantize = |value: f64| ((value + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    (quantize(r1), quantize(g1), quantize(b1))
}

fn round2(value: f64) -> f64 {
    let rounded = (value * 100.0).round() / 100.0;
    if rounded == 0.0 { 0.0 } else { rounded }
}

fn fmt_num(value: f64) -> String {
    format!("{value}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_with_or_without_hash_and_normalizes_case() {
        assert_eq!(parse_hex("#1A2B3c").expect("合法 hex"), (0x1a, 0x2b, 0x3c));
        assert_eq!(parse_hex("ffffff").expect("合法 hex"), (255, 255, 255));
        assert_eq!(parse_hex("  #000000  ").expect("允许首尾空白"), (0, 0, 0));
    }

    #[test]
    fn rejects_invalid_hex() {
        for bad in ["", "#fff", "#gggggg", "1234567", "#12345z"] {
            let err = parse_hex(bad).expect_err("非法 hex 应失败");
            assert_eq!(err.exit_code().as_i32(), 4, "{bad}");
            assert_eq!(err.code(), Some("color.invalid-hex"), "{bad}");
        }
    }

    #[test]
    fn validates_component_ranges() {
        assert_eq!(validate_rgb_component("r", 255).expect("上限"), 255);
        for bad in [-1, 256, 1000] {
            let err = validate_rgb_component("r", bad).expect_err("越界");
            assert_eq!(err.exit_code().as_i32(), 4);
            assert_eq!(err.code(), Some("color.invalid-component"));
        }
        assert!(validate_hsl(360.0, 100.0, 100.0).is_ok());
        assert!(validate_hsl(0.0, 0.0, 0.0).is_ok());
        for (h, s, l) in [
            (-1.0, 50.0, 50.0),
            (361.0, 50.0, 50.0),
            (0.0, 101.0, 50.0),
            (0.0, 50.0, -1.0),
            (f64::NAN, 50.0, 50.0),
            (0.0, f64::INFINITY, 50.0),
        ] {
            let err = validate_hsl(h, s, l).expect_err("非法分量");
            assert_eq!(err.exit_code().as_i32(), 4);
        }
    }

    #[test]
    fn converts_known_color_vectors() {
        assert_eq!(rgb_to_hsl(255, 0, 0), (0.0, 100.0, 50.0));
        assert_eq!(rgb_to_hsl(0, 255, 0), (120.0, 100.0, 50.0));
        assert_eq!(rgb_to_hsl(0, 0, 255), (240.0, 100.0, 50.0));
        assert_eq!(rgb_to_hsl(255, 255, 255), (0.0, 0.0, 100.0));
        assert_eq!(rgb_to_hsl(128, 128, 128), (0.0, 0.0, 50.2));
        assert_eq!(hsl_to_rgb(0.0, 100.0, 50.0), (255, 0, 0));
        assert_eq!(hsl_to_rgb(120.0, 100.0, 50.0), (0, 255, 0));
        assert_eq!(hsl_to_rgb(240.0, 100.0, 50.0), (0, 0, 255));
        assert_eq!(hsl_to_rgb(360.0, 100.0, 50.0), (255, 0, 0));
        assert_eq!(hsl_to_rgb(0.0, 0.0, 100.0), (255, 255, 255));
        assert_eq!(hsl_to_rgb(0.0, 0.0, 0.0), (0, 0, 0));
    }

    #[test]
    fn rounds_hsl_components_to_two_decimals() {
        let (h, s, l) = rgb_to_hsl(12, 34, 56);
        assert_eq!((h, s, l), (210.0, 64.71, 13.33));
        // 四舍五入后的色相若到 360，应折回 0。
        assert_eq!(round2(-0.001), 0.0);
        assert_eq!(fmt_num(210.0), "210");
        assert_eq!(fmt_num(64.71), "64.71");
    }
}
