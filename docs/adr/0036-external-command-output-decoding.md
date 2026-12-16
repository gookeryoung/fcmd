# ADR 0036: 外部命令输出的平台感知解码

Status: Implemented
Date: 2026-12-16
Related: `crates/fcmd-core/src/process.rs`、`crates/fcmd-cli/src/tools/gitops.rs`、`crates/fcmd-cli/src/tools/system/taskk.rs`、`crates/fcmd-cli/src/tools/repo/release/`、`crates/fcmd-cli/src/tools/repo/toolchain/checks.rs`、`crates/fcmd-cli/src/tools/builtin/cmd/engine.rs`、[S0001](../specs/0001-cli-contract.md)、[S0005](../specs/0005-tool-contracts-governance.md)、[S0006](../specs/0006-tool-contracts-system.md)、[ADR 0027](0027-portable-machine-output.md)、[ADR 0033](0033-orchestration-data-conditions-retries-exec.md)

## 背景

Windows 中文系统上，`taskkill` / `tasklist` / `netstat` 等本地化系统命令把提示与错误消息按系统 OEM 代码页（CP936 / GBK）写到重定向管道。`fcmd taskk` 终止失败时把 `taskkill` 的 stderr 用 `ProcessOutput::stderr_lossy`（内部 `String::from_utf8_lossy`）按 UTF-8 解码，GBK 字节被替换成 U+FFFD，用户看到：

```text
✗ 进程终止失败：PID 37840（node.exe）：: ûҵ "37840"；...
```

同类调用还散落在 `gitops`（`output_summary` / `lines`）、`release/{mod,build,cnb,git,notes,util}.rs`、`toolchain/checks.rs` 与 `cmd/exec` 的步骤记录：只要外部程序的输出不是合法 UTF-8，错误摘要、发布提示或 JSON 的 `stdout`/`stderr` 就会变成乱码。按 [ADR 0027](0027-portable-machine-output.md) I5，修复不能引入第一方 `unsafe` / WinAPI FFI，也不能通过外部进程修改控制台代码页。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | 解码入口 | 在 `fcmd-core::process` 增加唯一入口 `decode_output(bytes: &[u8]) -> String`；`ProcessOutput::stdout_lossy` / `stderr_lossy` 委托给它；所有原先对子进程输出做 `String::from_utf8_lossy` 的调用改为它 | 一处规则覆盖所有外部命令，后续工具不会各自复制解码逻辑；保留方法名避免无谓 API 改动 | ①只修 `taskk::command_failure_detail`：同类乱码继续留在 git / release / toolchain / cmd exec；②各工具自行解码：规则与代码页探测缓存重复漂移 | `crates/fcmd-core/src/process.rs`、各工具调用点 |
| D2 | 解码顺序 | ①合法 UTF-8 原样返回；②带 UTF-16 BOM（`FF FE` / `FE FF`）按对应字节序解码；③Windows 上非法 UTF-8 字节按系统 OEM 代码页解码；④其他平台或代码页未知时退回 UTF-8 有损解码 | 多数工具链输出 UTF-8，必须先原样保留；Windows 控制台程序重定向时使用 OEM 代码页；UTF-16 BOM 是系统工具（如部分 `reg` / WMIC 场景）的明确信号 | ①总是按 OEM 代码页解：会破坏 UTF-8 输出与中文 UTF-8 工具链输出；②继续 UTF-8 有损：原 bug；③按 ANSI 代码页（ACP）解：cmd 内建命令走 OEMCP，中文系统 ACP/OEMCP 同为 936，其他语言控制台命令仍以 OEMCP 为准 | `crates/fcmd-core/src/process.rs` |
| D3 | 解码库依赖 | 引入 `encoding_rs 0.8`（WHATWG 编码：GBK / Shift_JIS / EUC-KR / Big5 / GB18030 / Windows-125x / IBM866 / UTF-8）与 `yore 2.1`（单字节 DOS OEM 页：437 / 737 / 850 / 852 / 855 / 857 / 860-865 / 869），禁用第一方 `unsafe`，MSRV 1.90 满足（encoding_rs MSRV 1.88） | `encoding_rs` 是 WHATWG 标准实现、纯 Rust、无 `unsafe`，许可证 `(Apache-2.0 OR MIT) AND BSD-3-Clause`；`yore` 零传递依赖、MIT、补齐 `encoding_rs` 不覆盖的 DOS OEM 页；两者不增加启动初始化，只在非 UTF-8 错误路径上工作，release 二进制约增加数百 KB（strip 后由编码表构成） | ①第一方 `unsafe` 调 `MultiByteToWideChar` 或直接引入 `windows-sys`：违反 AGENTS §5.2 与 ADR 0027 I5；②`local-encoding-ng`：间接依赖旧 `winapi 0.3.9`，维护面与 FFI 链更重；③只用 `encoding_rs`：CP437 / CP850 等 DOS 页无映射；④只用 `yore`：不支持 GBK / Big5 等双字节页；⑤`oem_cp`：覆盖全但引入 `phf` 哈希依赖链，体积收益不大；⑥`codepage` 查表：只做编号映射，本仓库可直接写 match，少一个依赖；⑦外调 PowerShell / cscript 转码：每次多进程启动且可能触碰控制台状态 | `Cargo.toml`、`crates/fcmd-core/Cargo.toml`、`crates/fcmd-core/src/process.rs` |
| D4 | Windows 系统 OEM 代码页获取 | 首次遇到非 UTF-8 输出时调用 `reg query HKLM\SYSTEM\CurrentControlSet\Control\Nls\CodePage /v OEMCP`（经 `output_with_timeout`，2 秒超时），解析 `OEMCP REG_SZ <n>`，结果用 `OnceLock<Option<u32>>` 缓存；查询失败退回 UTF-8 有损解码 | 只读注册表值、不修改任何系统状态、无 unsafe / FFI；`reg.exe` 在所有受支持 Windows 上存在；仅错误/本地化输出路径触发一次，常规 UTF-8 命令零额外进程 | ①每次 `chcp`：控制台当前代码页可能被用户改成 65001，且每个进程多一次启动；②`GetOEMCP`：需要 WinAPI / FFI；③从环境变量猜：不存在稳定的 OEMCP 变量；④把代码页写死在编译期 / 配置：跨机器共享 `FCMD_HOME` 会错 | `crates/fcmd-core/src/process.rs` |
| D5 | 覆盖范围与保留边界 | 覆盖所有对子进程 stdout/stderr 的文本解码：`ProcessOutput::stdout_lossy/stderr_lossy`、`gitops`、`release/*`、`toolchain/checks.rs`、`cmd exec` 记录的 `stdout`/`stderr`；不改变文件读取工具（`search` / `csv` / `diff` 等）的严格 UTF-8 / 跳过策略，不改变 `cmd` 占位符与 `when` 条件的严格 UTF-8 校验（原始字节非 UTF-8 仍报 `cmd.step-output-invalid`，保持 ADR 0033 I5），不改变 `stdin` 原始字节透传 | 只修「以前有损解码导致乱码」的路径；严格文本契约与二进制数据流是其它 ADR 已锁定的边界，不借修复扩大行为变化 | ①把文件读取也改成代码页解码：会破坏「非 UTF-8 文件跳过 / 不做有损替换」的既有契约（ADR 0024）；②`cmd` 占位符改为宽松解码：破坏 ADR 0033 I5，并让二进制输出被误当文本传入 argv；③把 `stdin` 改写成重新编码文本：破坏原始字节管道 | `crates/fcmd-cli/src/tools/{gitops.rs,system/taskk.rs,repo/release/*,repo/toolchain/checks.rs,builtin/cmd/engine.rs}` |
| D6 | 验证策略 | 纯函数 `decode_code_page` 做跨平台单元测试（CP936 中文、Windows-1252、CP437、CP866、UTF-16 BOM、有效 UTF-8 原样）；Windows 上测真实 `taskkill` 失败输出无 U+FFFD、系统 OEMCP 可探测；`make check-fast` / `make check` 全绿 | 代码页映射是纯函数，可在 Linux CI 覆盖；真实 `taskkill` 测试在任意语言 Windows 上都能防回归（英文 ASCII 或本地化 OEM 字节均不得出现替换符） | ①只在中文 Windows 手工验证：CI 发现不了回归；②断言固定中文文案：英文 / 其它语言 Windows 会误报 | `crates/fcmd-core/src/process.rs` 测试模块 |

## 不变量

- **I1 UTF-8 原样**：合法 UTF-8 字节必须逐字原样返回，不因系统代码页或 BOM 之外的规则改变任何字符。
- **I2 本地化输出可读**：Windows 上非 UTF-8 字节按系统 OEM 代码页解码；中文 Windows（CP936）的本地化系统命令输出不得出现 U+FFFD 替换符（代码页本身未定义字节除外）。
- **I3 集中唯一**：外部命令文本解码统一走 `fcmd_core::process::decode_output` 或 `ProcessOutput::stdout_lossy/stderr_lossy`；工具模块不得新增直接对子进程输出调用 `String::from_utf8_lossy`。
- **I4 零 unsafe / 不改代码页**：不引入第一方 `unsafe`、不引入 WinAPI / `windows-sys` 直接 FFI、不通过外部进程修改控制台代码页（ADR 0027 I5）。
- **I5 启动开销不退化**：OEM 代码页只在首次需要解码非 UTF-8 输出时查询一次并缓存；UTF-8 路径不额外启动进程。

## 方案

### 解码函数

```text
decode_output(bytes):
  if bytes 是合法 UTF-8: 返回原字符串
  if bytes 以 UTF-16 BOM 开头: 按 BOM 字节序解码
  if Windows 且拿到 OEMCP:
      if OEMCP 在 encoding_rs 表(866/874/932/936/949/950/1250..1258/54936/65001): 用该编码有损解码
      else if OEMCP 在 yore 表(437/737/850/852/855/857/860..865/869): 用该代码页有损解码
  return String::from_utf8_lossy(bytes)
```

`ProcessOutput::stdout_lossy` / `stderr_lossy` 保持原方法名，内部改为调用 `decode_output`；工具侧统一替换 `String::from_utf8_lossy(&output.stdout/stderr)` 为 `decode_output(&output.stdout/stderr)`。

### Windows OEMCP 探测

```text
reg query HKLM\SYSTEM\CurrentControlSet\Control\Nls\CodePage /v OEMCP
    OEMCP    REG_SZ    936
```

- 只为解析 `OEMCP REG_SZ <数字>` 三列；`reg` 输出若带 UTF-16 BOM 先解码，否则按 UTF-8 有损解析（数字与键名为 ASCII）。
- 用 `std::sync::OnceLock<Option<u32>>` 缓存，成功或失败都只探测一次；失败（非 Windows、精简系统没有 `reg`、超时）退回 UTF-8 有损，不影响既有功能。

### 兼容与迁移

- 合法 UTF-8 输出：行为与之前完全一致；Linux / macOS 只多出 UTF-16 BOM 分支，普通文本不变。
- Windows 非 UTF-8 输出：原先的 U+FFFD 乱码变为正确本地化文本（例如 `错误: 没有找到进程 "37840"。`）；退出码、JSON 信封字段名与错误码不变（H5 / H6）。
- 回滚：把调用点改回 `String::from_utf8_lossy` / 从 `ProcessOutput` 移回，并删除 `encoding_rs` / `yore` 依赖即可；不涉及持久化格式。

### 边界与例外

- 未覆盖的代码页（720 / 775 / 858 等少见 DOS 单字节页，或未知代码页值）退回 UTF-8 有损解码；如后续出现真实需求再补表。
- 同一系统上 ACP 与 OEMCP 不同时（例如俄文 Windows ACP 1251 / OEMCP 866），默认按控制台命令使用的 OEMCP 解码；若未来确认某些工具只写 ANSI 代码页，可在 `decode_code_page` 增补 ACP 回退策略，而不改调用点。
- `cmd exec` 的 `stdout`/`stderr` 步骤记录使用平台感知解码；占位符 `{steps.<id>.stdout}`、`stdin` 引用和 `when` 文本条件仍按 ADR 0033 对原始字节严格校验 UTF-8，非 UTF-8 原始字节继续报 `cmd.step-output-invalid`。
- `taskk` 在 Linux 上读 `/proc/<pid>/cmdline` 的 `from_utf8_lossy` 属于内核伪文件路径字节，不是外部命令输出，保持原样。
- `fcmd completions` 的 `from_utf8_lossy` 处理的是 clap 生成的进程内 UTF-8 缓冲，不属于外部命令输出，保持原样。

## 测试清单

| 层 | 覆盖 | 位置 |
|---|---|---|
| 单元 | 合法 UTF-8 原样；CP936 中文错误文本；Windows-1252 / CP437 / CP866；UTF-16 LE/BE BOM；`reg query` 输出解析 | `crates/fcmd-core/src/process.rs` 测试模块 |
| Windows 真实命令 | `taskkill /F /PID <不存在>` 的本地化输出经 `stderr_lossy` 后不含 U+FFFD；系统 OEMCP 可探测 | `crates/fcmd-core/src/process.rs`（`#[cfg(windows)]`） |
| 门禁 | `make check-fast`、`make check` 全绿；clippy `-D warnings`、无 `unsafe` | 仓库门禁 |

## 分期

| 期 | 内容 | 风险 |
|---|---|---|
| **P0** | `decode_output` 与依赖落地；替换全部外部命令输出解码调用点；补单元测试与 ADR / 规格书 | 低：仅错误与本地化输出路径变化，UTF-8 路径不变 |

## 后果

- **正向**：`taskk`、`git` / `release` / `toolchain`、`cmd exec` 的 Windows 本地化输出不再出现乱码；解码规则集中在一处，新增工具默认受益。
- **负向**：`fcmd-core` 增加 `encoding_rs` 与 `yore`（以及 `encoding_rs` 的纯 Rust 辅助依赖）两个直接依赖，编译时间与发布二进制体积小幅增加；Windows 首次遇到非 UTF-8 输出时会启动一次 `reg.exe`（毫秒级，随后缓存）。
- **风险与缓解**：少见代码页未覆盖 → 记录在边界，按需补表；`reg.exe` 不可用 → 退回原 UTF-8 有损行为，不阻塞命令；工具作者再次直接写 `from_utf8_lossy` → 评审按 I3 拦截。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P0 | 已落地 | `crates/fcmd-core/src/process.rs`、`crates/fcmd-core/Cargo.toml`、`Cargo.toml`、`crates/fcmd-cli/src/tools/` | `crates/fcmd-core/src/process.rs` | `9df9355` |

## 交接（会话结束更新）

- 当前阶段：已落地（Implemented）；P0 全部完成
- 已完成：`decode_output` 平台感知解码（UTF-8 原样 / UTF-16 BOM / Windows OEMCP，含 `encoding_rs` + `yore` 解码表与 `reg query` 懒查询缓存）；替换 `ProcessOutput`、`gitops`、`release`、`toolchain`、`cmd exec` 记录的全部外部输出解码；补单元测试与 Windows 真实 `taskkill` 输出测试；同步 S0001 / S0005 / S0006 / README
- 下一步：新工具涉及外部命令输出时统一调用 `fcmd_core::process::decode_output` 或 `ProcessOutput::stdout_lossy/stderr_lossy`，不要直接写 `String::from_utf8_lossy`
- 已知坑：`cmd` 占位符/条件仍严格拒绝非 UTF-8 原始字节；`encoding_rs` 不覆盖 DOS 单字节页，需与 `yore` 配合；`reg query` 不可用时退回 UTF-8 有损解码