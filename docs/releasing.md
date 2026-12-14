# 发布指南

> 发版默认由人执行；agent 拿到**当轮明确授权**后，可以打 tag、推送、建 Release 与发布 PyPI
> （见 `.agents/skills/release/SKILL.md`）。本文件是两种角色共用的检查单。

## 0. 一次性配置（首次发版前）

| 事项 | 位置 | 说明 |
| --- | --- | --- |
| 占用 PyPI 名 `fcmd` | pypi.org | 首个版本上传即占名，之后不可改名 |
| 密钥仓库 `gkzhou/secrets` | cnb.cool | Web 端建 `pypi.yml` 写 `PYPI_TOKEN: "pypi-..."`，建议加 `allow_slugs: ["gkzhou/fcmd"]`、`allow_events: ["tag_push"]`；平台禁止 clone/push |
| 给发版流水线加 `imports` | `.cnb.yml` | 已指向上面的 `pypi.yml`；文件读不到会让 tag 流水线变红，打 tag 前先确认它在 |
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

> 打 tag 需要当轮授权；没授权时只提交并推送分支。

## 4. CI 会做什么

| 流水线 | 触发 | 产物 |
| --- | --- | --- |
| `release-linux`（CNB） | `tag_push` | 门禁重跑 → Linux x86_64 `manylinux_2_34` wheel + sdist → `SHA256SUMS.txt` → CNB Release → PyPI（有令牌时；Linux 组 + sdist） |
| `release-wheels`（GitHub） | `v*` tag / 手动 | Windows wheel + aarch64 glibc / x86_64 musl wheel → GitHub Release + PyPI（这三类） |
| `audit`（GitHub） | 每周一 / 依赖变更 / 手动 | `cargo audit` 结果；失败会阻断对应检查 |

PyPI 发布按平台拆分，文件名不重叠：CNB 发 `manylinux_2_34_x86_64` wheel 与 `.tar.gz`，
GitHub 发其余 wheel（`win_amd64` / `manylinux_2_17_aarch64` / `musllinux_1_2_x86_64`）。
两边读同一个 tag、同一份版本号，所以不会出现「PyPI 是 0.2.0、Release 是 0.1.9」。
`uv publish --check-url` 会跳过已存在的文件，因此同一版本可以由两边先后补齐，重跑流水线也不会报错。

> 没注入 `PYPI_TOKEN` 时，`publish-pypi` 只打印一段说明就跳过，不会让发版失败。
> `v0.1.0` 就是这样发出去的：CNB 出了 Release，两个 wheel 由本机用 `PYPI_TOKEN` 补发。

> 没有 GitHub 仓库时，Windows wheel 在本机构建后补发：
> `uv publish --check-url https://pypi.org/simple/fcmd/ dist/*win_amd64.whl`。

## 5. 发布后核对

- [ ] `uvx fcmd --version` 输出新版本（换一台没装过 fcmd 的机器）；
- [ ] `uvx fcmd doctor` 在 Windows 与 Linux 各跑一次；
- [ ] 发布到 PyPI 后：页面上的 wheel 覆盖 `win_amd64` / `manylinux_2_34_x86_64`，条件具备时再加上 `manylinux_2_17_aarch64` / `musllinux_1_2_x86_64` 与 `.tar.gz`（缺少的文件写明由哪台机器补发）；
- [ ] 交叉构建的 aarch64 / musllinux wheel 在对应平台各装一次（CI 只校验标签，不执行）；
- [ ] `cargo audit` 无未处理告警（本地 `make audit` 或 GitHub `audit` 工作流）；
- [ ] 从 sdist 能装起来：`uvx --from ./dist/fcmd-<ver>.tar.gz fcmd --version`（需要 Rust 工具链）；
- [ ] CNB Release 附件含 `SHA256SUMS.txt`、`RELEASE_NOTES.md`、至少一个 `.whl`；
- [ ] `docs/releases/vX.Y.Z.md` 与 tag 一致。

## 6. 回滚

| 场景 | 处理 |
| --- | --- |
| wheel 装不上 / 启动崩溃 | PyPI 上 yank 该版本，发 patch；**不要**覆盖已发布的同版本 |
| 只是文档写错 | 直接改文档，不动版本 |
| 契约破坏性变更出问题 | 回滚代码 + 升 minor 重新发；已在 S0001 承诺的字段不能悄悄删 |

## 7. 已知缺口（P1）

- Windows wheel 依赖 Windows 机器（GitHub Actions `windows-latest` 或本机），CNB 只有 Linux runner；
- CNB 产线产出 `manylinux_2_34`（glibc 2.34+，已按 ADR 0010 定为唯一基线）；Ubuntu 20.04 等老发行版只能从 sdist 构建；
- PyPI 上没有 sdist：`fcmd-0.1.0.tar.gz`、`0.1.1`、`0.1.2` 三个文件名都被一个已删除的历史项目占用，
  PyPI 不允许复用；sdist 只随 CNB Release 提供，换版本号（如 0.2.0）之前不要指望 PyPI 有源码包；
- aarch64 / musllinux wheel 由 x86_64 runner 交叉构建，CI 不执行安装冒烟，首次发版需人工验证；
- 独立二进制的签名与安装器尚未做；
- 密钥仓库的创建与令牌轮换只能在 CNB Web 端完成，无法纳入仓库脚本。