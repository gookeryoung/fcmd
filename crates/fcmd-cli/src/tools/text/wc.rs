//! `fcmd wc`：行数、词数、字节数。
//!
//! Windows 没有原生 `wc`，这是它存在的主要理由。计数按字节流做，不整读文件；
//! 「词」按 ASCII 空白分隔（与 `wc` 在 C locale 下的行为一致），UTF-8 多字节字符
//! 不会被拆成多个词。

use std::fs::File;
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};

use clap::Args;
use fcmd_core::paths::machine_path;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::Serialize;

pub const NAME: &str = "wc";

const CHUNK: usize = 64 * 1024;

#[derive(Debug, Args)]
pub struct WcArgs {
    /// 文件路径；`-` 表示标准输入
    #[arg(value_name = "FILE")]
    pub files: Vec<PathBuf>,

    /// 从标准输入读取（没有 FILE 且管道有输入时自动启用）
    #[arg(long)]
    pub stdin: bool,

    /// 只输出行数
    #[arg(long)]
    pub lines: bool,

    /// 只输出词数
    #[arg(long)]
    pub words: bool,

    /// 只输出字节数
    #[arg(long)]
    pub bytes: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
struct Counts {
    lines: u64,
    words: u64,
    bytes: u64,
}

#[derive(Debug, Serialize)]
struct Item {
    source: String,
    #[serde(flatten)]
    counts: Counts,
}

#[derive(Debug, Serialize)]
struct Report {
    items: Vec<Item>,
    total: Counts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Fields {
    lines: bool,
    words: bool,
    bytes: bool,
}

impl Fields {
    fn resolve(args: &WcArgs) -> Self {
        // 一个都不选时按 `wc` 的默认三列输出；选了就只输出选中的列。
        if !args.lines && !args.words && !args.bytes {
            return Self {
                lines: true,
                words: true,
                bytes: true,
            };
        }
        Self {
            lines: args.lines,
            words: args.words,
            bytes: args.bytes,
        }
    }
}

pub fn run(ctx: &Ctx, args: &WcArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let use_stdin = args.stdin || args.files.is_empty() && !io::stdin().is_terminal();

    if args.files.is_empty() && !use_stdin {
        return Err(FcmdError::data(
            "没有输入：传入至少一个 FILE，或用 `--stdin` / 管道喂数据",
        ));
    }

    let fields = Fields::resolve(args);
    let mut items = Vec::new();
    let mut total = Counts::default();

    if use_stdin {
        let counts = count_reader(&mut io::stdin().lock())?;
        total = add(total, counts);
        items.push(Item {
            source: "-".to_string(),
            counts,
        });
    }

    for path in &args.files {
        let counts = if path == Path::new("-") {
            count_reader(&mut io::stdin().lock())?
        } else {
            let file = File::open(path)
                .map_err(|err| FcmdError::failure(format!("无法读取 {}：{err}", path.display())))?;
            count_reader(&mut io::BufReader::new(file))?
        };
        total = add(total, counts);
        items.push(Item {
            source: path.display().to_string(),
            counts,
        });
    }

    if printer.is_json() {
        let items = items
            .iter()
            .map(|item| Item {
                source: machine_path(Path::new(&item.source)),
                counts: item.counts,
            })
            .collect();
        printer.data(&Report { items, total });
        return Ok(());
    }

    let mut out = io::stdout().lock();
    let multiple = items.len() > 1;
    for item in &items {
        let _ = writeln!(out, "{}", format_row(fields, item.counts, &item.source));
    }
    if multiple {
        let _ = writeln!(out, "{}", format_row(fields, total, "total"));
    }
    let _ = out.flush();
    Ok(())
}

fn count_reader(reader: &mut impl Read) -> Result<Counts, FcmdError> {
    let mut buffer = vec![0_u8; CHUNK];
    let mut counts = Counts::default();
    let mut in_word = false;

    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|err| FcmdError::failure(format!("读取输入失败：{err}")))?;
        if read == 0 {
            break;
        }
        counts.bytes += read as u64;
        for &byte in &buffer[..read] {
            if byte == b'\n' {
                counts.lines += 1;
            }
            if byte.is_ascii_whitespace() {
                in_word = false;
            } else if !in_word {
                counts.words += 1;
                in_word = true;
            }
        }
    }

    Ok(counts)
}

fn add(left: Counts, right: Counts) -> Counts {
    Counts {
        lines: left.lines + right.lines,
        words: left.words + right.words,
        bytes: left.bytes + right.bytes,
    }
}

fn format_row(fields: Fields, counts: Counts, source: &str) -> String {
    let mut cells = Vec::new();
    if fields.lines {
        cells.push(format!("{:>8}", counts.lines));
    }
    if fields.words {
        cells.push(format!("{:>8}", counts.words));
    }
    if fields.bytes {
        cells.push(format!("{:>8}", counts.bytes));
    }
    format!("{}  {source}", cells.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(mut input: &[u8]) -> Counts {
        count_reader(&mut input).unwrap()
    }

    #[test]
    fn counts_ascii_text() {
        let counts = count(b"hello world\nbye\n");
        assert_eq!(counts.lines, 2);
        assert_eq!(counts.words, 3);
        assert_eq!(counts.bytes, 16);
    }

    #[test]
    fn counts_utf8_without_splitting_words() {
        // 「你好 世界」= 2 个词、13 个字节、没有换行。
        let counts = count("你好 世界".as_bytes());
        assert_eq!(counts.lines, 0);
        assert_eq!(counts.words, 2);
        assert_eq!(counts.bytes, 13);
    }

    #[test]
    fn empty_input_is_all_zero() {
        assert_eq!(count(b""), Counts::default());
    }

    #[test]
    fn default_fields_are_three_columns() {
        let fields = Fields::resolve(&WcArgs {
            files: vec![],
            stdin: false,
            lines: false,
            words: false,
            bytes: false,
        });
        assert!(fields.lines && fields.words && fields.bytes);
    }

    #[test]
    fn selected_fields_are_respected() {
        let fields = Fields::resolve(&WcArgs {
            files: vec![],
            stdin: false,
            lines: false,
            words: true,
            bytes: false,
        });
        assert!(!fields.lines && fields.words && !fields.bytes);
    }
}
