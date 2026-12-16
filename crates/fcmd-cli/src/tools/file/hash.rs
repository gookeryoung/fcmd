//! `fcmd hash`：文件 / 标准输入的摘要。
//!
//! 这是工具实现的模板：参数用 clap 声明、`--json` 用 serde 结构体、
//! 错误按类型返回（决定退出码），不直接 `process::exit`。

use std::fs::File;
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};

use clap::{Args, ValueEnum};
use fcmd_core::paths::machine_path;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::Serialize;
use sha2::{Digest, Sha256, Sha512};

pub const NAME: &str = "hash";

const CHUNK: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Algorithm {
    Sha256,
    Sha512,
}

impl Algorithm {
    fn as_str(self) -> &'static str {
        match self {
            Self::Sha256 => "sha256",
            Self::Sha512 => "sha512",
        }
    }
}

#[derive(Debug, Args)]
pub struct HashArgs {
    /// 文件路径；`-` 表示标准输入
    #[arg(value_name = "FILE")]
    pub files: Vec<PathBuf>,

    /// 从标准输入读取（没有 FILE 且管道有输入时自动启用）
    #[arg(long)]
    pub stdin: bool,

    /// 摘要算法
    #[arg(long, value_enum, default_value_t = Algorithm::Sha256)]
    pub algorithm: Algorithm,
}

#[derive(Debug, Serialize)]
struct Item {
    source: String,
    digest: String,
}

#[derive(Debug, Serialize)]
struct Report {
    algorithm: &'static str,
    items: Vec<Item>,
}

pub fn run(ctx: &Ctx, args: &HashArgs) -> ToolResult {
    let verbosity = ctx.verbosity;
    let printer = Printer::new(ctx, NAME);
    let use_stdin = args.stdin || args.files.is_empty() && !io::stdin().is_terminal();

    if args.files.is_empty() && !use_stdin {
        return Err(FcmdError::data(
            "没有输入：传入至少一个 FILE，或用 `--stdin` / 管道喂数据",
        ));
    }

    let mut items = Vec::new();

    if use_stdin {
        let digest = digest_reader(&mut io::stdin().lock(), args.algorithm)?;
        items.push(Item {
            source: "-".to_string(),
            digest,
        });
    }

    for path in &args.files {
        let digest = if path == std::path::Path::new("-") {
            digest_reader(&mut io::stdin().lock(), args.algorithm)?
        } else {
            let file = File::open(path)
                .map_err(|err| FcmdError::failure(format!("无法读取 {}：{err}", path.display())))?;
            digest_reader(&mut io::BufReader::new(file), args.algorithm)?
        };
        items.push(Item {
            source: path.display().to_string(),
            digest,
        });
    }

    if printer.is_json() {
        let items = items
            .iter()
            .map(|item| Item {
                source: machine_path(Path::new(&item.source)),
                digest: item.digest.clone(),
            })
            .collect();
        printer.data(&Report {
            algorithm: args.algorithm.as_str(),
            items,
        });
    } else {
        // 与 sha256sum 对齐：`<digest>  <name>`，便于直接喂给 `--check` 类工具。
        let mut out = io::stdout().lock();
        for item in &items {
            let _ = writeln!(out, "{}  {}", item.digest, item.source);
        }
        let _ = out.flush();
        if verbosity > 0 {
            printer.detail(verbosity, format!("算法 {}", args.algorithm.as_str()));
        }
    }

    Ok(())
}

fn digest_reader(reader: &mut impl Read, algorithm: Algorithm) -> Result<String, FcmdError> {
    let mut buffer = vec![0_u8; CHUNK];
    match algorithm {
        Algorithm::Sha256 => {
            let mut hasher = Sha256::new();
            loop {
                let read = reader
                    .read(&mut buffer)
                    .map_err(|err| FcmdError::failure(format!("读取输入失败：{err}")))?;
                if read == 0 {
                    break;
                }
                hasher.update(&buffer[..read]);
            }
            Ok(hex(&hasher.finalize()))
        }
        Algorithm::Sha512 => {
            let mut hasher = Sha512::new();
            loop {
                let read = reader
                    .read(&mut buffer)
                    .map_err(|err| FcmdError::failure(format!("读取输入失败：{err}")))?;
                if read == 0 {
                    break;
                }
                hasher.update(&buffer[..read]);
            }
            Ok(hex(&hasher.finalize()))
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_of_abc_matches_known_vector() {
        let mut input = b"abc".as_slice();
        let digest = digest_reader(&mut input, Algorithm::Sha256).unwrap();
        assert_eq!(
            digest,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn sha512_of_abc_matches_known_vector() {
        let mut input = b"abc".as_slice();
        let digest = digest_reader(&mut input, Algorithm::Sha512).unwrap();
        assert_eq!(
            digest,
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
             2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
        );
    }
}
