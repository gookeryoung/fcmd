//! 运行上下文：一次进程调用内不会变化的事实。
//!
//! 配置优先级（S0001）：CLI 参数 > 环境变量 > `$CRAB_HOME/config.toml` > 内置默认。
//! 配置文件由 `crate::config` 解析；这里只做合并，不把文件格式知识散到各工具里。

use std::io::IsTerminal;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::config::{self, Config, Output};
use crate::error::CrabError;

/// 环境变量名集中在这里，避免各工具各写一份字符串。
pub const ENV_HOME: &str = "CRAB_HOME";
pub const ENV_OUTPUT: &str = "CRAB_OUTPUT";
pub const ENV_NO_COLOR: &str = "NO_COLOR";

/// 颜色策略。`Auto` 还要求 stdout 是终端且未设置 `NO_COLOR`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorMode {
    #[default]
    Auto,
    Always,
    Never,
}

#[derive(Debug, Clone)]
pub struct Ctx {
    /// 数据目录：`$CRAB_HOME`，缺省 `~/.crab`。
    pub home: PathBuf,
    /// 是否输出 JSON 信封。
    pub json: bool,
    /// 静默：只输出错误。
    pub quiet: bool,
    /// `-v` 的累计次数。
    pub verbosity: u8,
    /// 是否允许 ANSI 颜色。
    pub color: bool,
}

impl Ctx {
    /// 从环境变量与配置文件解析。参数由实现方（clap）传入，核心层不依赖 clap。
    ///
    /// `mode` 为 `None` 表示命令行没显式指定 `--color`，此时配置文件可提供默认值。
    pub fn resolve(
        json: bool,
        quiet: bool,
        verbosity: u8,
        mode: Option<ColorMode>,
    ) -> Result<Self, CrabError> {
        Self::resolve_in(default_home(), json, quiet, verbosity, mode)
    }

    /// 指定数据目录的版本，测试与 `crab config` 复用；不读进程环境里的 `CRAB_HOME`。
    pub fn resolve_in(
        home: PathBuf,
        json: bool,
        quiet: bool,
        verbosity: u8,
        mode: Option<ColorMode>,
    ) -> Result<Self, CrabError> {
        let config = config::load(&home)?;
        Ok(Self::build(home, json, quiet, verbosity, mode, &config))
    }

    /// 不读配置文件的上下文。用于 `doctor` / `config`，以及配置损坏时的错误出口：
    /// 这三种场景必须能在「配置是坏的」前提下继续工作。
    pub fn without_config(json: bool, quiet: bool, verbosity: u8, mode: Option<ColorMode>) -> Self {
        Self::without_config_in(default_home(), json, quiet, verbosity, mode)
    }

    pub fn without_config_in(
        home: PathBuf,
        json: bool,
        quiet: bool,
        verbosity: u8,
        mode: Option<ColorMode>,
    ) -> Self {
        Self::build(home, json, quiet, verbosity, mode, &Config::default())
    }

    fn build(
        home: PathBuf,
        json: bool,
        quiet: bool,
        verbosity: u8,
        mode: Option<ColorMode>,
        config: &Config,
    ) -> Self {
        // 优先级：显式 --json > CRAB_OUTPUT > config.output。CLI 为 true 时直接生效；
        // 环境变量写 text 可以压过配置文件里的 json（给「临时改回文本」留出口）。
        let json = if json {
            true
        } else if let Some(env) = env_output() {
            env
        } else {
            matches!(config.output, Some(Output::Json))
        };

        let quiet = quiet || config.quiet.unwrap_or(false);
        let mode = mode.or(config.color).unwrap_or_default();

        // `--color always` 是显式要求，能压过 NO_COLOR 与「stdout 不是终端」；
        // 但 `--quiet` 只输出错误，仍然不带装饰。
        let color = !quiet
            && match mode {
                ColorMode::Always => true,
                ColorMode::Never => false,
                ColorMode::Auto => {
                    std::env::var_os(ENV_NO_COLOR).is_none() && std::io::stdout().is_terminal()
                }
            };

        Self {
            home,
            json,
            quiet,
            verbosity,
            color,
        }
    }
}

fn default_home() -> PathBuf {
    std::env::var_os(ENV_HOME)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|home| home.join(".crab")))
        .unwrap_or_else(|| PathBuf::from(".crab"))
}

/// `CRAB_OUTPUT` 接受 json / text；其他值视为没设置，避免拼写错误静默改变行为。
fn env_output() -> Option<bool> {
    let raw = std::env::var(ENV_OUTPUT).ok()?;
    match raw.trim().to_ascii_lowercase().as_str() {
        "json" => Some(true),
        "text" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_home(name: &str) -> PathBuf {
        let home =
            std::env::temp_dir().join(format!("crab-ctx-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).expect("建临时目录");
        home
    }

    #[test]
    fn json_flag_is_sticky() {
        // 显式 --json 必须生效，不受环境变量缺省值影响。
        let ctx = Ctx::resolve_in(temp_home("json"), true, false, 0, Some(ColorMode::Never))
            .expect("解析上下文");
        assert!(ctx.json);
    }

    #[test]
    fn quiet_disables_color() {
        let ctx = Ctx::resolve_in(temp_home("quiet"), false, true, 0, Some(ColorMode::Always))
            .expect("解析上下文");
        assert!(!ctx.color);
    }

    #[test]
    fn color_modes_are_respected() {
        // 测试进程的 stdout 不是终端，正好用来区分 auto 与 always。
        let auto = Ctx::resolve_in(temp_home("auto"), false, false, 0, Some(ColorMode::Auto))
            .expect("解析上下文");
        let always = Ctx::resolve_in(
            temp_home("always"),
            false,
            false,
            0,
            Some(ColorMode::Always),
        )
        .expect("解析上下文");
        let never = Ctx::resolve_in(temp_home("never"), false, false, 0, Some(ColorMode::Never))
            .expect("解析上下文");
        assert!(!auto.color);
        assert!(always.color);
        assert!(!never.color);
    }

    #[test]
    fn home_is_never_empty() {
        let ctx = Ctx::resolve_in(temp_home("home"), false, false, 0, Some(ColorMode::Never))
            .expect("解析上下文");
        assert!(!ctx.home.as_os_str().is_empty());
    }

    #[test]
    fn config_supplies_defaults() {
        let home = temp_home("defaults");
        fs::write(
            config::path_in(&home),
            "output = \"json\"\ncolor = \"always\"\nquiet = true\n",
        )
        .expect("写配置");
        let ctx = Ctx::resolve_in(home, false, false, 0, None).expect("解析上下文");
        assert!(ctx.json);
        assert!(ctx.quiet);
        // quiet 仍然压过 always。
        assert!(!ctx.color);
    }

    #[test]
    fn cli_color_beats_config() {
        let home = temp_home("cli-color");
        fs::write(config::path_in(&home), "color = \"always\"\n").expect("写配置");
        let ctx =
            Ctx::resolve_in(home, false, false, 0, Some(ColorMode::Never)).expect("解析上下文");
        assert!(!ctx.color);
    }

    #[test]
    fn broken_config_is_precondition_error() {
        let home = temp_home("broken");
        fs::write(config::path_in(&home), "colour = \"never\"\n").expect("写坏配置");
        let err = Ctx::resolve_in(home, false, false, 0, None).expect_err("应报错");
        assert_eq!(err.exit_code().as_i32(), 3);
    }
}
