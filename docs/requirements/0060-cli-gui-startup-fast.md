# 0060 CLI / GUI 启动耗时：列表路径预渲染 + 导入面瘦身

- 编号：0060
- 来源：用户会话（2026-12-02）
- 日期：2026-12-02
- 关联 ADR：[0060](../adr/0060-cli-gui-startup-fast.md)

## 需求原句

> 请针对减小cli和gui启动时间，包括fcmd等各类cli命令，以及wslmanw等各类gui的启动时间较长，制定需求卡片并推进实施。尽可能使用纯python实现。

## 约束（C1..Cn）

| # | 需求句原文片段 | 可实施约束 | 涉及模块 | 验收方式 |
|---|---|---|---|---|
| C1 | 「减小cli启动时间，包括fcmd等各类cli命令」 | 裸 `fcmd`（列出全部工具）从 122–136 ms 降到 ≤ 70 ms，且输出与现状逐字一致 | `cli/main.py`、`cli/_manifest.py`、`cli/_manifest_data.py` | `bench_startup.py list` 热启动中位数；`test_list_output_matches_full_discovery` |
| C2 | 同上 | 工具调用路径（如 `fcmd hashtool md5`）不因清单改造变慢，且不额外导入未用模块 | `cli/_discovery.py`、`cli/_entry.py` | `bench_startup.py tool-help` / `tool-exe-help` 不劣化 |
| C3 | 同上 | 工具级 `--help` 的固化文本快路径必须在当前解释器上命中（现状因生成期 `PY_VERSION=(3,13)` 与实际 3.14 不符而全部失效，退化为真实渲染 129 ms） | `cli/_manifest.py`、`cli/_manifest_data.py` | `bench_startup.py tool-help` 热启动 ≤ 70 ms |
| C4 | 「wslmanw等各类gui的启动时间较长」 | `wslmanw` 从按下命令到窗口可交互 ≤ 400 ms（现状 495 ms），首帧前不做与首屏无关的导入 | `apps/wslman/_wslmanw_qt.py`、`gui/widgets/__init__.py` | offscreen 分阶段计时；`test_wslmanw_startup.py` 的导入面断言 |
| C5 | 「各类gui」 | 瘦身手段必须落在共享层（`gui/widgets`、`gui/style`），其它 GUI 入口自动受益，不逐个窗口特调 | `gui/` | 至少一个非 wslmanw 的 GUI 入口复测导入面 |
| C6 | 「制定需求卡片并推进实施」 | 卡片 + ADR + 分期（P0/P1/P2/P3），每期独立可回退 | `docs/` | ADR「落地状态」逐期回填 |
| C7 | 「尽可能使用纯python实现」 | 不引入原生扩展、不新增第三方依赖；允许改生成清单的格式与加载方式 | 全部 | `pyproject.toml` 依赖表无新增；无 `*.pyd` |
| C8 | 隐含（兼容） | 列表 / 帮助 / 各命令的**输出逐字不变**；清单缺失、schema 不符、指纹过期时仍能回退全量发现 | `cli/_manifest.py`、`cli/main.py` | 现有 `tests/cli/test_tools_manifest.py` 全绿 |
| C9 | 「wslmanw等各类gui的启动时间较长」 | `llmw` 首帧（show + 首轮事件循环）从 252.3 ms 降到 ≤ 80 ms；隐藏的运行页不做 `build_plan()` 同步探测，切到运行页后预览正确 | `apps/llm/qt/run_params.py`、`apps/llm/_llmw_qt_run.py`、`apps/llm/llmbase.py` | A/B 分阶段计时；`test_command_preview_deferred_until_run_page_shown`、`TestFlashAttnSyntax` 磁盘缓存用例 |
## 现状影响面

| # | 疑似受影响能力 | 候选位置 | 备注 |
|---|---|---|---|
| 1 | 裸 `fcmd` 列表 | `src/fcmd/cli/main.py:142 _list_tools` | rich 渲染 20.5 ms + `fcmd.console` 导入 28.9 ms，合计约占列表路径 40% |
| 2 | 清单加载 | `src/fcmd/cli/_manifest.py:216 load` | 顶层 `pathlib` 13.9 ms + `hashlib` 3.6 ms + `_manifest_data` 93 KB |
| 3 | 帮助快照 | `src/fcmd/cli/_manifest.py:283 _help_available` | 生成期解释器版本硬编码，升级即失效 |
| 4 | 工具发现 | `src/fcmd/cli/_discovery.py` 顶层 `pkgutil` | 列表路径无条件导入，但快路径用不到 |
| 5 | GUI 组件包 | `src/fcmd/gui/widgets/__init__.py`（206 行 re-export） | 任一子模块被导入即拉起全部 20 个 |
| 6 | wslmanw 窗口模块 | `src/fcmd/apps/wslman/_wslmanw_qt.py` | 顶层 156 ms 导入面，其中 `wslman` 85 ms 只有 24 个符号被用到 |
| 7 | 样式链 | `src/fcmd/gui/style/tokens.py` → `gui/theme` → `gui/config` | `gui.style` 单点 18.5 ms |
| 8 | 其它 GUI 入口 | `src/fcmd/apps/*/app.py` | 共用 `fcmd.gui.app.run_window` |
| 9 | 基准与门禁 | `tests/cli/bench_startup.py` | `BASELINES` 为慢档，需按新档位重设 |

## 未决问题

1. **列表预渲染的存储形态**：写进 `_manifest_data.py` 作为字符串常量，还是单独生成 `_manifest_list.txt` 随包分发？前者零 IO、后者不撑大 Python 模块。倾向后者（文本文件 `import` 不解析字节码）。
2. **帮助快照的版本门**：直接去掉 `PY_VERSION` 校验（帮助文本只依赖 argparse 布局，通常跨版本稳定），还是保留校验但把生成期版本改成「3.10+」区间？倾向后者 + 生成脚本在 CI 三个版本上验证一致。
3. **`gui/widgets/__init__.py` 的懒加载兼容性**：`__getattr__` 方案对 `from fcmd.gui.widgets import X` 有效，但对 `isinstance` / `__all__` 遍历 / `dir()` 的行为有细微变化，需要确认无测试依赖。
4. **`wslman.py` 的拆分粒度**：GUI 只用到 24 个符号，是否把这 24 个下沉到 `_wslman_core.py` 由 CLI 与 GUI 共同导入，还是让 GUI 在函数内按需 `from .wslman import ...`？倾向前者，但属于结构改动，风险高。

## 卡点

- 本机 `make` 不可用（`uv` 报 `failed to open file F:\DevCache\uv\.lock: 拒绝访问。 (os error 5)`），门禁需用 `.venv/Scripts/python.exe` 直接调用 ruff / pyrefly / pytest 等价执行。
