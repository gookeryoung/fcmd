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

    /// 按平台规则解码 stdout（见 [`decode_output`]）。
    pub fn stdout_lossy(&self) -> String {
        decode_output(&self.stdout)
    }

    /// 按平台规则解码 stderr（见 [`decode_output`]）。
    pub fn stderr_lossy(&self) -> String {
        decode_output(&self.stderr)
    }
}

/// 解码外部进程输出字节为文本。
///
/// 规则：
/// - 合法 UTF-8（含 BOM）原样返回，覆盖 fcmd 自身与 UTF-8 工具链的输出；
/// - 带 UTF-16 BOM 的输出按 UTF-16 解码；
/// - Windows 上非法 UTF-8 字节按系统 OEM 代码页解码（如中文 Windows 的 CP936 / GBK），
///   避免 `taskkill`、`tasklist` 等本地化系统命令的输出变成 U+FFFD 乱码；
/// - 其他平台或无法确定代码页时退回 UTF-8 有损解码。
pub fn decode_output(bytes: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }
    if let Some(text) = decode_utf16_bom(bytes) {
        return text;
    }
    #[cfg(windows)]
    if let Some(code_page) = windows_oem_codepage()
        && let Some(text) = decode_code_page(bytes, code_page)
    {
        return text;
    }
    String::from_utf8_lossy(bytes).into_owned()
}

fn decode_utf16_bom(bytes: &[u8]) -> Option<String> {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return Some(decode_utf16(rest, u16::from_le_bytes));
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return Some(decode_utf16(rest, u16::from_be_bytes));
    }
    None
}

fn decode_utf16(bytes: &[u8], to_unit: fn([u8; 2]) -> u16) -> String {
    let (pairs, _) = bytes.as_chunks::<2>();
    let units: Vec<u16> = pairs.iter().map(|pair| to_unit(*pair)).collect();
    String::from_utf16_lossy(&units)
}

#[cfg(windows)]
fn windows_oem_codepage() -> Option<u32> {
    use std::sync::OnceLock;

    // 只查询一次；正常 UTF-8 输出不会走到这里，不增加常规命令的启动开销。
    static OEM_CODE_PAGE: OnceLock<Option<u32>> = OnceLock::new();
    *OEM_CODE_PAGE.get_or_init(query_windows_oem_codepage)
}

#[cfg(windows)]
fn query_windows_oem_codepage() -> Option<u32> {
    const KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Nls\CodePage";
    let mut command = Command::new("reg");
    command.args(["query", KEY, "/v", "OEMCP"]);
    let output = output_with_timeout(&mut command, Duration::from_secs(2)).ok()?;
    if !output.success() {
        return None;
    }
    let text = decode_utf16_bom(&output.stdout)
        .unwrap_or_else(|| String::from_utf8_lossy(&output.stdout).into_owned());
    parse_oem_codepage(&text)
}

#[cfg(any(windows, test))]
fn parse_oem_codepage(text: &str) -> Option<u32> {
    text.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let name = parts.next()?;
        if !name.eq_ignore_ascii_case("OEMCP") {
            return None;
        }
        let kind = parts.next()?;
        if !kind.eq_ignore_ascii_case("REG_SZ") {
            return None;
        }
        parts.next()?.parse().ok()
    })
}

#[cfg(any(windows, test))]
fn decode_code_page(bytes: &[u8], code_page: u32) -> Option<String> {
    if let Some(encoding) = code_page_encoding(code_page) {
        let (text, _) = encoding.decode_without_bom_handling(bytes);
        return Some(text.into_owned());
    }
    decode_oem_codepage(bytes, code_page)
}

#[cfg(any(windows, test))]
fn code_page_encoding(code_page: u32) -> Option<&'static encoding_rs::Encoding> {
    match code_page {
        866 => Some(encoding_rs::IBM866),
        874 => Some(encoding_rs::WINDOWS_874),
        932 => Some(encoding_rs::SHIFT_JIS),
        936 => Some(encoding_rs::GBK),
        949 => Some(encoding_rs::EUC_KR),
        950 => Some(encoding_rs::BIG5),
        1250 => Some(encoding_rs::WINDOWS_1250),
        1251 => Some(encoding_rs::WINDOWS_1251),
        1252 => Some(encoding_rs::WINDOWS_1252),
        1253 => Some(encoding_rs::WINDOWS_1253),
        1254 => Some(encoding_rs::WINDOWS_1254),
        1255 => Some(encoding_rs::WINDOWS_1255),
        1256 => Some(encoding_rs::WINDOWS_1256),
        1257 => Some(encoding_rs::WINDOWS_1257),
        1258 => Some(encoding_rs::WINDOWS_1258),
        54936 => Some(encoding_rs::GB18030),
        65001 => Some(encoding_rs::UTF_8),
        _ => None,
    }
}

/// 单字节 DOS OEM 代码页（437/850 等）不在 WHATWG 编码表中，由 `yore` 解码。
#[cfg(any(windows, test))]
fn decode_oem_codepage(bytes: &[u8], code_page: u32) -> Option<String> {
    use yore::CodePage;

    let text = match code_page {
        437 => yore::code_pages::CP437.decode_lossy(bytes),
        737 => yore::code_pages::CP737.decode_lossy(bytes),
        850 => yore::code_pages::CP850.decode_lossy(bytes),
        852 => yore::code_pages::CP852.decode_lossy(bytes),
        855 => yore::code_pages::CP855.decode_lossy(bytes),
        857 => yore::code_pages::CP857.decode_lossy(bytes),
        860 => yore::code_pages::CP860.decode_lossy(bytes),
        861 => yore::code_pages::CP861.decode_lossy(bytes),
        862 => yore::code_pages::CP862.decode_lossy(bytes),
        863 => yore::code_pages::CP863.decode_lossy(bytes),
        864 => yore::code_pages::CP864.decode_lossy(bytes),
        865 => yore::code_pages::CP865.decode_lossy(bytes),
        869 => yore::code_pages::CP869.decode_lossy(bytes),
        _ => return None,
    };
    Some(text.into_owned())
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
    fn decode_output_keeps_valid_utf8() {
        let text = "错误: 没有找到进程 \"37840\"。";
        assert_eq!(decode_output(text.as_bytes()), text);
    }

    #[test]
    fn decodes_windows_cp936_output() {
        // CP936（GBK）编码的「错误: 没有找到进程 "37840"。」；旧实现按 UTF-8
        // 有损解码会得到一串 U+FFFD。
        let bytes = [
            0xB4, 0xED, 0xCE, 0xF3, 0x3A, 0x20, 0xC3, 0xBB, 0xD3, 0xD0, 0xD5, 0xD2, 0xB5, 0xBD,
            0xBD, 0xF8, 0xB3, 0xCC, 0x20, 0x22, 0x33, 0x37, 0x38, 0x34, 0x30, 0x22, 0xA1, 0xA3,
        ];
        let text = decode_code_page(&bytes, 936).expect("CP936 应可解码");
        assert_eq!(text, "错误: 没有找到进程 \"37840\"。");
        assert!(!text.contains('\u{FFFD}'));
    }

    #[test]
    fn decodes_windows_ansi_and_single_byte_oem_pages() {
        assert_eq!(
            decode_code_page(&[0xE9], 1252).as_deref(),
            Some("é"),
            "Windows-1252"
        );
        assert_eq!(
            decode_code_page(&[0x63, 0x61, 0x66, 0x82], 437).as_deref(),
            Some("café"),
            "CP437"
        );
        // CP866（俄文 OEM）的「Ошибка」
        assert_eq!(
            decode_code_page(&[0x8E, 0xE8, 0xA8, 0xA1, 0xAA, 0xA0], 866).as_deref(),
            Some("Ошибка"),
            "CP866"
        );
    }

    #[test]
    fn decodes_utf16_with_bom() {
        let mut le = vec![0xFF, 0xFE];
        for unit in "错误".encode_utf16() {
            le.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(decode_output(&le), "错误");

        let mut be = vec![0xFE, 0xFF];
        for unit in "错误".encode_utf16() {
            be.extend_from_slice(&unit.to_be_bytes());
        }
        assert_eq!(decode_output(&be), "错误");
    }

    #[test]
    fn parses_oem_codepage_from_reg_output() {
        let text = "\r\nHKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Control\\Nls\\CodePage\r\n    OEMCP    REG_SZ    936\r\n\r\n";
        assert_eq!(parse_oem_codepage(text), Some(936));
        assert_eq!(parse_oem_codepage("    ACP    REG_SZ    936\r\n"), None);
        assert_eq!(parse_oem_codepage(""), None);
    }

    #[cfg(windows)]
    #[test]
    fn detects_system_oem_codepage() {
        assert!(windows_oem_codepage().is_some_and(|code_page| code_page > 0));
    }

    #[cfg(windows)]
    #[test]
    fn decodes_localized_taskkill_error() {
        let mut command = Command::new("taskkill");
        command.args(["/F", "/PID", "2147483644"]);
        let output = output(&mut command).expect("运行 taskkill");
        assert!(!output.success());
        let text = format!("{}{}", output.stdout_lossy(), output.stderr_lossy());
        assert!(!text.trim().is_empty(), "失败输出不应为空");
        assert!(
            !text.contains('\u{FFFD}'),
            "本地化系统命令输出不应被解码成替换符：{text}"
        );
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
