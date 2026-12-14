//! ANSI 样式：SGR 拼装只在这里做，各工具不直接写转义序列。
//!
//! 只支持基础 16 色与 bold / dim：颜色跟随终端主题（深色与浅色都可读），
//! 也比 256 色 / truecolor 在 SSH、CI、录屏里更稳定。
//!
//! 「能不能上色」由 [`crate::Ctx`] 决定；这里只负责「按给定开关渲染」。
//! 真正写终端时还会经过 `anstream`，在 Windows 旧控制台上做 ANSI → Win32 转换。

/// 一段文本的显示样式。字段私有，通过构造方法组合。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Style {
    fg: Option<u8>,
    bold: bool,
    dim: bool,
}

impl Style {
    /// 默认前景色，不加任何效果。
    pub const PLAIN: Self = Self {
        fg: None,
        bold: false,
        dim: false,
    };

    /// 成功标记（绿）。
    pub const SUCCESS: Self = Self::fg(32);

    /// 失败标记（红）。
    pub const FAILURE: Self = Self::fg(31);

    /// 次要信息（dim）。
    pub const MUTED: Self = Self::PLAIN.dim();

    /// 基础 ANSI 前景色（30–37 / 90–97）。
    pub const fn fg(code: u8) -> Self {
        Self {
            fg: Some(code),
            ..Self::PLAIN
        }
    }

    /// 加粗。
    pub const fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    /// 降低亮度。
    pub const fn dim(mut self) -> Self {
        self.dim = true;
        self
    }

    /// 按 `enabled` 决定是否包上 SGR；关闭时原样返回，不产生任何转义字符。
    pub fn paint(self, text: &str, enabled: bool) -> String {
        if !enabled {
            return text.to_string();
        }

        let mut spec = String::new();
        if self.bold {
            spec.push('1');
        }
        if self.dim {
            if !spec.is_empty() {
                spec.push(';');
            }
            spec.push('2');
        }
        if let Some(fg) = self.fg {
            if !spec.is_empty() {
                spec.push(';');
            }
            spec.push_str(&fg.to_string());
        }

        if spec.is_empty() {
            text.to_string()
        } else {
            format!("\u{1b}[{spec}m{text}\u{1b}[0m")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_returns_plain_text() {
        let style = Style::fg(36).bold();
        assert_eq!(style.paint("内置", false), "内置");
    }

    #[test]
    fn renders_fg_and_effects_in_one_sequence() {
        assert_eq!(Style::fg(36).paint("x", true), "\u{1b}[36mx\u{1b}[0m");
        assert_eq!(
            Style::fg(36).bold().paint("x", true),
            "\u{1b}[1;36mx\u{1b}[0m"
        );
        assert_eq!(Style::PLAIN.dim().paint("x", true), "\u{1b}[2mx\u{1b}[0m");
    }

    #[test]
    fn plain_style_never_emits_escape_codes() {
        assert_eq!(Style::PLAIN.paint("x", true), "x");
    }
}
