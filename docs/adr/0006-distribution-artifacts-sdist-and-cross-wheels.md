# ADR 0006: 分发新增 sdist（源码包）

Status: Implemented
Date: 2026-12-14
Related: `scripts/ci/build-sdist.sh`、[S0002](../specs/0002-distribution.md)、[ADR 0009](0009-cnb-pypi-publishing.md)、[ADR 0011](0011-release-only-on-cnb.md)

> 2026-12-14 修订：wheel 矩阵、构建平台与实机验证已转入 [ADR 0011](0011-release-only-on-cnb.md)，
> 本文只保留 sdist 的决策。

## 背景

P0 只发 wheel：能装，但用户在 PyPI 上看不到包里到底有什么，合规与安全审阅需要源码包。
sdist 还能验证「Python shim + PyO3 壳 + Cargo 源」在同一条构建链上是否自洽，
以及在没有匹配 wheel 的平台上是否还能从源码构建（需要 Rust 工具链，不作为推荐安装路径）。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | 是否产 sdist | 产，用 `maturin sdist`，作为源码审阅与完整性入口 | PyPI 最佳实践；可验证 `uvx --from *.tar.gz` 路径 | 只发 wheel：源码不可审阅；手写 tarball：容易漏文件 | `scripts/ci/build-sdist.sh` |
| D2 | sdist 内容校验 | 构建后必须存在 `LICENSE`、`README.md`、`pyproject.toml`、`Cargo.toml`、`Cargo.lock`、Python shim（`python/fcmd/__init__.py`、`__main__.py`）、`crates/fcmd-py/src/lib.rs` | 少任何一个，用户拿到都不可构建或不可合规 | 只信 maturin：默认包含集随版本变化，必须显式断言 | 同上 |

## 不变量

- **I1 sdist 自包含**：解包后只靠包内文件就能构建，不引用仓库外路径；发布前用
  `uvx --from dist/fcmd-<ver>.tar.gz fcmd --version` 实测。
- **I2 只随 tag 发布**：sdist 在 CNB `release-linux` 的 `tag_push` 里构建，与 Linux wheel 一起上传；
  分支与 PR 不产源码包（ADR 0009 I4、ADR 0011）。
- **I3 文件名不可复用**：PyPI 上 `fcmd-0.1.0`–`0.3.22` 的 sdist 名被一个已删除的旧项目占用，
  不能再用；sdist 从 0.4.0 起才存在。

## 方案

```text
make sdist
  → scripts/ci/build-sdist.sh
  → maturin sdist
  → 校验必需文件
  → dist/fcmd-<ver>.tar.gz
```

脚本先清 `dist/*.tar.gz`：版本号变了以后旧包混在 `dist/` 里会被一起上传。

### 兼容与迁移

sdist 是新增文件，不替换 wheel，也不影响 `uvx fcmd`。0.1.0 / 0.1.1 只有 wheel，
0.4.0 起 PyPI 才有 `fcmd-0.4.0.tar.gz`。

### 边界与例外

- 从 sdist 安装需要 Rust 工具链，不是推荐路径；没有匹配 wheel 时才走这里。
- 体积只记录、不断言：0.4.0 为 31 KB，随 crate 数量变化。
- wheel 的平台、标签与实机验证见 ADR 0011 与 S0002，本文不重复。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| sdist | 构建成功、必需文件齐全 | `scripts/ci/build-sdist.sh` |
| sdist | `uvx --from dist/*.tar.gz fcmd --version`（0.4.0 本地通过） | 发版前手工 |
| 发布 | CNB Release 附件与 PyPI 都有 `.tar.gz` | `docs/releasing.md` §5（人工核对） |

## 分期

| 期 | 内容 | 风险 |
| --- | --- | --- |
| **P1a** | sdist 构建、内容校验、uvx 验证 | 低：已实测通过 |

## 后果

- **正向**：源码可审阅；没有匹配 wheel 的平台有最后退路；构建链自洽性可验证。
- **负向**：0.1.x 因文件名墓碑无法补源码包；sdist 安装需要 Rust，用户成本高。
- **风险与缓解**：手写 tarball 易漏文件——用 maturin 生成并显式断言必需文件。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
| --- | --- | --- | --- | --- |
| P1a | 已落地 | `crates/fcmd-cli/src/tools/repo/release/mod.rs` | `crates/fcmd-cli/src/tools/repo/release/mod.rs`、`docs/releases/v0.4.0.md` | `6da4eb4` |

## 交接（会话结束更新）

- 当前阶段：sdist 已落地，0.4.0 起随 CNB 发版发布
- 已完成：构建脚本、必需文件断言、从 tar.gz 装机验证
- 下一步：无；wheel 矩阵与实机验证见 ADR 0011
- 已知坑：`maturin build` 不清理 `dist/` 会混旧包；PyPI 文件名一旦用过不可复用（即使项目已删除）