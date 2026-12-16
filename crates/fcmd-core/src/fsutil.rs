//! 写文件的统一入口：先写同目录临时文件，再原子替换目标。
//!
//! 目的：写入中途失败（磁盘满、进程被杀）时，原文件要么完整保留、要么完整更新，
//! 不会留下半截内容。Unix 用 `rename` 原子替换；Windows 的 `std::fs::rename`
//! 不能覆盖已存在文件，这里退化为「目标改名备份 → 临时文件落位 → 删备份」，
//! 落位失败时把备份改回去。
//!
//! 替换前先解析目标路径上的符号链接（最多 8 层，ADR 0030 D5）：在真实目标同目录
//! 建临时文件并替换真实目标，不把链接本身替换成普通文件。

use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// 最多跟随的符号链接层数；超过视为环或异常路径。
pub const MAX_SYMLINK_DEPTH: usize = 8;

/// 原子写盘的失败原因：普通 IO 与符号链接问题是两类不同处理（后者退出 3）。
#[derive(Debug)]
pub enum WriteError {
    Io(io::Error),
    SymlinkLoop { path: PathBuf },
    Unresolvable { path: PathBuf, reason: String },
}

impl WriteError {
    /// 符号链接环或无法解析：按前置条件处理（退出 3）。
    pub fn is_symlink_precondition(&self) -> bool {
        matches!(self, Self::SymlinkLoop { .. } | Self::Unresolvable { .. })
    }
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "{err}"),
            Self::SymlinkLoop { path } => write!(
                f,
                "{} 的符号链接层数超过 {MAX_SYMLINK_DEPTH} 层（疑似环）",
                path.display()
            ),
            Self::Unresolvable { path, reason } => {
                write!(f, "无法解析符号链接 {}：{reason}", path.display())
            }
        }
    }
}

impl std::error::Error for WriteError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<io::Error> for WriteError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

/// 解析目标路径上的符号链接，返回真正要写的路径。
///
/// 链接目标不存在（悬空链接）时返回链接指向的路径，写入会创建该目标并保留链接。
pub fn resolve_target(path: &Path) -> Result<PathBuf, WriteError> {
    let mut current = path.to_path_buf();
    let mut followed = 0usize;
    loop {
        match fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => {
                if followed >= MAX_SYMLINK_DEPTH {
                    return Err(WriteError::SymlinkLoop {
                        path: path.to_path_buf(),
                    });
                }
                let link = fs::read_link(&current).map_err(|err| WriteError::Unresolvable {
                    path: current.clone(),
                    reason: err.to_string(),
                })?;
                let parent = current
                    .parent()
                    .filter(|parent| !parent.as_os_str().is_empty())
                    .unwrap_or_else(|| Path::new("."));
                current = if link.is_absolute() {
                    link
                } else {
                    parent.join(link)
                };
                followed += 1;
            }
            Ok(meta) => {
                if meta.is_dir() {
                    return Err(WriteError::Io(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "目标是目录",
                    )));
                }
                return Ok(current);
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(current),
            Err(err) => {
                return Err(WriteError::Unresolvable {
                    path: current.clone(),
                    reason: err.to_string(),
                });
            }
        }
    }
}

/// 原子写入整个字节串。目标不存在时创建，存在时替换；父目录不存在会先创建。
/// 目标路径是符号链接时写入其真实目标，链接本身保持不变。
pub fn write_atomic(path: &Path, content: impl AsRef<[u8]>) -> Result<(), WriteError> {
    let bytes = content.as_ref();
    let target = resolve_target(path)?;
    let parent = target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let temp = write_temp(parent, &target, bytes)?;
    // 权限跟随旧文件（Unix）；Windows 只拷贝只读位会干扰替换，不处理。
    #[cfg(unix)]
    if let Ok(metadata) = fs::metadata(&target) {
        let _ = fs::set_permissions(&temp, metadata.permissions());
    }
    if let Err(err) = replace(&temp, &target) {
        let _ = fs::remove_file(&temp);
        return Err(err.into());
    }
    Ok(())
}

fn write_temp(parent: &Path, target: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let name = target
        .file_name()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "fcmd".to_string());
    loop {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".{name}.fcmd-tmp-{}-{seq}", std::process::id()));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(mut file) => {
                if let Err(err) = file.write_all(bytes).and_then(|()| file.sync_all()) {
                    drop(file);
                    let _ = fs::remove_file(&candidate);
                    return Err(err);
                }
                return Ok(candidate);
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
}

fn replace(temp: &Path, target: &Path) -> io::Result<()> {
    match fs::rename(temp, target) {
        Ok(()) => Ok(()),
        Err(first) => {
            // Windows：目标已存在时 rename 会失败；先挪走旧文件再落位，失败则还原。
            #[cfg(windows)]
            {
                // 目标是目录时绝不能当文件替换；直接报错，由调用方清理临时文件。
                if !target.is_file() {
                    return Err(first);
                }
                let backup = target.with_file_name(format!(
                    ".{}.fcmd-bak-{}-{}",
                    target
                        .file_name()
                        .map(|value| value.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "fcmd".to_string()),
                    std::process::id(),
                    TEMP_SEQ.fetch_add(1, Ordering::Relaxed)
                ));
                fs::rename(target, &backup)?;
                match fs::rename(temp, target) {
                    Ok(()) => {
                        let _ = fs::remove_file(&backup);
                        Ok(())
                    }
                    Err(err) => {
                        let _ = fs::rename(&backup, target);
                        Err(err)
                    }
                }
            }
            #[cfg(not(windows))]
            Err(first)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fcmd-fsutil-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("建临时目录");
        dir
    }

    fn temp_leftovers(dir: &Path) -> Vec<String> {
        fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains("fcmd-tmp"))
            .collect()
    }

    #[test]
    fn writes_new_file_and_replaces_existing() {
        let dir = temp_dir("write");
        let path = dir.join("a.txt");
        write_atomic(&path, "first\n").expect("首次写入");
        assert_eq!(fs::read_to_string(&path).unwrap(), "first\n");
        write_atomic(&path, "second\n").expect("覆盖写入");
        assert_eq!(fs::read_to_string(&path).unwrap(), "second\n");
        let leftovers = temp_leftovers(&dir);
        assert!(leftovers.is_empty(), "临时文件应清理干净：{leftovers:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_replace_cleans_temp_file() {
        let dir = temp_dir("fail");
        let target = dir.join("occupied");
        fs::create_dir_all(&target).unwrap();
        let err = write_atomic(&target, "x").expect_err("目标是目录应失败");
        assert!(matches!(
            err,
            WriteError::Io(ref io) if io.kind() != io::ErrorKind::NotFound
        ));
        let leftovers = temp_leftovers(&dir);
        assert!(
            leftovers.is_empty(),
            "失败后不该留下临时文件：{leftovers:?}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn preserves_bytes_including_crlf_and_bom() {
        let dir = temp_dir("bytes");
        let path = dir.join("a.txt");
        write_atomic(&path, "\u{feff}a\r\nb\r\n").expect("写入");
        assert_eq!(fs::read(&path).unwrap(), "\u{feff}a\r\nb\r\n".as_bytes());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn follows_symlink_and_keeps_the_link() {
        use std::os::unix::fs::symlink;
        let dir = temp_dir("symlink");
        let real_dir = dir.join("real");
        fs::create_dir_all(&real_dir).unwrap();
        let target = real_dir.join("config.toml");
        fs::write(&target, "old\n").unwrap();
        let link = dir.join("config.toml");
        symlink(Path::new("real/config.toml"), &link).unwrap();

        write_atomic(&link, "new\n").expect("写符号链接目标");
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read_to_string(&link).unwrap(), "new\n");
        assert_eq!(fs::read_to_string(&target).unwrap(), "new\n");
        assert!(temp_leftovers(&real_dir).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn dangling_symlink_creates_target_and_keeps_link() {
        use std::os::unix::fs::symlink;
        let dir = temp_dir("dangling");
        let target = dir.join("missing.toml");
        let link = dir.join("config.toml");
        symlink("missing.toml", &link).unwrap();

        write_atomic(&link, "new\n").expect("写悬空链接");
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read_to_string(&target).unwrap(), "new\n");
        assert_eq!(fs::read_to_string(&link).unwrap(), "new\n");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_loop_is_precondition_error_and_leaves_no_temp() {
        use std::os::unix::fs::symlink;
        let dir = temp_dir("loop");
        let a = dir.join("a");
        let b = dir.join("b");
        symlink("b", &a).unwrap();
        symlink("a", &b).unwrap();
        let err = write_atomic(&a, "x").expect_err("环应失败");
        assert!(err.is_symlink_precondition(), "实际错误：{err}");
        assert!(matches!(err, WriteError::SymlinkLoop { .. }));
        let leftovers = temp_leftovers(&dir);
        assert!(leftovers.is_empty(), "失败后不留临时文件：{leftovers:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_chain_up_to_eight_layers_works() {
        use std::os::unix::fs::symlink;
        let dir = temp_dir("chain");
        let target = dir.join("target.txt");
        fs::write(&target, "old").unwrap();
        let mut previous = target.clone();
        for index in 0..8 {
            let link = dir.join(format!("link{index}"));
            symlink(previous.file_name().unwrap(), &link).unwrap();
            previous = link;
        }
        write_atomic(&previous, "new").expect("8 层链应能解析");
        assert_eq!(fs::read_to_string(&target).unwrap(), "new");
        assert!(
            fs::symlink_metadata(&previous)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_chain_over_eight_layers_is_precondition_error() {
        use std::os::unix::fs::symlink;
        let dir = temp_dir("chain-over");
        let target = dir.join("target.txt");
        fs::write(&target, "old").unwrap();
        let mut previous = target.clone();
        for index in 0..9 {
            let link = dir.join(format!("link{index}"));
            symlink(previous.file_name().unwrap(), &link).unwrap();
            previous = link;
        }
        let err = write_atomic(&previous, "new").expect_err("超过 8 层应失败");
        assert!(err.is_symlink_precondition(), "实际错误：{err}");
        assert!(matches!(err, WriteError::SymlinkLoop { .. }));
        assert_eq!(fs::read_to_string(&target).unwrap(), "old");
        assert!(temp_leftovers(&dir).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
