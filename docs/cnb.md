# CNB 流水线（cnb.cool）

`.cnb.yml` 声明 CNB 侧的 CI 与发布；本文件说明「为什么这样分工」「版本怎么驱动发布」「首次接入要做什么」。
GitHub Actions 的流水线见 `.github/workflows/`，两边互不依赖、也不互相触发。

## 1. 平台分工

| 能力 | 平台 | 产物 |
|---|---|---|
| 质量门禁（文档 / ruff / pyrefly / 测试矩阵） | CNB | 状态检查；不产制品 |
| 发布制品（sdist / wheel / SHA256SUMS / Release 附件） | CNB | 仓库 Release 附件；可选推 CNB PyPI 制品库 |
| 官方 PyPI 发布（OIDC，无长期 token） | GitHub Actions | pypi.org 上的 sdist / wheel |
| Windows / Linux 便携包（fspack，需原生 mingw / gcc） | GitHub Actions | `fcmd-*-windows-*.zip` / `fcmd-*-linux-*.zip` |

CNB 的 Runner 是 Linux 容器，没有 Windows 运行器；fspack 的 Windows 便携包依赖原生 mingw 工具链，
因此便携包继续留在 GitHub Actions，CNB 只负责「跨平台通用」的 sdist / wheel 与 Release 归档。
两个平台都发布同一个版本号，但互不覆盖：CNB 不推 pypi.org，GitHub 不碰 CNB 的 Release。

## 2. 触发矩阵

| 分支 / Tag | 事件 | 流水线 | 说明 |
|---|---|---|---|
| `main` / `develop` | `push` | 质量门禁 + test-3.10 / 3.13 / 3.14 | 3.14 连 slow 一起跑并跑覆盖率门禁，是唯一全量裁判 |
| `main` / `develop` | `pull_request` | 质量门禁 + test-3.13 | PR 只跑快检（`-m "not slow"`），控制等待时间 |
| `main` / `develop` | `web_trigger` | 全量门禁（手动） | 页面「手动触发」用，等同 push 的全量口径 |
| `v*` | `tag_push` | 发布 | 版本一致性 → 构建 → 自检 → 发布 → Release 附件 |

分支键用 glob：`"(main|develop)"` 同时匹配两个分支；`"v*"` 只匹配 `v` 开头的 Tag，其他 Tag 不触发任何流水线。

## 3. 版本驱动发布链路

版本号的唯一来源是 `pyproject.toml`（`.bumpversion.toml` 同步改 `src/fcmd/__init__.py` 并打 `vX.Y.Z` Tag）：

```
make bump [patch|minor|major]
  └─ bump-my-version：改 pyproject + __init__ → commit → tag vX.Y.Z
make push
  └─ 推所有远端（含 --tags）
       └─ CNB tag_push 触发发布流水线
            1. 版本一致性：tag == v{pyproject.version} == __init__.__version__
            2. 发布前快检：3.13 上跑 `-m "not slow"`（Tag 可能指向没走过 push 流水线的 commit）
            3. uv build：dist/*.whl + dist/*.tar.gz
            4. 制品自检：wheel 含 fcmd/cli/main.py、元数据版本正确、入口点 ≥ 100、安装后 __version__ 可读
            5. sha256sum → dist/SHA256SUMS
            6. （可选）twine 上传 CNB PyPI 制品库，--skip-existing 保证重跑幂等
            7. 从 CHANGELOG 抽取本版本小节生成 RELEASE_NOTES.md（超长截断，附完整链接）
            8. git:release 创建 / 更新 Release（先删后建，重跑结果一致）
            9. cnbcool/attachments 上传 wheel / sdist / SHA256SUMS 作为 Release 附件
```

任何一步失败都不会继续往下走：版本不一致会在第一步就红，不会产出错版制品。

## 4. 首次接入要做的三件事

1. **打开仓库自动触发**：仓库「设置 → 云原生构建」勾选「允许自动触发」，否则 `push` / `tag_push` 不会执行 `.cnb.yml`。
2. **（可选）建 CNB PyPI 制品库**：制品库页面新建 PyPI 仓库，把它给出的地址填到 `.cnb.yml` 顶部
   `env.CNB_PYPI_REPO`（形如 `https://pypi.cnb.build/<组织>/<制品库>/-/packages/simple`）。
   留空时该阶段以 `if` 跳过，只做构建 + Release，不影响其余流程。上传凭据用流水线内置的
   `CNB_TOKEN_USER_NAME` / `CNB_TOKEN`，不需要在仓库里存长期 token。
3. **确认 Tag 推送**：`make push` 会 `git push <remote> --tags`。只推分支不推 Tag 时，发布流水线不会触发。

## 5. 维护要点

- **改测试口径只改一处**：`.test-pipeline` 锚点定义四个任务（工具链 / Qt 运行库 / 同步依赖 / 跑测试），
  三个 Python 版本只覆写 `docker.image` 与 `FULL`，避免各版本命令漂移。
- **依赖缓存**：`/root/.cache/uv:copy-on-write` 挂载持久缓存；`.venv` 每次重建，但解析结果走 `uv.lock`（`UV_FROZEN=1`），
  不会出现「CI 悄悄改了锁文件」。
- **Qt 运行库**：容器没有 X / Wayland，测试统一 `QT_QPA_PLATFORM=offscreen`，但 PySide6 仍需要
  `libegl1` / `libxkbcommon-x11-0` 等系统库，缺失会在 import 阶段直接失败。
- **apt 与 uv**：只有质量门禁与测试需要 apt（`make` / `git` / Qt 系统库），先把 Debian 源换成腾讯云镜像再更新索引
  （官方源在 CNB 上实测 3 分钟级）；uv 用 `python -m pip install uv` 装。`gittool` 的用例会真的调用 `git`，slim 镜像里必须装。
- **不要改 `CNB_PYPI_REPO` 之外的发版路径**：官方 PyPI 走 GitHub OIDC，CNB 没有对应 OIDC 绑定，
  两边都推同一版本会造成「谁先到谁赢」的覆盖风险。

## 6. 排错

| 现象 | 原因 | 处理 |
|---|---|---|
| Tag 推送后没有构建 | 仓库未开自动触发 / Tag 不是 `v*` / 只推了分支 | 检查仓库设置与 `git push --tags` |
| 任务刚开始就被杀（`任务超过最大执行时间而被强制关闭：30ms`） | Job `timeout` 默认单位是**毫秒**，写 `30` 等于 30ms | 用带单位的字符串（`45m`），或直接省略（默认 2 小时） |
| 第一步报「版本不一致」 | Tag、pyproject、`__init__` 三者有一处没同步 | 用 `make bump` 重来，不要手工改单个文件 |
| 测试大面积 `Timeout (>30.0s)` / worker crashed，尤其 3.13、3.14 | 容器里 pytest `-n auto` 按宿主机核数（实测 64）起 worker，远超容器配额（8 核 / 16G），超订阅触发 30s 超时与 Qt worker 崩溃；3.14 还因 worker 崩溃损坏 coverage SQLite 数据文件（`no such table: file`）。`--cov` 下会直接 INTERNALERROR | 在 `.cnb.yml` 测试 Stage 的 `env` 里声明 `PYTEST_JOBS: "8"`（顶层 env 只做配置替换、不注入脚本进程），与 Makefile 口径一致；不要改回 `-n auto` |
| pyrefly 报 Windows 专用属性缺失 | 显式 `--python-platform linux` 会按 Linux typeshed 检查 `ctypes.windll` / `subprocess.CREATE_NO_WINDOW` | 代码已用 `cast("Any", ...)` / `getattr(..., 0)` 收敛；新增同类代码也要按平台取属性 |
| 测试报 `ImportError: libglib-2.0.so.0` / `libEGL.so.1` 等 | slim 镜像只有最简系统库，PySide6 需要 GLib / GL / xcb 一整套 | `.qt-runtime` 已按可用性安装 `libglib2.0-0(t64)` + GL/EGL + xcb 依赖 |
| 制品库上传 409 | 同版本已存在且未开「允许覆盖」 | 流水线已用 `--skip-existing`；确需覆盖时在制品库开启覆盖策略 |
| Release 已存在且附件缺失 | `git:release` 默认先删后建 | 重跑流水线会重建 Release 并重新上传附件 |
