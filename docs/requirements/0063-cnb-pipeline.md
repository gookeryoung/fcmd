# 需求卡片：CNB 流水线与版本驱动发布

- 编号：0063（卡片存 `docs/requirements/0063-cnb-pipeline.md`）
- 来源 / 提出人：用户（本会话提出，2026-12-09）
- 日期：2026-12-09
- 关联 ADR：无（S1，方案并入本卡片；新增平台流水线，不改现有对外契约与 GitHub 发布路径）

> 本卡片是**需求原文与约束编号的唯一副本**：ADR 只引用 C1..Cn，不复制原文；需求澄清后先改这里。

## 需求原句（逐字）

> 结合最佳实践完善CNB配置，实现更新版本驱动发布制品等

（澄清口径：仓库已配置 CNB 远端 `https://cnb.cool/gkzhou/fcmd`，但根目录没有 `.cnb.yml`；
现有发布只走 GitHub Actions。需求是补齐 CNB 侧配置，并让「版本更新（bump + tag）」驱动制品构建与发布。）

## 可实施约束（C1..Cn）

| # | 需求句（原文片段） | 可实施约束 | 涉及文件 | 验收方式 |
|---|---|---|---|---|
| C1 | 「完善CNB配置」 | 新增 `.cnb.yml`：`main` / `develop` push 跑质量门禁（`make check-docs` + ruff + pyrefly linux） | `.cnb.yml` | 配置文件经 YAML 解析；push 流水线含质量门禁任务 |
| C2 | 同上（测试矩阵） | push 跑 3.10 / 3.13 / 3.14，3.14 连 slow 一起跑并带覆盖率门禁（`--cov`，阈值沿用 `.coveragerc`）；PR 只跑 3.13 快检 | `.cnb.yml` | 4 条 push 流水线、2 条 PR 流水线结构正确 |
| C3 | 「更新版本驱动发布」 | `v*` 的 `tag_push` 触发发布；第一步校验 tag == `v{pyproject.version}` == `__init__.__version__`，不一致直接失败 | `.cnb.yml` | 版本校验脚本对当前 `0.3.20` / `v0.3.20` 通过，改任一处即失败 |
| C4 | 「发布制品」 | 发布流水线产出 sdist + wheel，做结构自检（含 `fcmd/cli/main.py`、元数据版本、入口点 ≥ 100、安装冒烟）并生成 `SHA256SUMS` | `.cnb.yml` | 自检脚本断言覆盖上述四项 |
| C5 | 同上（发布去向） | 可选推送 CNB PyPI 制品库（`CNB_PYPI_REPO` 已配置时执行，`--skip-existing` 幂等）；随后 `git:release` 创建 Release、`cnbcool/attachments` 上传 wheel / sdist / SHA256SUMS | `.cnb.yml` | `if` 保护下未配置时跳过；Release 任务在附件任务之前 |
| C6 | 「最佳实践」 | 只保留一套测试命令（锚点复用）、依赖缓存挂载、`UV_FROZEN=1` 防止 CI 改锁文件、Qt 离屏与系统库显式安装；不重复官方 PyPI 发布，便携包留在 GitHub | `.cnb.yml`、`docs/cnb.md` | 配置与文档一致；文档说明平台分工与排错 |
| C9 | 首跑失败后的修正（2026-12-09） | Job `timeout` 单位是毫秒，禁止裸数字；Linux 平台类型检查必须真正通过（`ctypes.windll` 用 `cast("Any", ...)`、`subprocess.CREATE_NO_WINDOW` 用 `getattr(..., 0)`），保留 `make typecheck-ci` 的跨平台口径；slim 镜像需装齐 PySide6 的系统依赖（含 `libglib-2.0.so.0`，Debian 13 为 t64 包名）与 `git`；清单指纹过期须按 H13 重新生成；Qt 用例不得依赖执行顺序隐式创建 QApplication；pytest 并行度必须固定 `PYTEST_JOBS=8`（容器内 `os.cpu_count()` 是宿主机 64，`-n auto` 会起 64 worker 超订阅，触发 30s 超时、worker 崩溃与 coverage `DataError`） | `.cnb.yml`、`src/fcmd/shared/proc.py`、`tests/shared/test_proc.py`、`tests/conftest.py`、`src/fcmd/cli/_manifest_data.py`、`docs/cnb.md` | `uv run pyrefly check --python-platform linux` 0 errors；CNB 质量门禁与三条测试流水线全部通过 |
| C7 | 「完善」的边界 | 不改 `pyproject.toml` / `.bumpversion.toml` / GitHub workflows 的现有行为；不新增 Python 代码与测试 | 全部 | `git diff` 只含 `.cnb.yml`、`docs/cnb.md`、README 指针、本卡片 |
| C8 | 「发布制品」前的把关 | Tag 可能指向没走过 push 流水线的 commit，发布流水线在构建前必须跑一遍 3.13 快检（`-m "not slow"`） | `.cnb.yml` | 「发布前快检」阶段位于「构建 sdist 与 wheel」之前 |

## 现状影响面（已核实）

| # | 受影响能力 | 位置 | 备注 |
|---|---|---|---|
| 1 | CNB 构建入口 | 新增 `.cnb.yml` | 此前 CNB 远端只有代码托管，无流水线 |
| 2 | 版本号唯一来源 | `pyproject.toml`、`src/fcmd/__init__.py`、`.bumpversion.toml` | 发布前做三方一致性校验，不新增第四处版本副本 |
| 3 | 发布路径 | `.github/workflows/release.yml`（PyPI + 便携包） | 不改动；CNB 只做 Release 与可选 CNB 制品库 |
| 4 | 文档 | 新增 `docs/cnb.md`，README「开发」加指针 | 命令与权限说明集中一处 |

## 未决问题

- [x] CNB 是否承担 Windows 便携包？→ 否，Runner 是 Linux 容器，便携包留在 GitHub Actions。
- [x] 是否在 CNB 推官方 PyPI？→ 否，官方 PyPI 走 GitHub OIDC；CNB 推 CNB 制品库（可选）。
- [x] 制品库地址能否写死？→ 不能，制品库由使用者在页面上创建；用 `CNB_PYPI_REPO` 环境变量开关，空则跳过。

## 卡点

- [x] 每条需求句都有 C 编号约束（无遗漏、无「待定」）
- [x] 未决问题全部有结论
