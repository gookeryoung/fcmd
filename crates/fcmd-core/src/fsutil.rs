//! 写文件的统一入口：先写同目录临时文件，再原子替换目标。
//!
//! 目的：写入中途失败（磁盘满、进程被杀）时，原文件要么完整保留、要么完整更新，
//! 不会留下半截内容。Unix 用 `rename` 原子替换；Windows 的 `std::fs::rename`
//! 不能覆盖已存在文件，这里退化为「目标改名备份 → 临时文件落位 → 删备份」，
//! 落位失败时把备份改回去。

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// 原子写入整个字节串。目标不存在时创建，存在时替换；父目录不存在会先创建。
pub fn write_atomic(path: &Path, content: impl AsRef<[u8]>) -> io::Result<()> {
    let bytes = content.as_ref();
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let temp = write_temp(parent, path, bytes)?;
    // 权限跟随旧文件（Unix）；Windows 只拷贝只读位会干扰替换，不处理。
    #[cfg(unix)]
    if let Ok(metadata) = fs::metadata(path) {
        let _ = fs::set_permissions(&temp, metadata.permissions());
    }
    if let Err(err) = replace(&temp, path) {
        let _ = fs::remove_file(&temp);
        return Err(err);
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

    #[test]
    fn writes_new_file_and_replaces_existing() {
        let dir = temp_dir("write");
        let path = dir.join("a.txt");
        write_atomic(&path, "first\n").expect("首次写入");
        assert_eq!(fs::read_to_string(&path).unwrap(), "first\n");
        write_atomic(&path, "second\n").expect("覆盖写入");
        assert_eq!(fs::read_to_string(&path).unwrap(), "second\n");
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().contains("fcmd-tmp"))
            .collect();
        assert!(leftovers.is_empty(), "临时文件应清理干净：{leftovers:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_replace_cleans_temp_file() {
        let dir = temp_dir("fail");
        let target = dir.join("occupied");
        fs::create_dir_all(&target).unwrap();
        let err = write_atomic(&target, "x").expect_err("目标是目录应失败");
        assert!(err.kind() != io::ErrorKind::NotFound);
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().contains("fcmd-tmp"))
            .collect();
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
}
