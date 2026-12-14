# 发布指南

> 发版是**人工动作**：agent 只准备，不打 tag、不推送、不建 Release、不发布 PyPI
> （见 `.agents/skills/release/SKILL.md`）。本文件是给人看的检查单。

## 0. 一次性配置（首次发版前）

| 事项 | 位置 | 说明 |
| --- | --- | --- |
| 占用 PyPI 名 `crab-cli` | pypi.org | 开发完成、准备首发时再做 |
| 配置 PyPI Trusted Publishing | PyPI → Publishing | 绑定 GitHub 仓库与 `release-wheels.yml`，不存 token |
| 打开 PyPI 发布开关 | 仓库 Settings → Variables | `PUBLISH_PYPI=true`；默认不设，发布 job 直接跳过 |
| 确认 CNB 仓库 slug | `.cnb.yml` | 发布流水线用 `CNB_REPO_SLUG` |
| 许可证 | `Cargo.toml` / `pyproject.toml` | MIT，已就位 |

## 1. 版本与说明

```bash
make bump V=0.2.0     # 只改 [workspace.package].version
make version          # 确认所有 crate 都继承 workspace 版本
```

写 `docs/releases/v0.2.0.md`，三段：

- **包含**：这个版本有什么（用户能感知的能力）；
- **更新**：修了什么、改了什么行为；
- **升级说明**：有无破坏性变更（CLI 契约、退出码、配置字段）。没有就写「无」。

## 2. 门禁

```bash
make check           # fmt + clippy + 单测
make wheel-smoke     # wheel 构建 + uvx / python -m / import
make sdist           # sdist 构建 + 必需文件校验
make doc-lint        # 文档链接、表格、引用
```

全绿再往下。失败项如实写在发布说明里，不要藏。

## 3. 提交与打 tag（人工）

```bash
git add <本次相关路径>
git commit -m "chore(release): v0.2.0"
git tag -a v0.2.0 -m "release v0.2.0"
git push origin main --tags
```

> agent 可以做到「提交 + 推送分支」，但**打 tag 必须由人执行**。

## 4. CI 会做什么

| 流水线 | 触发 | 产物 |
| --- | --- | --- |
| `release-linux`（CNB） | `tag_push` | 门禁重跑 → Linux x86_64 glibc wheel → `SHA256SUMS.txt` → CNB Release |
| `release-wheels`（GitHub） | `v*` tag / 手动 | Windows wheel + Linux aarch64 glibc / x86_64 musl wheel → GitHub Release；PyPI 发布由 `PUBLISH_PYPI=true` 控制，默认关闭 |
| `audit`（GitHub） | 每周一 / 依赖变更 / 手动 | `cargo audit` 结果；失败会阻断对应检查 |

两个平台消费同一个 tag，版本号来自同一个源，所以不会出现「PyPI 是 0.2.0、Release 是 0.1.9」。

## 5. 发布后核对

- [ ] `uvx --from crab-cli crab --version` 输出新版本（换一台没装过 crab 的机器）；
- [ ] `uvx --from crab-cli crab doctor` 在 Windows 与 Linux 各跑一次；
- [ ] 发布到 PyPI 后：页面上的 wheel 覆盖 `win_amd64` / `manylinux_2_17_x86_64` / `manylinux_2_17_aarch64` / `musllinux_1_2_x86_64`，且同时有 `.tar.gz` 源码包；
- [ ] 交叉构建的 aarch64 / musllinux wheel 在对应平台各装一次（CI 只校验标签，不执行）；
- [ ] `cargo audit` 无未处理告警（本地 `make audit` 或 GitHub `audit` 工作流）；
- [ ] 从 sdist 能装起来：`uvx --from ./dist/crab_cli-<ver>.tar.gz crab --version`（需要 Rust 工具链）；
- [ ] CNB Release 附件含 `SHA256SUMS.txt`、`RELEASE_NOTES.md`、至少一个 `.whl`；
- [ ] `docs/releases/vX.Y.Z.md` 与 tag 一致。

## 6. 回滚

| 场景 | 处理 |
| --- | --- |
| wheel 装不上 / 启动崩溃 | PyPI 上 yank 该版本，发 patch；**不要**覆盖已发布的同版本 |
| 只是文档写错 | 直接改文档，不动版本 |
| 契约破坏性变更出问题 | 回滚代码 + 升 minor 重新发；已在 S0001 承诺的字段不能悄悄删 |

## 7. 已知缺口（P1）

- Windows wheel 依赖 GitHub Actions（或本机 Windows）产出，CNB 只有 Linux runner；
- aarch64 / musllinux wheel 由 x86_64 runner 交叉构建，CI 不执行安装冒烟，首次发版需人工验证；
- 独立二进制的签名与安装器尚未做；
- PyPI 发布仍默认关闭，等开发完成后再打开 `PUBLISH_PYPI`。