# 需求卡片：llmw 无量化仓库的下载引导

- 编号：0062（卡片存 `docs/requirements/0062-llmw-no-quant-download-guidance.md`）
- 来源 / 提出人：用户（本会话提出，2026-12-09）
- 日期：2026-12-09
- 关联 ADR：无（S1，方案并入本卡片）

> 本卡片是**需求原文与约束编号的唯一副本**：ADR 只引用 C1..Cn，不复制原文；需求澄清后先改这里。

## 需求原句（逐字）

> unsloth/qwen4无法下载量化版，看不到选项

（后续澄清：用户点的是 `unsloth/Qwen4-35B-A3B` 权重重仓，该仓库没有任何 GGUF；量化版在
`unsloth/Qwen4-35B-A3B-GGUF`。当时的行为是「没有量化选项就静默整仓下载」，用户既看不到
选项，也可能被拖进上百 GB 的原始权重。）

## 可实施约束（C1..Cn）

| # | 需求句（原文片段） | 可实施约束 | 涉及模块 | 验收方式 |
|---|---|---|---|---|
| C1 | 「看不到选项」 | 仓库没有量化 GGUF 时**不得静默整仓下载**；必须先给出可见提示（说明该仓库只有原始权重）并让用户确认 | `apps/llm/qt/models_jobs.py` | `test_model_download_without_quants_asks_first`（无兄弟仓库：确认 False 不下、确认 True 才整仓） |
| C2 | 「无法下载量化版」 | 纯权重仓库要能一键改去量化版：先探测同名 `-GGUF` 兄弟仓库（存在量化 GGUF 时），提示「量化版在 X，是否改为下载它的量化」，同意后直接进入兄弟仓库的量化选择 | `apps/llm/llmdown.py`（`sibling_gguf_repo`）、`apps/llm/qt/models_jobs.py` | `TestSiblingGgufRepo` 三个用例；`test_model_quant_options_detects_sibling_gguf_repo`；`test_model_download_without_quants_asks_first` 的兄弟分支 |
| C3 | 同上（性能与线程） | 兄弟仓库探测与文件清单同一条后台任务里完成，不在 GUI 线程发起网络请求；显式源失败仍按原口径回退 `auto` | `apps/llm/qt/models_jobs.py`（`_quant_options_work`） | `test_model_quant_options_falls_back_source` 仍断言 `["hf-mirror", "auto"]` |
| C4 | 隐含（不回归） | 有量化选项时行为完全不变：默认「全部文件（整仓）」、可选单个量化、取消不下载 | `apps/llm/qt/models_jobs.py` | 现有 `test_model_download_quant_chooser` 全绿 |
| C5 | 「看不到选项」（同类根因） | `MTP/` 草稿头、`imatrix`、多份 mmproj 不得污染量化选项；本地扫描要识别子目录量化并用与下载选项一致的 `UD-` 标签 | `apps/llm/_llmquant.py`、`apps/llm/llmdown.py`、`apps/llm/qt/models_installed.py` | `test_quant_options_skip_auxiliary_gguf`、`test_quant_options_pick_single_mmproj`、`test_scan_installed_finds_quantized_gguf_in_subdirs` |

## 现状影响面（候选，已核实）

| # | 疑似受影响能力 | 候选位置 | 备注 |
|---|---|---|---|
| 1 | 下载前量化选择 | `apps/llm/qt/models_jobs.py` `_begin_quant_choice` / `_quant_options_work` / `_choose_quant` | 原逻辑：`options` 为空 → 直接 `start_download(files=())` |
| 2 | 量化清单聚合 | `apps/llm/llmdown.py` `quant_options` | `MTP/mtp-…-Q4_K.gguf` 会聚合出假的 `Q4_K` 选项；三份 mmproj 全带 |
| 3 | 本地量化识别 | `apps/llm/qt/models_installed.py` `_scan_installed` | 只 `glob("*.gguf")` 顶层，`UD-Q4_K_XL/` 子目录量化看不到 |
| 4 | 兄弟仓库探测 | 新增 `apps/llm/llmdown.py` `sibling_gguf_repo` | 复用 `fetch_files` + `quant_options`，`auto` 时按源顺序尝试 |
| 5 | 文档 | `README.md`（`llmw` 行下载说明）、`CHANGELOG.md` | 说明无量化仓库的提示与兄弟仓库引导 |

## 未决问题

- [x] 没有量化选项时默认行为？→ 不静默整仓下载，先提示并让用户确认（用户确认「按建议」）。
- [x] 兄弟仓库不存在时怎么办？→ 明确告知「只提供原始权重」，确认后才整仓下载，文案带整仓体积。
- [x] 兄弟仓库探测放哪？→ 与清单读取同一条后台任务（`_quant_options_work`），不阻塞 GUI。

## 卡点

- [x] 每条需求句都有 C 编号约束（无遗漏、无「待定」）
- [x] 未决问题全部有结论，需求方确认
