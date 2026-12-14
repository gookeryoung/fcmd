//! 独立二进制入口。所有逻辑在 `fcmd_cli::run`，这里只负责把退出码交给进程。

fn main() {
    std::process::exit(fcmd_cli::run(None));
}
