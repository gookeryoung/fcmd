# ADR 0027: 机器输出的跨平台可移植性：路径分隔符与终端编码

Status: Implemented
Date: 2026-12-16
Related: `crates/fcmd-core/src/output.rs`、`crates/fcmd-cli/src/tools/file/search.rs`、`crates/fcmd-cli/src/tools/file/path.rs`、`crates/fcmd-cli/src/tools/file/which.rs`、[S0001](../specs/0001-cli-contract.md)、[S0003](../specs/0003-tool-contracts-text-data.md)、[S0004](../specs/0004-tool-contracts-dev-files.md)、[S0005](../specs/0005-tool-contracts-governance.md)、[ADR 0012](0012-cli-output-contract.md)

## 背景

当前只有 `search` 通过 `path_key` 把 JSON 与文本输出里的路径统一成正斜杠并剥掉 `./` 前缀；其他工具大量直接调用 `path.display().to_string()`，在 Windows 下输出的 JSON 字符串包含反斜杠（如 `C:\\Dev\\fcmd`、`src\\lib.rs`、`F:\\Dev\\speeda`）。同一份 `--json` 在 Windows 与 Linux 上字节不同，跨平台脚本、快照测试和 agent 路径解析都要写两套分隔符逻辑。

文本模式还有另一个平台差异：人读文本走 `std::io::stdout().write_all(utf8_bytes)`，在旧版 Windows 控制台（默认代码页不是 UTF-8）可能把中文或 ✓ / ✗ 显示成乱码；`--json` 重定向到管道时字节本身是 UTF-8，但终端显示仍受代码页影响。

这个决策要把「机器可消费的输出」和「人读的终端文本」分开处理，并遵守第一方代码不写 unsafe 的约束。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
| --- | --- | --- | --- | --- | --- |
| D1 | 共享路径序列化 | 在 `fcmd_core` 增加唯一路径格式化函数 `machine_path(&Path) -> String`：分隔符统一为 `/`，剥掉相对路径前导 `./`，Windows 盘符保留为 `C:/...`，UNC 保留为 `//server/share/...`，不改变大小写、不做词法消解；所有工具 JSON 中的路径字段统一调用它 | 一处规则避免各工具继续复制 `path_key` / `replace('\\', "/")`；统一输出才能做跨平台快照与脚本；保留 Windows 盘符与 UNC 语义 | ①只在 `search` 规范化：其他工具 JSON 仍不可移植；②直接把文件系统路径改成 `/` 参与计算：会改变 Windows 路径比较语义；③在输出层按正则全局替换：会误伤自由文本与 JSON 转义内容 | `crates/fcmd-core/src/paths.rs`、`crates/fcmd-core/src/lib.rs` |
| D2 | 适用范围：哪些字段算路径 | 规则只看「语义上是路径的 JSON 字符串字段」：输入回显的 `file` / `source` / `root` / `input` / `output`、生成的 `files[]` / `matches[]` / `changes[].from` / `changes[].to` / `checks[].file` / `error.details[].file`、以及 `which[].path` 与 `path` 工具的输出字段；自由文本 `message` / `detail` / `why` / `hint` 不强制改写；文本模式保持各工具现有展示（`search` 已用 `/`） | 路径字段是机器解析对象；自由文本包含 prose 与示例，强改会破坏可读性甚至误改文案；文本模式面向 Windows 人读习惯，保留原生分隔符 | ①连 `message` / `detail` 一起替换：会破坏错误文案与示例；②JSON 与文本都强制 `/`：Windows 用户复制文本路径体验变差；③只改新工具：存量不一致长期存在 | 各 `crates/fcmd-cli/src/tools/` 工具模块、S0003 / S0004 / S0005 |
| D3 | 兼容性与版本 | 路径字段变化只影响 Windows 下的 JSON 值，信封结构与字段名不变；随下个 minor 版本发布，发布说明列出「Windows JSON 路径分隔符统一为 `/`」；同轮更新 S0001 与三份工具规格示例 | 半兼容变更需要显式告知；信封 ABI 未变（H5 / H6），不需要新退出码；跨平台消费者获得稳定输入 | ①保留反斜杠并新增 `path_posix` 字段：既有字段继续不可移植且双字段膨胀；②直接在大版本前静默改：Windows 脚本字符串比较会意外失效；③永远不统一：跨平台机器输出目标无法达成 | S0001、S0003、S0004、S0005、README |
| D4 | Windows 控制台编码 | 不修改控制台代码页，不引入 WinAPI / `windows-sys` 直接 FFI（第一方代码保持零 unsafe，避免启动期副作用）；契约只承诺：`--json` 与重定向到管道 / 文件的输出始终是纯 UTF-8 字节，人读文本的终端显示遵循终端自身的 UTF-8 设置；文档建议 Windows 用户使用 Windows Terminal 或在旧控制台先 `chcp 65001` | 机器输出由字节契约保证，跨平台消费方主要走管道 / JSON；`SetConsoleOutputCP` 需要在第一方 crate 写 unsafe 或引入 FFI 薄层，代价大于收益且改全局控制台状态 | ①第一方写 unsafe 调 `SetConsoleOutputCP`：违反 `AGENTS.md` §5.2 零 unsafe 约束，需要单独破例提案；②每次启动 `cmd /c chcp 65001`：多进程启动开销且污染控制台状态；③依赖 `anstream` 解决：其 Wincon 只处理 ANSI 颜色，不负责代码页转码 | `docs/development.md`、`crates/fcmd-core/src/output.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs` |
| D5 | 验证方式 | 路径规则做纯单元测试（Windows 风格字符串、`./`、盘符、UNC、中文路径）；E2E 在 Windows 上断言关键工具 `--json` 路径字段不含反斜杠；编码断言写入管道后的字节是合法 UTF-8 且无 BOM | 路径规则是纯函数可覆盖边界；E2E 锁住真正对外输出；字节级断言避免依赖终端模拟器 | ①只测 Linux：Windows 反斜杠回归发现不了；②用 Windows 控制台截图验证：不可自动化且不稳定 | `crates/fcmd-core/src/paths.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs` |

## 不变量

- **I1 路径字段无歧义**：任一工具 `--json` 输出中的路径字段统一使用 `/`，相对路径无前导 `./`；Windows 盘符与 UNC 前缀语义不变。
- **I2 语义不变**：格式化只发生在输出边界，文件系统访问、路径比较、`path` 工具的词法计算仍使用平台 `Path`；不得因展示改写改变计算结果。
- **I3 信封不变**：不新增退出码，不改变信封字段名与成功 / 失败结构；非路径自由文本不被路径格式化改写。
- **I4 编码边界**：`--json` 及重定向输出永远是合法 UTF-8 字节流；不写 BOM；不因 Windows 控制台代码页改变 JSON 内容。
- **I5 零 unsafe**：实现与测试不引入第一方 `unsafe` 代码；不通过外部进程修改控制台代码页。

## 方案

### 路径格式化规则

| 输入（Windows） | `machine_path` 输出 |
| --- | --- |
| `src\lib\main.rs` | `src/lib/main.rs` |
| `.\src\main.rs` | `src/main.rs` |
| `C:\Dev\fcmd` | `C:/Dev/fcmd` |
| `\\server\share\dir` | `//server/share/dir` |
| `./docs/adr` | `docs/adr` |

函数只做分隔符替换与相对路径前导 `./` 剥除；不折叠 `..`、不解析符号链接、不改变大小写。对已经是 `/` 的输入幂等。

### 迁移顺序

1. P0 在 `fcmd_core` 落地 `machine_path` 与单元测试；
2. 逐工具替换 JSON 字段生成逻辑，优先数据 / 文件 / 治理高频工具：`search`、`path`、`which`、`hash`、`json`、`toml`、`yaml`、`csv`、`rename`、`diff`、`adr`、`check`、`release`、`toolchain`、`doctor`、`config` 等；
3. 同步更新 S0003 / S0004 / S0005 的 JSON 示例与说明，S0001 增加输出路径约定；
4. 不改变文本模式（`search` 保持已是 `/` 的现有行为），不新增 CLI 参数。

### Windows 终端编码

- `--json` 与管道输出：原始 UTF-8 字节，消费方按 UTF-8 解码；
- 文本模式：继续通过现有 `Printer` 写 UTF-8；在 Windows Terminal / 已启用 UTF-8 的旧控制台正常显示；
- 文档明确旧控制台的 `chcp 65001` 使用说明，不在运行时偷偷更改代码页。

### 兼容与迁移

- Windows 消费者如果按字面比较含 `\\` 的路径，需要改用 `/` 比较或对返回值做本地规范化；发布说明在 minor 版本中标明；
- UNIX 与已重定向到管道的 JSON 输出不变；
- 回滚：把各工具字段重新改为 `display().to_string()`，新 helper 可保留不影响其他代码。

### 边界与例外

- `path` 工具的 `parts` 仍表达路径组件语义，但作为 JSON 输出时组件同样使用 `/` 规则；`anchor` 在 Windows 下为 `C:/`；
- `which` 的 `path` 会变成 `C:/Program Files/Git/cmd/git.EXE` 形态，Windows API 与常见 shell 均可接受；
- `message`、`detail`、`why`、`hint` 等自由文本不保证无 `\\`，消费者不得把错误文案当路径解析；
- 终端控制台乱码不属于 JSON 契约缺陷，旧控制台按文档设置 UTF-8。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| 单元 | `machine_path` 的分隔符、`./`、盘符、UNC、中文、幂等与空路径边界 | `crates/fcmd-core/src/paths.rs` |
| CLI E2E | Windows 下关键工具 `--json` 的路径字段不含反斜杠；文本输出与旧断言兼容；管道输出为合法 UTF-8 | `crates/fcmd-cli/tests/cli_e2e/main.rs` |
| 文档 | S0001 / S0003 / S0004 / S0005 JSON 示例全部体现 `/` 与说明 | `make doc-lint`、`make check-fast` |

## 分期

| 期 | 内容 | 风险 |
| --- | --- | --- |
| **P0** | `fcmd_core::paths::machine_path` 与单元测试；迁移所有 JSON 路径字段；更新规格与 E2E | 中：涉及工具多，需逐项核对字段归属并防止误改自由文本 |
| **P1** | Windows 控制台 UTF-8 使用说明与文档回归；管道编码测试 | 低：只涉及文档与断言，不改运行时 |

## 后果

- **正向**：同一份 `--json` 在 Windows / Linux 上路径形态一致，跨平台脚本与快照稳定；实现集中在一个 helper，后续工具不会各自复制。
- **负向**：Windows JSON 路径分隔符变化会让按字面比较旧输出的脚本需要适配；`which.path` 与 `path` 工具输出形态变化需要用户知晓。
- **风险与缓解**：误改自由文本 → 只对显式路径字段调用 helper，评审与测试双查；旧控制台显示问题 → 文档引导，机器输出以字节契约为准；忘记新工具 → PR 评审按 S0001 检查 JSON 路径字段。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
| --- | --- | --- | --- | --- |
| P0 | 已落地 | `crates/fcmd-core/src/paths.rs`、`crates/fcmd-core/src/lib.rs`、`crates/fcmd-cli/src/tools/`（hash / wc / json / text / toml / yaml / which / search / path / csv / rename / adr / check / toolchain / release / git / config）、`docs/specs/0001-cli-contract.md`、`docs/specs/0003-tool-contracts-text-data.md`、`docs/specs/0004-tool-contracts-dev-files.md`、`docs/specs/0005-tool-contracts-governance.md` | `crates/fcmd-core/src/paths.rs`（7 个单元测试）、`crates/fcmd-cli/tests/cli_e2e/main.rs`（机器路径 3 个 E2E） | `dca95ce` |
| P1 | 已落地 | `docs/specs/0001-cli-contract.md`、`docs/development.md`、`README.md` | `crates/fcmd-cli/tests/cli_e2e/main.rs`（`json_output_is_utf8_without_bom`） | `dca95ce` |

## 交接（会话结束更新）

- 当前阶段：已落地（Implemented）；P0 与 P1 全部完成（2026-12-16 用户确认启动）
- 已完成：`machine_path` 与 7 个单测；全部工具 JSON 路径字段迁移（`diff` 目录差异原已归一、文件 diff 正文与 `doctor.detail` 属自由文本不改）；S0001 / S0003 / S0004 / S0005 同步路径与编码约定；4 个 E2E（文件类工具、path/config、目录类工具、UTF-8 无 BOM 管道）；README 与 `docs/development.md` 补 Windows 提示
- 下一步：发布时在 minor release notes 写明「Windows 下 `--json` 路径分隔符统一为 `/`」；后续新增工具的 JSON 路径字段必须调用 `fcmd_core::paths::machine_path`
- 已知坑：不能全局替换 JSON 字符串，只能对语义为路径的字段调用 helper；第一方不得写 unsafe 调用 WinAPI；文本模式保留各工具现有平台显示，不要一并改成 `/`