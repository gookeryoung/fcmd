//! 运行上下文：一次进程调用内不会变化的事实。
//!
//! 配置优先级（S0001）：CLI 参数 > 环境变量 > `$CRAB_HOME/config.toml` > 内置默认。
//! P0 只实现前两层；配置文件在 P1 接入，届时在这里加 `Config`，不要散落到各工具里。

use std::io::IsTerminal;
use std::path::PathBuf;

/// 环境变量名集中在这里，避免各工具各写一份字符串。
pub const ENV_HOME: &str = "CRAB_HOME";
pub const ENV_OUTPUT: &str = "CRAB_OUTPUT";
pub const ENV_NO_COLOR: &str = "NO_COLOR";

/// 颜色策略。`Auto` 还要求 stdout 是终端且未设置 `NO_COLOR`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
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
    /// 从环境变量解析。参数由实现方（clap）传入，核心层不依赖 clap。
    pub fn resolve(json: bool, quiet: bool, verbosity: u8, mode: ColorMode) -> Self {
        let home = std::env::var_os(ENV_HOME)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| dirs::home_dir().map(|h| h.join(".crab")))
            .unwrap_or_else(|| PathBuf::from(".crab"));

        // `CRAB_OUTPUT=json` 给不方便传参的场景（CI、agent 包装脚本）留一个入口；
        // 显式 `--json` 永远优先，环境变量只做默认值。
        let json = json
            || std::env::var(ENV_OUTPUT)
                .map(|v| v.eq_ignore_ascii_case("json"))
                .unwrap_or(false);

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_flag_is_sticky() {
        // 显式 --json 必须生效，不受环境变量缺省值影响。
        let ctx = Ctx::resolve(true, false, 0, ColorMode::Never);
        assert!(ctx.json);
    }

    #[test]
    fn quiet_disables_color() {
        let ctx = Ctx::resolve(false, true, 0, ColorMode::Always);
        assert!(!ctx.color);
    }

    #[test]
    fn color_modes_are_respected() {
        // 测试进程的 stdout 不是终端，正好用来区分 auto 与 always。
        assert!(!Ctx::resolve(false, false, 0, ColorMode::Auto).color);
        assert!(Ctx::resolve(false, false, 0, ColorMode::Always).color);
        assert!(!Ctx::resolve(false, false, 0, ColorMode::Never).color);
    }

    #[test]
    fn home_is_never_empty() {
        let ctx = Ctx::resolve(false, false, 0, ColorMode::Never);
        assert!(!ctx.home.as_os_str().is_empty());
    }
}
