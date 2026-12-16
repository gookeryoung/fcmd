# ADR 0009: PyPI 发布并入 CNB 发版流水线

Status: Implemented
Date: 2026-12-14
Related: `.cnb.yml`、`scripts/ci/publish-pypi.sh`、`scripts/ci/build-sdist.sh`、`.github/workflows/release-wheels.yml`、[S0002](../specs/0002-distribution.md)、[ADR 0001](0001-toolkit-architecture-and-distribution.md)、[ADR 0003](0003-license-platform-and-pypi-timing.md)、[ADR 0006](0006-distribution-artifacts-sdist-and-cross-wheels.md)、[ADR 0022](0022-windows-cross-compile.md)

> 2026-12-16 修订：D1 与边界中「`win_amd64` 由维护者的 Windows 机器补发、CNB 不产 Windows 产物」
> 已由 [ADR 0022](0022-windows-cross-compile.md) 取代；Windows 产物现由 CNB `release-windows` 交叉编译并
> 挂到 Release。其余决策（PyPI 凭据走密钥仓库、`--check-url` 幂等、缺令牌行为）仍然有效。

## 背景

分发链路本来就在 CNB：门禁、Linux wheel、校验、CNB Release 都由 `tag_push` 的 `release-linux`
流水线完成。唯独 PyPI 发布一直留在 GitHub（[ADR 0001](0001-toolkit-architecture-and-distribution.md) 原 D8、
[ADR 0003](0003-license-platform-and-pypi-timing.md) D4）：要求 GitHub 仓库、Trusted Publishing 与
`PUBLISH_PYPI` 仓库变量三件套齐备。

首次发版前用户要求「CNB 配置 PyPI 制品发布并实施首次发布」。项目主仓在 CNB，为一次上传再维护第二个
平台的 OIDC 绑定并不划算；而 CNB 恰好有能力在 tag 上完成发布，只需要解决凭据与产物边界。

两条平台事实决定了方案形状：

- **CNB 只有 Linux runner**：PyO3 产物平台原生，Windows wheel 必须在 Windows 上构建，CNB 产不出。
- **CNB 没有仓库级环境变量**：密钥只能放「密钥仓库」，通过 `imports` 注入；密钥仓库禁止 clone/push，
  只能在 Web 端编辑，且可由 `allow_*` 限定被哪条流水线、哪个事件引用。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | 发布职责 | 按平台拆分：CNB 发 `manylinux_2_34_x86_64` wheel + `fcmd-<ver>.tar.gz`；`win_amd64` 由维护者的 Windows 机器补发（GitHub 已退出，见 [ADR 0011](0011-release-only-on-cnb.md)） | 谁构建谁发布，文件集合不重叠，同一版本可由两边补齐 | 只让 CNB 发：Windows 用户没有可用 wheel，而 CNB 无 Windows 节点；只让 GitHub 发：主仓在 CNB，发布被第二个平台卡住 | `.cnb.yml` |
| D2 | 凭据 | PyPI API token 存 CNB 密钥仓库，`imports` 注入 `PYPI_TOKEN`；不用 Trusted Publishing | CNB 不支持 PyPI 的 OIDC 信任发布；密钥仓库是平台唯一的受审计入口（禁止本地 clone、Web 编辑、可限 `allow_events: tag_push`） | 令牌写进 `.cnb.yml`：违反 H9；每次手工上传：不可复现，也无法审计 | `.cnb.yml`、`scripts/ci/publish-pypi.sh` |
| D3 | 幂等 | `uv publish --check-url https://pypi.org/simple/fcmd/`，已存在的文件自动跳过 | 同一版本可由不同机器分次补齐（先 CNB 后本机，或反之），重跑流水线不会报错 | 直接 `uv publish`：第二个发布者必然 400/403；自己查 index 比对：多一层易错逻辑 | `scripts/ci/publish-pypi.sh` |
| D4 | 缺令牌行为 | 打印说明并跳过（`exit 0`），不把发版拖红 | 密钥仓库只能由账号本人在 Web 建，配置可能晚于代码；发版记录不该被发布步骤连坐 | 缺令牌即失败：首次配置期每次 tag 都红；静默跳过：没人知道没发布 | `scripts/ci/publish-pypi.sh` |
| D5 | 触发面 | 只有 `tag_push` 的 `release-linux` 发布；PR 与分支 push 永不发布 | 发布必须绑定版本；PR 在 CNB 属于不可信事件 | push 即发：每次合并都占掉一个版本号 | `.cnb.yml` |
| D6 | 发布说明 | 复用 `docs/releases/<tag>.md`，同一份文件既作 CNB Release 描述，也随 sdist 进入索引 | 一份说明两处用，不会出现「Release 有、PyPI 没有」 | 自动生成 changelog：当前提交量不值得引入解析器 | `scripts/ci/release-notes.sh` |

## 不变量

- **I1 版本唯一源**：tag 名与 `Cargo.toml` 的 `[workspace.package].version` 一致，由发版前的 gate 校验（H11）。
- **I2 凭据不入库**：仓库里只出现 `$PYPI_TOKEN` 这个变量名，任何文件都不出现令牌值（H9）。
- **I3 可重入**：同一 tag 重跑流水线不产生错误；已发布的文件被 `--check-url` 跳过。
- **I4 发布只在 tag**：PR 与分支 push 的流水线没有 publish 步骤。
- **I5 文件名不重叠**：任一文件名只由一个平台发布，两边都跑时不会互相覆盖。

## 方案

### 流水线位置

`release-linux` 在原有阶段后追加两步，顺序如下：

```text
gate → wheel（manylinux x86_64）→ sdist → checksum → release-notes
     → create-release → upload-release-assets → verify-release-assets
     → publish-pypi
```

PyPI 放在最后：CNB Release 已经建好、附件已回查，即使发布失败也不会丢发版记录，
但流水线会变红提醒处理。

### 一次性配置（人工，约 3 分钟）

1. 复用已有的密钥仓库 `gkzhou/secrets`（也可另建）。
2. 在 Web 端新建 `pypi.yml`：

   ```yaml
   PYPI_TOKEN: "pypi-..."
   # 可选：限定只有本仓库的 tag 流水线能读
   allow_slugs: ["gkzhou/fcmd"]
   allow_events: ["tag_push"]
   ```

3. 在 `.cnb.yml` 的 `release-linux` 流水线加一行：

   ```yaml
   imports: https://cnb.cool/gkzhou/secrets/-/blob/main/pypi.yml
   ```

4. 推 `v*` tag。没配令牌时日志里会出现 `[跳过] 未注入 PYPI_TOKEN`，发版其余步骤照常；
   但文件读不到（不存在 / 无权限）会让流水线在解析配置时就失败。

### 首次发布（v0.1.0）

- CNB 构建并发布 `manylinux_2_34_x86_64` wheel 与 sdist；
- Windows 机器补发 `win_amd64` wheel，靠 `--check-url` 与 CNB 互补；
- 实际结果：两个 wheel 都上了 PyPI；sdist 被 PyPI 拒绝——`fcmd-0.1.0.tar.gz` 这个文件名曾被一个
  已删除的历史项目使用，PyPI 不允许复用（见「实施结果」）。

### 兼容与迁移

不改包名、版本号与安装方式，`uvx fcmd` / `pip install fcmd` 的目标不变。
已发布文件不可覆盖：出错只能 yank 后发 patch。

### 边界与例外

- Windows wheel 由维护者的 Windows 机器 `make wheel` + `uv publish` 补发（ADR 0011）；CNB 不产 Windows 产物，这是平台边界，不是遗漏。
- 首次发版前不在 TestPyPI 演练——`--check-url` 对真实索引只读检查，发布失败会在流水线里明确报错。
- 令牌轮换：在密钥仓库 Web 端改文件内容即可，引用方无需改配置。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| 跳过路径 | 无 `PYPI_TOKEN` 时 `exit 0` 且打印说明 | 本地 `sh scripts/ci/publish-pypi.sh` |
| 幂等 | 已存在的文件被跳过、不报错 | 重跑 `release-linux` 或用 `--check-url` 本地重发 |
| 触发面 | PR / push 流水线没有 publish 步骤 | `.cnb.yml` 人工核对 |
| 产物 | wheel 与 sdist 都在 CNB Release 附件 | `scripts/ci/verify-release-assets.sh` |
| 安装 | 干净环境 `uvx fcmd --version`、`python -m fcmd` | 人工（发布后核对） |

## 分期

| 期 | 内容 | 风险 |
|---|---|---|
| **P0** | CNB 发布 Linux 组 + sdist；首次发版 0.1.0；令牌走密钥仓库 | 中：首次发布不可撤回，需先自检产物与元数据 |

## 后果

- **正向**：发布与门禁、构建、Release 在同一平台完成，一个 tag 全链路可追溯；不再依赖 GitHub 的 OIDC 配置。
- **负向**：多一处人工配置（密钥仓库）与一个平台边界（Windows wheel）；首次发版必须记住本机补发。
- **风险与缓解**：令牌泄漏——密钥仓库禁止 clone/push、可限 `allow_events: tag_push`，轮换只改一处；
  误发版本——发布只在 tag，且 gate 会校验 tag 与版本一致。

## 实施结果（2026-12-14，v0.1.0）

| 项 | 结果 |
| --- | --- |
| CNB 发版流水线 | 通过：门禁 → `manylinux_2_34_x86_64` wheel + sdist → SHA256SUMS → CNB Release（附件含 wheel、sdist、校验文件、发布说明） |
| 0.4.0 复验 | tag `v0.4.0` 一次跑通；`imports` 指向的 `gkzhou/secrets/pypi.yml` 尚未就绪，配置解析阶段失败，关掉 imports 重打 tag 后正常。密钥文件补齐前，PyPI 仍由本机补发 |
| PyPI wheel | `fcmd-0.1.0-cp310-abi3-win_amd64.whl` 与 `fcmd-0.1.0-cp310-abi3-manylinux_2_34_x86_64.whl` 均已上传 |
| PyPI sdist | 0.1.0–0.3.22 的 sdist 文件名全被一个已删除的旧项目占用（它 2026-07-13 至 2026-12-09 发过 39 个版本）；0.4.0 起恢复，`fcmd-0.4.0.tar.gz` 已上传 |
| CNB 内发布步骤 | 因密钥仓库未配置，按设计跳过（打印提示，不阻塞发版）；令牌配置后重跑 tag 流水线即可补齐 |
| glibc 基线 | CNB 直连 bookworm 构建，实际标签 `manylinux_2_34`；已按 [ADR 0010](0010-glibc-baseline-2-34.md) 把 2.34 定为唯一基线，GitHub 的 2.17 x86_64 目标已删除 |

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P0 | 已落地 | `.cnb.yml`、`crates/fcmd-cli/src/tools/repo/release/mod.rs` | `crates/fcmd-cli/src/tools/repo/release/mod.rs` | `942dcf4` |

## 交接（会话结束更新）

- 当前阶段：P0 已落地并启用自动发布
- 已完成：release 流水线增加 sdist 与 PyPI 发布步骤；缺令牌时跳过；`imports` 已打开；
  0.4.1 由 CNB 自动发布 `manylinux_2_34_x86_64` wheel + `fcmd-0.4.1.tar.gz`，
  SHA256 与 Release 附件一致；`win_amd64` 由本机补发
- 下一步：aarch64 / musllinux wheel 已由 ADR 0011 的 P1 接入（`release-aarch64` / `release-musllinux`），
  待首个 tag 实跑验证
- 已知坑：密钥仓库只能在 Web 建（Git 禁 clone/push）；PyPI 文件名一旦用过（即使删除）不可复用；
  CNB 直连构建的 glibc 基线是 2.34，不是 2.17