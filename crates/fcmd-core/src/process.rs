//! 外部子进程的统一封装：带超时、非交互 stdin、完整收集 stdout/stderr。
//!
//! `std::process::Command::output()` 没有超时：git 等凭据交互或网络卡住时会把整个
//! 命令挂死。本模块用 `try_wait` 轮询截止时间，超时后 kill 并回收子进程；
//! stdout/stderr 用独立线程读取，避免管道写满造成死锁。

use std::io::{self, Read, Write};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// 默认上限：5 分钟，够慢机器跑一次构建类命令，又不会让凭据交互永久挂死。
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug)]
pub struct ProcessOutput {
    /// 退出码；被信号终止或超时后拿不到时为 `None`。
    pub code: Option<i32>,
    pub timed_out: bool,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl ProcessOutput {
    pub fn success(&self) -> bool {
        !self.timed_out && self.code == Some(0)
    }

    pub fn stdout_lossy(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    pub fn stderr_lossy(&self) -> String {
        String::from_utf8_lossy(&self.stderr).into_owned()
    }
}

/// 让 `Command` 链式调用直接用统一进程层：`Command::new(..).args(..).fcmd_output()`。
pub trait CommandOutputExt {
    fn fcmd_output(&mut self) -> io::Result<ProcessOutput>;
}

impl CommandOutputExt for Command {
    fn fcmd_output(&mut self) -> io::Result<ProcessOutput> {
        output(self)
    }
}

/// 用默认超时运行外部命令（stdin 固定为 null，不等待交互输入）。
pub fn output(command: &mut Command) -> io::Result<ProcessOutput> {
    output_with_timeout(command, DEFAULT_TIMEOUT)
}

/// 运行外部命令，超过 `timeout` 就 kill。调用方负责构造 `Command` 的程序与参数。
pub fn output_with_timeout(command: &mut Command, timeout: Duration) -> io::Result<ProcessOutput> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn()?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stdout = thread::spawn(move || read_all(stdout_pipe));
    let stderr = thread::spawn(move || read_all(stderr_pipe));

    let deadline = Instant::now() + timeout;
    let mut timed_out = false;
    let status = loop {
        match child.try_wait()? {
            Some(status) => break Some(status),
            None if Instant::now() >= deadline => {
                timed_out = true;
                let _ = child.kill();
                break child.wait().ok();
            }
            None => thread::sleep(Duration::from_millis(10)),
        }
    };

    let stdout = stdout.join().unwrap_or_default();
    let stderr = stderr.join().unwrap_or_default();
    Ok(ProcessOutput {
        code: status.and_then(|status| status.code()),
        timed_out,
        stdout,
        stderr,
    })
}

#[derive(Debug)]
pub struct LimitedOutput {
    /// 退出码；被信号终止或超时后拿不到时为 `None`。
    pub code: Option<i32>,
    pub timed_out: bool,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// 任一输出流超过捕获上限时为真（只保留前 `limit` 字节，继续排空管道）。
    pub truncated: bool,
}

/// 运行外部命令并限制每条流最多保留 `limit` 字节；可选向 stdin 写入原始字节。
pub fn output_limited(
    command: &mut Command,
    timeout: Duration,
    limit: usize,
    stdin: Option<&[u8]>,
) -> io::Result<LimitedOutput> {
    command
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn()?;
    let stdin_pipe = child.stdin.take();
    let input = stdin.map(<[u8]>::to_vec);
    let stdin_writer = thread::spawn(move || {
        if let (Some(mut pipe), Some(bytes)) = (stdin_pipe, input) {
            let _ = pipe.write_all(&bytes);
        }
    });
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stdout = thread::spawn(move || read_all_limited(stdout_pipe, limit));
    let stderr = thread::spawn(move || read_all_limited(stderr_pipe, limit));

    let deadline = Instant::now() + timeout;
    let mut timed_out = false;
    let status = loop {
        match child.try_wait()? {
            Some(status) => break Some(status),
            None if Instant::now() >= deadline => {
                timed_out = true;
                let _ = child.kill();
                break child.wait().ok();
            }
            None => thread::sleep(Duration::from_millis(10)),
        }
    };
    let _ = stdin_writer.join();
    let (stdout, stdout_truncated) = stdout.join().unwrap_or_default();
    let (stderr, stderr_truncated) = stderr.join().unwrap_or_default();
    Ok(LimitedOutput {
        code: if timed_out {
            None
        } else {
            status.and_then(|status| status.code())
        },
        timed_out,
        stdout,
        stderr,
        truncated: stdout_truncated || stderr_truncated,
    })
}

fn read_all_limited<R: Read>(pipe: Option<R>, limit: usize) -> (Vec<u8>, bool) {
    let mut buffer = Vec::new();
    let mut truncated = false;
    if let Some(mut pipe) = pipe {
        let mut chunk = [0u8; 8192];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => {
                    let remaining = limit.saturating_sub(buffer.len());
                    let keep = remaining.min(read);
                    buffer.extend_from_slice(&chunk[..keep]);
                    if keep < read {
                        truncated = true;
                    }
                }
                Err(_) => break,
            }
        }
    }
    (buffer, truncated)
}

fn read_all<R: Read>(pipe: Option<R>) -> Vec<u8> {
    let mut buffer = Vec::new();
    if let Some(mut pipe) = pipe {
        let _ = pipe.read_to_end(&mut buffer);
    }
    buffer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    fn echo_command(text: &str) -> Command {
        let mut command = Command::new("cmd");
        command.args(["/C", "echo", text]);
        command
    }

    #[cfg(not(windows))]
    fn echo_command(text: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", &format!("echo {text}")]);
        command
    }

    #[test]
    fn captures_stdout_and_exit_code() {
        let output = output(&mut echo_command("hello")).expect("运行 echo");
        assert!(output.success(), "{output:?}");
        assert!(output.stdout_lossy().contains("hello"));
        assert!(output.stderr.is_empty());
        assert!(!output.timed_out);
    }

    #[test]
    fn missing_program_is_io_error() {
        let mut command = Command::new("fcmd-no-such-program-xyz");
        let err = output_with_timeout(&mut command, Duration::from_secs(2))
            .expect_err("不存在的程序应报错");
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn limited_output_caps_streams_and_feeds_stdin() {
        let mut command = echo_command("hello");
        let output =
            output_limited(&mut command, Duration::from_secs(2), 2, None).expect("运行 echo");
        assert_eq!(output.code, Some(0));
        assert_eq!(output.stdout, b"he");
        assert!(output.truncated);
        assert!(!output.timed_out);

        #[cfg(windows)]
        let mut reader = {
            let mut command = Command::new("cmd");
            command.args(["/C", "findstr", "hello"]);
            command
        };
        #[cfg(not(windows))]
        let mut reader = Command::new("cat");
        let output = output_limited(
            &mut reader,
            Duration::from_secs(2),
            1024,
            Some(b"hello input\n"),
        )
        .expect("运行 stdin 读取器");
        assert_eq!(output.code, Some(0));
        assert!(String::from_utf8_lossy(&output.stdout).contains("hello input"));
        assert!(!output.truncated);
    }

    #[cfg(windows)]
    #[test]
    fn timeout_kills_the_child() {
        let mut command = Command::new("ping");
        command.args(["-n", "6", "127.0.0.1"]);
        let output =
            output_with_timeout(&mut command, Duration::from_millis(300)).expect("启动 ping");
        assert!(output.timed_out);
        assert!(!output.success());
    }

    #[cfg(not(windows))]
    #[test]
    fn timeout_kills_the_child() {
        let mut command = Command::new("sleep");
        command.arg("5");
        let output =
            output_with_timeout(&mut command, Duration::from_millis(200)).expect("启动 sleep");
        assert!(output.timed_out);
        assert!(!output.success());
    }
}
