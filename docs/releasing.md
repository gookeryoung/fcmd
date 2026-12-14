# 发布指南

> 发版默认由人执行；agent 拿到**当轮明确授权**后，可以打 tag、推送、建 Release 与发布 PyPI
> （见 `.agents/skills/release/SKILL.md`）。本文件是两种角色共用的检查单。

## 0. 一次性配置（首次发版前）

| 事项 | 位置 | 说明 |
| --- | --- | --- |
| 占用 PyPI 名 `fcmd` | pypi.org | 首个版本上传即占名，之后不可改名 |
| 密钥仓库 `gkzhou/secrets` | cnb.cool | Web 端建 `pypi.yml` 写 `PYPI_TOKEN: "pypi-..."`，建议加 `allow_slugs: ["gkzhou/fcmd"]`、`allow_events: ["tag_push"]`；平台禁止 clone/push |
| 给发版流水线加 `imports` | `.cnb.yml` | 已预留 `imports`（当前注释）。确认 `pypi.yml` 存在且 `allow_slugs` 含本仓库后再打开；文件读不到会让 tag 流水线在解析配置时变红 |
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
| 本机 Windows | 手动 | `make wheel` → `uv publish --check-url` 补 `win_amd64` |
| `audit` | 本地 `make audit`（或每周手动） | `cargo audit` 结果 |

仓库只有 CNB 一个远程，发版不经过 GitHub（ADR 0011）。PyPI 上的文件按平台拆分、互不重名：
CNB 发 `manylinux_2_34_x86_64` wheel 与 `.tar.gz`，Windows 机器补 `win_amd64` wheel。
两者读同一个 tag、同一份版本号，`uv publish --check-url` 会跳过已存在的文件，
所以谁先谁后都行，重跑也不会报错。

> 没注入 `PYPI_TOKEN` 时，`publish-pypi` 只打印一段说明就跳过，不会让发版失败。
> 这时 Linux wheel 与 sdist 由 CNB 出 Release，PyPI 侧用本机令牌补发。

> Windows wheel 固定在本机补：
> `uv publish --check-url https://pypi.org/simple/fcmd/ dist/*win_amd64.whl`。

## 5. 发布后核对

- [ ] `uvx fcmd --version` 输出新版本（换一台没装过 fcmd 的机器）；
- [ ] `uvx fcmd doctor` 在 Windows 与 Linux 各跑一次；
- [ ] 发布到 PyPI 后：页面上的文件覆盖 `win_amd64` / `manylinux_2_34_x86_64` / `.tar.gz`（缺哪个写明由哪台机器补发）；
- [ ] `cargo audit` 无未处理告警（`make audit`）；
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

- Windows wheel 依赖 Windows 机器：CNB 只有 `amd64` / `arm64:v8` 节点，没有 Windows 构建机（ADR 0011）；
- CNB 产线产出 `manylinux_2_34`（glibc 2.34+，已按 ADR 0010 定为唯一基线）；Ubuntu 20.04 等老发行版只能从 sdist 构建；
- PyPI 的 sdist：旧项目占用了 0.1.0–0.3.22，这些版本发不了源码包；0.4.0 起恢复（`fcmd-0.4.0.tar.gz` 已上传）；
- aarch64 / musllinux 尚未接入：aarch64 要用 CNB 的 `cnb:arch:arm64:v8` 节点单开流水线，musl 要用 Alpine 镜像；接入后需在对应平台手工装一次；
- 独立二进制的签名与安装器尚未做；
- 密钥仓库的创建与令牌轮换只能在 CNB Web 端完成，无法纳入仓库脚本。