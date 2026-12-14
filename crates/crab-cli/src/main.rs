//! 独立二进制入口。所有逻辑在 `crab_cli::run`，这里只负责把退出码交给进程。

fn main() {
    std::process::exit(crab_cli::run(None));
}
