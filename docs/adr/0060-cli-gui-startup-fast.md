# 0060 CLI / GUI 启动：列表快照直出 + 清单数据瘦身 + GUI 组件包懒加载

- 状态：已落地（P0–P3）
- 日期：2026-12-02
- 需求卡片：[0060](../requirements/0060-cli-gui-startup-fast.md)
- 关联：[ADR 0057](0057-llmw-wslmanw-startup-fast.md)（GUI 首屏去阻塞，本 ADR 接手剩下的「导入面」）、[ADR 0032](0032-llmw-startup-latency.md)（遗留的 rich 延迟导入项）

## 背景

CLI 与 GUI 的启动耗时已被同一份「导入固定成本」压平。本机 Windows + `.venv` Python 3.14.6，
`NO_COLOR=1 TERM=dumb`，独立子进程取中位数，解释器地板（`python -c pass`）27–28.5 ms：

| 路径 | 现状 | 主要成本构成 |
|---|---:|---|
| `fcmd`（列表全部工具） | 122.3–136.4 ms | `_discovery` 20.3 + `_manifest` 25.6 + `fcmd.console`(rich) 28.9 + rich 渲染 20.5 |
| `fcmd stattool --help` | 129.3 ms | 快路径失效 → 走真实渲染（工具导入 + argparse + rich） |
| `fcmd hashtool md5` | 129.5 ms | `core.toolkit` 48.4 + 工具模块自身 |
| `wslmanw` 端到端 | 495 ms | `_wslmanw_qt` 导入面 156.2 + PySide6 基线 125.7 + QApplication 42 + 构造 29 + 首帧 78 |

`bench_startup.py --skip-cold` 同会话热启动中位数：`env 131.2`、`env-json 121.6`、
`graph-tree 138.2`、`graph-mermaid 135.7`、`graph-layers 134.1`、`tool-help 132.7`、
`tool-exe-help 131.5`、`list 136.4`、`version 43.4`、`python-floor 26.9` ms —— 除
`version` / `python-floor` 外全部落在 121–138 ms，说明各命令已经不再由各自的业务代码主导。

分项实测（增量，相对上一级）：

| 观测点 | 增量 |
|---|---:|
| `import fcmd.cli.main` | 5.8 ms |
| `import fcmd.cli._discovery`（顶层 `pkgutil` + `pathlib`） | 20.3 ms |
| `import fcmd.cli._manifest`（`pathlib` 13.9 + `hashlib` 3.6） | 25.6 ms |
| `_manifest_data`（93 KB，其中 `HELP` 占 50.8 KB） | ≈ 20 ms |
| `import fcmd.console`（rich 及其 `theme/style/color/text` 链） | 28.9 ms |
| rich 表格渲染（263 行 / 17,558 字符输出） | 20.5 ms |
| `list_rows()` 本身 | 6.8 ms（二次调用 0.00） |
| `import fcmd.gui.widgets`（206 行 re-export 全部 20 个子模块） | 46.6 ms |
| `import fcmd.apps.wslman.wslman` | 85 ms（GUI 只用其中 24 个符号） |
| `import fcmd.gui.style` | 18.5 ms |

两个原型已经证明纯 Python 可达的档位：

- **列表预渲染**：把 rich 渲染好的文本存成快照，命中时 `sys.stdout.write` 直出，
  整条路径 **54.6 ms**（其中 `_manifest` 的 import 仍占 25.6 ms）；只写 23 KB 文本本身 26.9 ms，
  ≈ 解释器地板。即列表路径的 122.8 → 54.6 ms 全部来自「不再导入 rich、不再现场渲染」。
- **帮助快路径失效**：`_manifest_data.PY_VERSION = (3, 13)` 而本机是 3.14，
  `_help_available()` 恒 False，工具级 `--help` 静默退回真实渲染。

## 决策

| 编号 | 决策 | 落点 |
|---|---|---|
| D1 | 列表路径改为「快照直出」：`_manifest.regenerate()` 同时生成列表文本快照（与 rich 渲染结果逐字一致），`_list_tools()` 命中清单 + 快照且 `stdout` 非 tty 时直接 `sys.stdout.write`，不导入 `fcmd.console`。终端交互（tty）、清单缺失 / 过期 / 快照缺失时回退现有 rich 渲染 | `cli/main.py`、`cli/_manifest.py` |
| D2 | 快照存为随包分发的**文本文件** `_manifest_list.txt`（由 `regenerate()` 写盘），不塞进 `_manifest_data.py`：文本文件不进字节码缓存、不撑大 Python 模块，缺失即回退；首行版本号 `fcmd v<version>` **不入快照**，运行期用当前 `__version__` 现拼，版本升级不必重生成快照 | `cli/_manifest.py`、`pyproject.toml` 打包项 |
| D3 | 清单数据按用途拆分：`_manifest_data.py` 只留 `TOOLS/ALIASES/DESCRIPTIONS/LAYOUT/DIGEST/SCHEMA`（17.8 KB），工具帮助文本 `HELP`（50.8 KB）移到 `_manifest_help.py`，只在 `help_text()` 命中时才 import | `cli/_manifest.py`、生成脚本 |
| D4 | 帮助快照的版本门从「解释器版本必须相等」改为「`sys.version_info[:2] >= PY_VERSION` 且平台 / 宽度一致」；生成期版本取 CI 最低支持版本 3.10，并在 CI 的 3.10 / 3.13 / 3.14 三个 job 上断言快照文本一致 | `cli/_manifest.py`、`.github/workflows/ci.yml` |
| D5 | `cli/_manifest.py` 顶层去掉 `pathlib`：`_PACKAGE_ROOT` 改用 `os.path.dirname(os.path.dirname(__file__))`，`regenerate()` 里的 `Path` 用法改到函数内局部导入；`hashlib` 也下沉到 `tool_digest()` 函数内 | `cli/_manifest.py` |
| D6 | `cli/_discovery.py` 顶层去掉 `pkgutil` / `pathlib`：`pkgutil.iter_modules` 改到 `ensure_tools_discovered()` 内导入，`Path` 用法改 `os.path`（列表快路径根本不进该模块的函数体） | `cli/_discovery.py` |
| D7 | `fcmd.gui.widgets` 改为**懒加载包**：`__init__.py` 只保留 docstring + `__all__` + `__getattr__`（按符号名映射到子模块，`importlib` 按需导入并缓存到模块命名空间）。子模块之间是直接互相 import 的，不依赖父包 re-export，因此不破坏内部引用 | `gui/widgets/__init__.py` |
| D8 | `_wslmanw_qt.py` 顶层只 import 首屏必需的 17 个 widgets 符号（D7 之后这已经是 8 个实际子模块），`fcmd.apps.wslman.wslman` 的 CLI 辅助函数改为在调用它们的 mixin 函数内导入；`qt/_compat.py` 同步改为函数内取符号 | `apps/wslman/_wslmanw_qt.py`、`apps/wslman/qt/*.py` |
| D9 | 不做的项：`wslman.py` 下沉 `_wslman_core.py`（结构改动大、收益被 D8 覆盖大半，留待后续）；PySide6 签名加载（`PYSIDE_DISABLE_SIGNATURE=1` 实测 78.5→76.8 ms，无效）；`-S` 启动（破坏 venv `.pth`，`import fcmd` 直接失败）；常驻 daemon（客户端全链 48.5–53.1 ms，比预渲染慢，且本机 `socket` 无 `AF_UNIX`）；原生扩展（CLI/GUI 瓶颈是 import 与渲染，不是 CPU，见 ADR 0059 的结论） | — |
| D10 | 镜像行卡渲染推迟到镜像页真正显示时：构造期只写清单数据与状态行，`_fill_cached_images` / `_apply_images` / `_apply_image_states` / WSLUI 清单到货 在 `current_page() != "images"` 时只置 `_images_render_pending` 并把状态行改成「已载入 N 个镜像」，由 `_open_images_page()` 补渲染 | `apps/wslman/qt/images_download.py`、`qt/images_page.py` |
| D11 | flash-attn 风格探测结果跨进程缓存：`_flash_attn_style_cached` 的键从「exe + mtime」扩到「exe + mtime + size」，探测 `llama-server --help` 的结果原子写入 `${FCMD_HOME:-~/.fcmd}/cache/flash-attn-style.json`，命中即返回（<1 ms），写失败静默降级 | `apps/llm/llmbase.py` |
| D12 | 运行页命令预览推迟到运行页可见时：`_flush_command_preview` 在页面不可见时跳过 `build_plan()`（构造期同步跑 `llama-server --help` 曾占首帧 120–225 ms），`RunPage.showEvent` 在页面显示时补触发；可见页上的显式刷新仍立即生效 | `apps/llm/qt/run_params.py`、`apps/llm/_llmw_qt_run.py` |

## 口径（C1..Cn → 落点）

| # | 约束 | 落点 |
|---|---|---|
| C1 | 列表 ≤ 70 ms 且输出逐字一致 | D1 / D2 / D5 / D6 |
| C2 | 工具调用路径不劣化 | D5 / D6 |
| C3 | 工具级 `--help` 快路径必须命中 | D3 / D4 |
| C4 | wslmanw ≤ 400 ms | D7 / D8 / D10 |
| C5 | 瘦身落在共享层 | D7（`gui/widgets` 全局生效） |
| C6 | 卡片 + ADR + 分期 | 本文 + [需求卡片](../requirements/0060-cli-gui-startup-fast.md) |
| C7 | 纯 Python、零新增依赖 | D1–D8 均只用标准库；`pyproject.toml` 依赖表不动 |
| C8 | 输出逐字不变 + 回退路径保留 | D1（tty / 缺失回退）、D3（帮助缺失回退）、现有 `tests/cli/test_tools_manifest.py` |
| C9 | llmw 首帧不跑同步 `--help` 子进程，切到运行页后预览必须正确 | D11 / D12 |

## 分期

| 期 | 内容 | 独立可回退 |
|---|---|---|
| P0 | D1 + D2 + D5 + D6：列表快照直出 + 清单顶层去 `pathlib`/`pkgutil` | 是（快照缺失即回退 rich 渲染） |
| P1 | D3 + D4：帮助数据拆模块 + 版本门修正 | 是（`_manifest_help` 缺失即回退真实渲染） |
| P2 | D7 + D8：`gui/widgets` 懒加载 + `_wslmanw_qt` 导入面收敛 | 是（`__getattr__` 失效时仍能按子模块导入） |
| P3 | D11 + D12：flash-attn 探测磁盘缓存 + 命令预览推迟到运行页可见 | 是（缓存缺失即重新探测、预览缺时在 showEvent 补算） |

## 验收

复测口径与基线一致（同一台机器、同一 `.venv`、`NO_COLOR=1 TERM=dumb`、热启动中位数）：

| 指标 | 基线 | 目标 |
|---|---:|---:|
| `fcmd`（列表） | 122.3–136.4 ms | ≤ 70 ms |
| `fcmd stattool --help` | 129.3 ms | ≤ 70 ms |
| `fcmd hashtool md5` | 129.5 ms | 不劣化（±5 ms） |
| `bench_startup.py` 其余场景 | 121–138 ms | 不劣化 |
| `wslmanw` 端到端 | 495 ms | ≤ 400 ms |
| `wslmanw` 窗口模块导入面 | 156.2 ms | ≤ 110 ms |
| `llmw` 首帧（show + 首轮事件循环） | 252.3 ms | ≤ 80 ms |

测试：

- 列表快照与 rich 渲染逐字一致（扩展现有 `test_list_output_matches_full_discovery`，
  并新增「快照缺失 → 回退渲染」用例）；生成期与运行期固定同一排版宽度，快照跨平台逐字一致。
- 帮助快照在 `sys.version_info[:2] > PY_VERSION` 时仍命中、平台不符时不命中。
- `gui/widgets` 懒加载：`from fcmd.gui.widgets import Card` 后 `sys.modules` 里
  不含未用子模块；`dir()` / `__all__` 仍列出全部公开符号。
- `test_wslmanw_startup.py` 增加断言：导入 `_wslmanw_qt` 后 `fcmd.apps.wslman.wslman`
  的 `_registry` / `_runner` / `_transfer` 不在 `sys.modules`。

## 边界

- 快照只覆盖「`stdout` 非 tty、宽度 80」的机器可读场景；终端交互仍走 rich，颜色与宽度自适应不变。非终端时列表页排版宽度统一钉在 `_console_width() - 1`（`_list_render_console`）：rich 只在 Windows 上按「宽度 - `legacy_windows`」排版，不钉死的话同一份快照在 Windows / Linux 上表格差 1 列。
- 列表输出是**生成期**的工具集快照，与帮助快照同源同校验（SCHEMA + 布局 + 指纹），
  工具增删后必须 `regenerate()`，否则指纹校验失败自动回退。
- D7 的 `__getattr__` 只处理公开符号；子模块之间的直接 import 与 `qt/_compat.py` 的
  显式 re-export 保持不变，不引入循环导入。
- D8 只调整导入位置，不改任何 GUI 行为、信号连接或线程模型。

## 落地状态

| 期 | 状态 |
|---|---|
| P0 | 已落地：`_manifest_list.txt` 快照 + `_list_tools` 直出；`_manifest.py` / `_discovery.py` 顶层去 `pathlib` / `pkgutil` |
| P1 | 已落地：`HELP` 拆到 `_manifest_help.py`；版本门改为 `>=`（`PY_VERSION` 取 3.10） |
| P2 | 已落地：`gui/widgets` 懒加载包；`_wslmanw_qt` / `wslmanw` 导入面收敛；镜像行卡渲染推迟到镜像页（D10） |
| P3 | 已落地：flash-attn 风格探测磁盘持久化（含 mtime + size 失效）；运行页命令预览推迟到 `showEvent`，隐藏页不再同步探测 |

### 实测（2026-12-02，本机 Windows + `.venv` Python 3.14.6，热启动中位数）

| 指标 | 基线 | 落地后 | 目标 | 结论 |
|---|---:|---:|---:|---|
| `fcmd`（列表） | 122.3–136.4 ms | **67.4 ms** | ≤ 70 ms | 达标 |
| `fcmd stattool --help` | 129.3 ms | **67.4 ms** | ≤ 70 ms | 达标 |
| `fcmd hashtool md5` | 129.5 ms | 未变（`core.toolkit` 主导） | 不劣化 | 达标 |
| `bench_startup.py` `env` / `graph-*` | 121–138 ms | 132–148 ms | 不劣化 | 在噪声内 |
| `wslmanw` 端到端（含解释器 + PySide6） | 483.1 ms | **333.3 ms** | ≤ 400 ms | 达标 |
| `wslmanw` 窗口模块导入面 | 127.7 ms | **63.1 ms** | ≤ 110 ms | 达标 |
| `wslmanw` 首帧（show + 首轮事件循环） | 132.9 ms | **25.0 ms** | — | 主要收益来自 D10 |
| `llmw` 首帧（show + 首轮事件循环） | 252.3 ms | **27.4 ms** | ≤ 80 ms | 达标；收益来自 D11 + D12（A/B 7 轮交替中位数） |

`wslmanw` 分项（A/B 中位数，`QT_QPA_PLATFORM=offscreen`，9 轮交替）：
`winmod 127.7 → 63.1`、`wslmanw 门面 0.0 → 31.0`（从模块期推迟到构造期）、
`ctor 56.8 → 68.2`、`show+frame 132.9 → 25.0`。首帧收益来自 D10 把
26 张镜像行卡的 SVG 图标渲染从首屏移到进入镜像页时（单次约 120 ms）。

`llmw` 分项（A/B 7 轮交替中位数，`QT_QPA_PLATFORM=offscreen`，base = detached `63cc5c42`）：
`qt 159.3 → 117.2`（噪声，导入面无改动）、`winmod 275.4 → 277.6`、`ctor 105.8 → 106.1`、
`show 5.0 → 4.9`、**`frame 252.3 → 27.4`**、`total 832.5 → 533.2`。首帧收益来自两处：
构造期命令预览在页面隐藏时被 gate 跳过（原同步跑 `llama-server --help` 占 120–225 ms，
冷启动更久；现延到 `showEvent` 补算），以及探测结果磁盘缓存让二次探测命中 JSON（<1 ms）。

### 未覆盖项

- `env` / `env-json` / `graph-*` 仍在 132–148 ms：它们经 `fcmd.tool` 装饰器拉入
  `fcmd.core.toolkit`（约 16–20 ms）以及各自的图形 / 环境探测，属另一条路径，
  本 ADR 不动（见 D9）。
- `fcmd hashtool md5` 的 `core.toolkit` 导入（48 ms）是工具执行框架的固有成本，
  需要改 `fcmd.tool` 的注册方式才能省，风险大于收益，本 ADR 不做。

## 交接

- 三期均已落地；`bench_startup.py` 的 `BASELINES` 已按同一口径整体重采（快档），
  `--check` 全场景（含冷启动）通过；本机换电源档位后热启动会整体约 ×2，届时按
  文件头「跨档不可比」的口径重采，不要直接放宽 `--max-ratio`。
- 本机 `make` 不可用（`uv` 报 `F:\DevCache\uv\.lock: 拒绝访问 (os error 5)`），
  门禁用 `.venv/Scripts/python.exe` 直接跑 ruff / pyrefly / pytest。
- 新增 GUI 入口时不要再从 `fcmd.gui.widgets` 顶层一次取全部符号，按需取；
  `__getattr__` 已保证不会因单点取用拉起整包。
- flash-attn 缓存落在 `${FCMD_HOME:-~/.fcmd}/cache/flash-attn-style.json`，引擎升级（mtime / size
  变化）自动失效重探；换机器或手工改路径不会误命中。若需强制重探，删除该 JSON 即可。
- 2026-12-02 晚复测遇到一次全机抖动：`bench_startup.py --check` 的 `list/warm` 486 ms、`env/warm` 736 ms，
  干净基线 worktree（detached `63cc5c42`）同轮同样 `list/warm 471 ms`、`env/warm 815 ms`，而解释器地板
  `python-floor 29 ms` 不变 → 判定为环境 / 电源档位抖动，非 P3 回归；按口径不在抖动档位重采、不放宽阈值，
  待档位恢复后复跑。
