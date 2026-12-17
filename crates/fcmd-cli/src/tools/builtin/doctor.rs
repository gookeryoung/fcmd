//! `fcmd doctor`：环境自检。
//!
//! 设计原则：**只报告事实，不修环境**。需要装什么由人决定；
//! 唯一会写盘的动作是对 `FCMD_HOME` 做一次写探针（建目录 + 临时文件 + 删除）。

use clap::Args;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult, runtime, runtime::Runtime};
use serde::Serialize;

use crate::tools::repo_profile::{ProfileCatalog, profiles_dir};

pub const NAME: &str = "doctor";

#[derive(Debug, Args)]
pub struct DoctorArgs {
    /// 只报告，不因检查失败改变退出码（CI 里做体检用）
    #[arg(long)]
    pub advisory: bool,
}

#[derive(Debug, Serialize)]
struct Check {
    name: &'static str,
    ok: bool,
    detail: String,
}

#[derive(Debug, Serialize)]
struct Report {
    runtime: &'static str,
    version: &'static str,
    checks: Vec<Check>,
    failed: usize,
}

pub fn run(ctx: &Ctx, args: &DoctorArgs) -> ToolResult {
    let verbosity = ctx.verbosity;
    let printer = Printer::new(ctx, NAME);
    let mut checks = Vec::new();

    // 1. 运行形态：native 还是 wheel 里的 PyO3。
    let runtime_detail = match runtime::runtime() {
        Runtime::Native => "native（独立二进制）".to_string(),
        Runtime::Python => match runtime::python_version() {
            Some(version) => format!("python {version}（PyO3）"),
            None => "python（PyO3）".to_string(),
        },
    };
    checks.push(Check {
        name: "runtime",
        ok: true,
        detail: runtime_detail,
    });

    // 2. 平台。
    checks.push(Check {
        name: "platform",
        ok: true,
        detail: format!("{} / {}", std::env::consts::OS, std::env::consts::ARCH),
    });

    // 3. 数据目录：存在且可写。失败是硬错误（工具落盘时一定会踩到）。
    let home = ctx.home.clone();
    let probe = home.join(".doctor-probe");
    let home_check = (|| -> std::io::Result<()> {
        std::fs::create_dir_all(&home)?;
        std::fs::write(&probe, b"fcmd")?;
        std::fs::remove_file(&probe)?;
        Ok(())
    })();
    let (home_ok, home_detail) = match home_check {
        Ok(()) => (true, format!("{}（可写）", home.display())),
        Err(err) => (false, format!("{}（{err}）", home.display())),
    };
    checks.push(Check {
        name: "home",
        ok: home_ok,
        detail: home_detail,
    });

    // 4. 配置文件：存在则必须能解析。doctor 自己用「无配置」上下文启动，
    //    所以坏配置也能被报告出来，而不是让 doctor 本身起不来。
    let config_path = fcmd_core::config::path_in(&ctx.home);
    let (config_ok, config_detail) = match fcmd_core::config::load(&ctx.home) {
        Ok(config) => (
            true,
            format!(
                "{}（{}）",
                config_path.display(),
                if config.is_empty() {
                    "未设置"
                } else {
                    "已加载"
                }
            ),
        ),
        Err(err) => (false, err.to_string()),
    };
    checks.push(Check {
        name: "config",
        ok: config_ok,
        detail: config_detail,
    });

    // 4b. 仓库画像：只读检查 $FCMD_HOME/profiles；坏画像显式报告，不静默回退。
    let profile_dir = profiles_dir(&ctx.home);
    let (profiles_ok, profiles_detail) = match ProfileCatalog::load(&ctx.home) {
        Ok(catalog) => (
            true,
            format!(
                "{}（内置 3 个，用户 {} 个）",
                profile_dir.display(),
                catalog.user_count()
            ),
        ),
        Err(err) => (false, err.to_string()),
    };
    checks.push(Check {
        name: "profiles",
        ok: profiles_ok,
        detail: profiles_detail,
    });

    // 5. 解释器：只有 Python 形态才有意义，native 下不出现，避免噪音。
    if runtime::runtime() == Runtime::Python {
        let version = runtime::python_version();
        checks.push(Check {
            name: "python",
            ok: version.is_some(),
            detail: version
                .unwrap_or_else(|| "未报告版本（fcmd-py 未调用 set_python_version）".into()),
        });
    }

    let failed = checks.iter().filter(|check| !check.ok).count();

    if printer.is_json() {
        printer.data(&Report {
            runtime: runtime::runtime().as_str(),
            version: env!("CARGO_PKG_VERSION"),
            checks,
            failed,
        });
    } else {
        printer.line(format!(
            "fcmd {}（{}）",
            env!("CARGO_PKG_VERSION"),
            runtime::runtime().as_str()
        ));
        for check in &checks {
            let line = format!("{:<10} {}", check.name, check.detail);
            if check.ok {
                printer.ok(line);
            } else {
                printer.fail(line);
            }
        }
        if verbosity > 0 {
            printer.detail(verbosity, format!("FCMD_HOME={}", ctx.home.display()));
        }
    }

    if failed > 0 && !args.advisory {
        return Err(FcmdError::precondition(format!(
            "{failed} 项检查未通过；修好环境后重跑 `fcmd doctor`"
        )));
    }
    Ok(())
}
