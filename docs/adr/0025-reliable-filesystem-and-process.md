# ADR 0025: 本地可靠性基线：原子写盘与统一外部命令层

Status: Implemented
Date: 2026-12-16
Related: `crates/fcmd-core/src/fsutil.rs`、`crates/fcmd-core/src/process.rs`、`crates/fcmd-core/src/config.rs`、`crates/fcmd-cli/src/tools/data/csv.rs`、`crates/fcmd-cli/src/tools/repo/adr/mod.rs`、`crates/fcmd-cli/src/tools/repo/release/mod.rs`、`crates/fcmd-cli/src/tools/repo/git.rs`、`crates/fcmd-cli/src/tools/repo/toolchain/mod.rs`、[S0001](../specs/0001-cli-contract.md)

## 背景

已有写盘工具直接调用 `fs::write`：中途失败或崩溃会留下半截文件；编辑配置时按行重写会丢掉 UTF-8 BOM 与 CRLF，CSV 覆盖已有 CRLF 文件也会被静默改成 LF。Windows 上覆盖已打开 / 只读目标时的失败路径也没有统一语义。

外部命令方面，`git`、`release`、`toolchain` 直接使用 `Command::output()`：没有超时，凭据交互或网络卡住会永久挂起；stdin 继承终端时会等待用户输入；Windows 上 `git credential fill` 这类需要写 stdin 的命令则必须单独处理。需要读出 stdout/stderr 时如果不并发读取两条管道，子进程输出较大可能互相堵死。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
| --- | --- | --- | --- | --- | --- |
| D1 | 原子写盘接口 | 在 `fcmd_core::fsutil` 提供 `write_atomic(path, content)`：同目录临时文件 `.name.fcmd-tmp-{pid}-{seq}`，写入后 `sync`；Unix 用 `rename` 原子替换并拷贝原权限；Windows 目标为普通文件时走「目标改备份名 → 临时文件落位 → 删备份」，目标为目录直接失败并清理临时文件 | 同目录 rename 保证同卷原子；临时文件加 pid/序号避免并发冲突；Windows 替换语义显式处理 | ①`fs::write` 直接覆盖：崩溃留半文件；②写到系统临时目录再 rename：跨卷时不是原子操作；③引入第三方原子写 crate：接口很小，无需新增依赖 | `crates/fcmd-core/src/fsutil.rs`、`crates/fcmd-core/src/lib.rs` |
| D2 | 写盘迁移与格式保留 | 迁移 `config` 编辑、`csv` 写表、`adr` 的 init/new、`release` 的状态 / 说明写盘到 `write_atomic`；config 编辑保留 BOM 与 CRLF；CSV 目标已有 CRLF 时输出保留 CRLF | 这些是用户配置与生成产物，最怕半写坏文件；保留既有字节风格避免无意 diff；原子性由 core 一处实现 | ①只迁移 config：CSV / ADR / release 仍可能半写；②统一强制 LF：破坏 Windows 用户文件与既有 diff；③保留直接写盘作为兼容路径：两套行为长期漂移 | `crates/fcmd-core/src/config.rs`、`crates/fcmd-cli/src/tools/data/csv.rs`、`crates/fcmd-cli/src/tools/repo/adr/mod.rs`、`crates/fcmd-cli/src/tools/repo/release/mod.rs` |
| D3 | 外部命令进程层 | 在 `fcmd_core::process` 提供 `ProcessOutput`（`code` / `timed_out` / `stdout` / `stderr`）、`output` / `output_with_timeout` 与 `CommandOutputExt::fcmd_output`；stdin 固定关闭；stdout/stderr 各起线程 `read_to_end`；每 10ms `try_wait` 轮询；默认 300 秒超时，超时 `kill` + `wait` | 关闭 stdin 防交互挂起；双线程读管道防死锁；300 秒兼容慢机构建又避免永久挂起；trait 让现有链式 `Command` 调用最小 diff 迁移 | ①继续裸 `Command::output()`：无超时、无 stdin 关闭；②只加超时不读管道：大输出死锁；③引入 async 运行时：违反 P0 不引入异步运行时与启动预算 | `crates/fcmd-core/src/process.rs`、`crates/fcmd-core/src/lib.rs` |
| D4 | 迁移范围与异常路径 | `git`、`release` 与 `toolchain` 的捕获输出调用迁移到进程层；`git` 失败时对 `timed_out` 给出明确提示并带超时秒数；`release` 的短时间内探针 `.status()` 与需要向 stdin 写入的 `git credential fill`（`spawn` + `wait_with_output`）保留原路径 | 捕获输出是高风险阻塞点；`.status()` 探针本身不读取输出且短命；credential fill 必须保留 stdin 管道，不能套用「stdin 关闭」的通用层 | ①为了统一强改 credential fill：会破坏凭据输入协议；②把所有 `.status()` 都包一层：收益低且可能改变交互命令行为；③只在 git 层加超时：release 的 curl/uv 仍会挂死 | `crates/fcmd-cli/src/tools/repo/git.rs`、`crates/fcmd-cli/src/tools/repo/release/mod.rs`、`crates/fcmd-cli/src/tools/repo/toolchain/mod.rs` |
| D5 | 契约记录 | S0001 增加「写盘与外部命令」小节：整文件改写走同目录临时文件 + 同步落盘 + 原子替换，失败清理临时文件并保留权限 / BOM / 换行；外部命令统一 stdin 关闭、默认 300 秒超时、超时终止并返回可读失败说明 | 用户可观察的可靠性与超时语义属于 CLI 契约的一部分；同轮更新防止规格书漂移 | ①只在代码注释说明：用户与测试无法依赖；②把超时做成全局 CLI 参数：新增契约面且默认值仍需固定 | S0001、`crates/fcmd-core/src/fsutil.rs`、`crates/fcmd-core/src/process.rs` |

## 不变量

- **I1 原子替换**：`write_atomic` 失败时目标文件保持原内容或不存在半截目标；临时文件在同目录且失败清理；成功时权限、BOM、换行风格按调用方口径保留。
- **I2 目标为目录**：`write_atomic` 的目标路径是目录时返回失败，不得删除或改名目录本身，临时文件必须清理。
- **I3 非交互子进程**：`fcmd_core::process` 启动的命令 stdin 为 null，绝不等待终端输入；默认超时 300 秒，超时后子进程被终止且 `timed_out=true`。
- **I4 管道不死锁**：stdout / stderr 同时产生大量输出时仍能完整收集并正常等待退出，不因单管道写满阻塞。
- **I5 超时可诊断**：`git` 超时返回失败（退出 1）且错误文案包含超时说明，不伪装为普通 git 退出码。

## 方案

### 原子写盘

```rust
pub fn write_atomic(path: &Path, content: &[u8]) -> io::Result<()>
```

1. 在目标同目录创建唯一临时文件 `.name.fcmd-tmp-{pid}-{seq}`（`create_new` 防冲突）；
2. 写入全部内容并 `sync_all`，关闭文件；
3. Unix：拷贝已有目标权限（存在时）后 `rename` 临时文件到目标；
4. Windows：目标不存在直接 `rename`；目标是普通文件时先把目标改名为备份，再把临时文件落到目标，最后删除备份；目标是目录时失败并删除临时文件；
5. 任一步失败都清理临时文件（Windows 已改名目标时尽力恢复备份）。

配置编辑保留 BOM 与 CRLF；CSV 在目标已有 CRLF 时转 CRLF 后写盘；ADR 与 release 状态写盘直接调用同一接口。

### 外部命令层

```rust
pub struct ProcessOutput {
    pub code: Option<i32>,
    pub timed_out: bool,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}
```

- `ProcessOutput::success()` 要求未超时且 `code == Some(0)`；
- `stdout_lossy()` / `stderr_lossy()` 只用于错误展示；
- `output(&mut Command)` 使用 `DEFAULT_TIMEOUT`（300 秒）；`output_with_timeout` 允许内部测试用更短超时；
- `CommandOutputExt::fcmd_output()` 是 `Command::output()` 的替换入口；迁移后的 `git` / `release` / `toolchain` 构造 `Command` 后直接链式调用它；
- 超时路径 `kill` 后 `wait` 回收子进程，避免僵尸进程；缺失程序返回 `io::Error`，由调用方映射为前置条件 / 失败。

### 兼容与迁移

- 无 CLI 参数或 JSON 信封变更；写盘结果与成功路径的可见输出保持原样，只有失败 / 并发场景更安全；
- 原直接写盘调用与 `Command::output()` 迁移后行为等价；超时是新增保护，正常命令不会触发；
- 回滚：恢复各调用点为直接 `fs::write` / `Command::output()`，但会退回旧风险，不保留双轨。

### 边界与例外

- 临时文件不承诺跨崩溃自动清理；残留文件以 `.fcmd-tmp-` 标记，后续可手工清理；
- 原子性只保证同目录改名，不承诺多文件事务（多个文件逐个替换，中途失败可能前几个已落盘）；
- 外部命令超时默认 300 秒，长构建若确实超过应显式用 `output_with_timeout` 或在命令侧使用更长时间；
- `release` 的 `.status()` 探针与需要写 stdin 的 `git credential fill` 不走通用层，前者不读输出且短命，后者必须保留 stdin 管道。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| 单元 | `write_atomic` 新建 / 覆盖 / 失败清理 / 目标为目录；config BOM + CRLF 保留；CSV 覆盖已有 CRLF 保留；`ProcessOutput` 捕获、缺失程序、超时终止 | `crates/fcmd-core/src/fsutil.rs`、`crates/fcmd-core/src/process.rs`、`crates/fcmd-core/src/config.rs`、`crates/fcmd-cli/src/tools/data/csv.rs` |
| 单元（迁移后） | git 14 个原有测试适配 `ProcessOutput`；release 30 个单元测试；toolchain 13 个单元测试 | `crates/fcmd-cli/src/tools/repo/git.rs`、`crates/fcmd-cli/src/tools/repo/release/mod.rs`、`crates/fcmd-cli/src/tools/repo/toolchain/mod.rs` |
| 回归 | `make check-fast`、`make test` 全绿 | 仓库门禁 |

## 分期

| 期 | 内容 | 风险 |
| --- | --- | --- |
| **P0** | `write_atomic` 与 config / CSV / ADR / release 迁移，BOM / CRLF 保留 | 低：保留格式与输出，只增强失败路径 |
| **P1** | `process` 层（超时、stdin null、双管道线程）并迁移 git / release / toolchain，S0001 文档更新 | 中：release 与 toolchain 调用点多，需逐一适配 `ProcessOutput` 字段与超时文案 |

## 后果

- **正向**：写配置 / CSV / ADR / release 状态不会因中途失败留下半截文件；外部命令不再无限挂起，凭据交互不会卡住自动化；Windows 与 Unix 失败路径明确。
- **负向**：每次原子写多一次 `sync` 与改名开销（配置 / 产物文件量小可忽略）；超时保护可能打断极慢机器的超长构建（默认 300 秒，必要时显式延长）；代码多了一层 `ProcessOutput` 适配。
- **风险与缓解**：Windows 文件被占用导致替换失败 → 返回错误并清理临时文件，不破坏旧目标；超时 kill 后未回收 → `kill` 后显式 `wait`；格式保留回归 → 单元测试锁 BOM/CRLF。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
| --- | --- | --- | --- | --- |
| P0 | 已落地 | `crates/fcmd-core/src/fsutil.rs`、`crates/fcmd-core/src/config.rs`、`crates/fcmd-cli/src/tools/data/csv.rs`、`crates/fcmd-cli/src/tools/repo/adr/mod.rs`、`crates/fcmd-cli/src/tools/repo/release/mod.rs` | `crates/fcmd-core/src/fsutil.rs`、`crates/fcmd-core/src/config.rs`、`crates/fcmd-cli/src/tools/data/csv.rs` | `8d403ec` |
| P1 | 已落地 | `crates/fcmd-core/src/process.rs`、`crates/fcmd-cli/src/tools/repo/git.rs`、`crates/fcmd-cli/src/tools/repo/release/mod.rs`、`crates/fcmd-cli/src/tools/repo/toolchain/mod.rs` | `crates/fcmd-core/src/process.rs`、`crates/fcmd-cli/src/tools/repo/git.rs`、`crates/fcmd-cli/src/tools/repo/release/mod.rs`、`crates/fcmd-cli/src/tools/repo/toolchain/mod.rs` | `8d403ec` |

## 交接（会话结束更新）

- 当前阶段：P0 / P1 均已落地
- 已完成：原子写盘 core 接口与五处调用迁移；统一进程层与 git / release / toolchain 迁移；S0001 写盘与外部命令契约更新
- 下一步：后续新增写盘工具默认调用 `fcmd_core::fsutil::write_atomic`；新增捕获输出的外部命令默认使用 `fcmd_core::process`，不要把裸 `Command::output()` 再加回来
- 已知坑：需要写 stdin 的 `git credential fill` 与短命 `.status()` 探针保留原路径；Windows 原子替换是「备份改名」而非单次系统调用，失败时依赖清理逻辑；默认超时 300 秒，长构建需显式使用 `output_with_timeout`