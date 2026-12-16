//! 逐行文本文件编辑的共享基础：BOM、换行风格与按行拼接。
//!
//! `config.rs` 与 `dotenv.rs` 都需要在保留注释、空行与键顺序的前提下改几行；
//! 把格式探测与还原放在一处，避免两份实现各自演化（ADR 0030 D4）。

/// 文件换行风格。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Eol {
    Lf,
    CrLf,
}

impl Eol {
    pub fn detect(body: &str) -> Self {
        if body.contains("\r\n") {
            Self::CrLf
        } else {
            Self::Lf
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::CrLf => "\r\n",
        }
    }
}

/// 一份按行拆开的文本文件，保留 BOM、换行风格与结尾换行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextFile {
    pub bom: bool,
    pub eol: Eol,
    pub trailing_newline: bool,
    pub lines: Vec<String>,
}

impl TextFile {
    /// 解析已有文本；空文件（或只有 BOM）按「有结尾换行」处理，方便追加行。
    pub fn parse(text: &str) -> Self {
        let bom = text.starts_with('\u{feff}');
        let body = text.strip_prefix('\u{feff}').unwrap_or(text);
        let eol = Eol::detect(body);
        let trailing_newline = body.is_empty() || body.ends_with('\n');
        let lines = if body.is_empty() {
            Vec::new()
        } else {
            body.lines().map(str::to_string).collect()
        };
        Self {
            bom,
            eol,
            trailing_newline,
            lines,
        }
    }

    /// 原样拼回文本：BOM + 原换行 + 原结尾换行。
    pub fn render(&self) -> String {
        let mut out = String::new();
        if self.bom {
            out.push('\u{feff}');
        }
        if self.lines.is_empty() {
            return out;
        }
        out.push_str(&self.lines.join(self.eol.as_str()));
        if self.trailing_newline {
            out.push_str(self.eol.as_str());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_renders_lf_without_bom() {
        let file = TextFile::parse("a\n\n# c\nb\n");
        assert!(!file.bom);
        assert_eq!(file.eol, Eol::Lf);
        assert!(file.trailing_newline);
        assert_eq!(file.lines, vec!["a", "", "# c", "b"]);
        assert_eq!(file.render(), "a\n\n# c\nb\n");
    }

    #[test]
    fn parses_and_renders_crlf_with_bom() {
        let text = "\u{feff}# 注释\r\ncolor = \"never\"\r\n";
        let file = TextFile::parse(text);
        assert!(file.bom);
        assert_eq!(file.eol, Eol::CrLf);
        assert!(file.trailing_newline);
        assert_eq!(file.lines, vec!["# 注释", "color = \"never\""]);
        assert_eq!(file.render(), text);
    }

    #[test]
    fn preserves_missing_trailing_newline() {
        let file = TextFile::parse("a\nb");
        assert!(!file.trailing_newline);
        assert_eq!(file.render(), "a\nb");
    }

    #[test]
    fn empty_file_is_ready_for_append() {
        let file = TextFile::parse("");
        assert!(file.trailing_newline);
        assert!(file.lines.is_empty());
        assert_eq!(file.render(), "");
    }

    #[test]
    fn empty_file_keeps_bom() {
        let file = TextFile::parse("\u{feff}");
        assert!(file.bom);
        assert!(file.lines.is_empty());
        assert_eq!(file.render(), "\u{feff}");
    }

    #[test]
    fn mixed_newlines_pick_crlf() {
        let file = TextFile::parse("a\nb\r\nc\n");
        assert_eq!(file.eol, Eol::CrLf);
        assert_eq!(file.lines, vec!["a", "b", "c"]);
        assert_eq!(file.render(), "a\r\nb\r\nc\r\n");
    }
}
