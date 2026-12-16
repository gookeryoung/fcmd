# ADR 0011: 发版只走 CNB，Windows wheel 由本机补发

Status: Implemented
Date: 2026-12-14
Related: `.cnb.yml`、`.github/workflows/`、[S0002](../specs/0002-distribution.md)、[ADR 0009](0009-cnb-pypi-publishing.md)、[ADR 0010](0010-glibc-baseline-2-34.md)、[ADR 0022](0022-windows-cross-compile.md)

> 2026-12-16 修订：D2（Windows wheel 由本机补发）、I1 与 I2 中「Windows 必须本机构建」的部分由
> [ADR 0022](0022-windows-cross-compile.md) 取代——Windows wheel 与二进制改由 CNB `release-windows`
> 在 Linux 上交叉编译，并用 Wine 做冒烟；本机不再编译 Windows 产物。其余决策（只走 CNB、不依赖
> GitHub、aarch64 / musllinux 接入、按平台拆校验文件）仍然有效。

## 背景

仓库只有一个远程 `cnb`（`https://cnb.cool/gkzhou/fcmd`），`.github/workflows/release-wheels.yml`
从来没能真正跑过：没有 GitHub 仓库、没有 Trusted Publishing、也没有 `windows-latest` 可用。
它一直以「等接通」的状态留在仓库里，反而让 S0002 和 `docs/releasing.md` 写着一条不存在的产线。

CNB 的官方构建节点只有 `cnb:arch:amd64`（1–64 核）与 `cnb:arch:arm64:v8`（1–16 核），
没有 Windows 节点；而 PyO3 的 `win_amd64` wheel 必须用 MSVC 链接，Linux 上无法产出可靠产物。
换句话说：**除了 Windows wheel，其余都能在 CNB 上做完**。

2026-12-14 用户要求「不通过 GitHub，只通过 CNB 发版」。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | CI 归属 | CNB 是唯一 CI：门禁、Linux x86_64 `manylinux_2_34` wheel、sdist、CNB Release、PyPI 的 Linux 组 | 仓库只有 CNB 远程；CNB 能跑 Rust 与 Python，`tag_push` 已跑通两轮 | 继续维护 GitHub 产线：没有仓库、没人验证，纯负债 | `.cnb.yml` |
| D2 | Windows wheel | 由维护者的 Windows 机器 `make wheel` 后 `uv publish` 补发，不进 CI | CNB 没有 Windows 节点；MSVC 链接不可替代 | Linux 交叉到 `windows-gnu`：PyO3 未验证、要 Windows Python 的 import lib，失败面大 | `scripts/ci/publish-pypi.sh`、`docs/releasing.md` |
| D3 | GitHub 工作流 | 删除 `release-wheels.yml`；`.github/` 只留 `audit.yml` 参考，不参与发版 | 死代码会误导后来者按不存在的产线排期 | 保留并标注「未启用」：仍然占着文档与检索噪音 | `.github/workflows/` |
| D4 | aarch64 / musllinux | P1 再做；aarch64 用 CNB `cnb:arch:arm64:v8` 节点，musl 用 Alpine 镜像自装 Rust | CNB 原生支持 ARM；两者都需要独立流水线与实机验证，不属于本轮 | 在 amd64 上交叉编译：没有 Docker，工具链要自己拼 | `S0002`、`docs/releasing.md` |
| D5 | 文件集合 | 每个 tag：CNB 出 `manylinux_2_34_x86_64.whl` + `.tar.gz` + `SHA256SUMS.txt`；本机出 `win_amd64.whl` | 四个文件互不重名，`uv publish --check-url` 幂等 | 只发 sdist：Windows 用户要装 Rust | `docs/releasing.md` §4/§5 |
| D6 | P1 产物与附件 | aarch64 / musllinux 各开一条 tag 流水线；`release-linux` 建 Release，另两条等它就绪后补附件；校验文件按平台分开 | 三条流水线并行，runner 架构不同、无法共享 workspace；同名附件会在 Release 里互相覆盖 | 塞进 `release-linux` 一条流水线：runner 架构在流水线级别固定，做不到 | `.cnb.yml`、`scripts/ci/wait-release.sh`、`scripts/ci/checksum.sh` |

## 不变量

- **I1 不依赖 GitHub**：推一个 `v*` tag 后，只用 CNB 加一台 Windows 机器就能产出全部承诺文件；
  仓库里不得再出现「等 GitHub 接通」的发布路径。
- **I2 Windows 标签真实**：`win_amd64` wheel 必须在 Windows 上构建并通过 `make wheel-smoke`，
  不得用 Linux 交叉产物或改文件名冒充。

## 方案

### 兼容与迁移

无破坏性变更：已经发布的 0.1.0 / 0.1.1 / 0.4.0 / 0.4.1 文件不受影响。之后的发版不再产生
`manylinux_2_17_*`；`musllinux_*` 与 aarch64 由 P1 恢复（见下）。

### 边界与例外

- Windows 机器不在线时，可以先发 Linux 组与 sdist，Windows wheel 后补——`--check-url` 会跳过已存在文件。
- PyPI 令牌仍走密钥仓库（ADR 0009）；没有令牌时 release 流水线的发布步骤跳过，由本机补发。
- musl 必须在 Alpine 原生构建：在 glibc 主机上用 `musl-gcc` 交叉会把 `libgcc_s` 的 glibc 依赖带进包
  （`readelf` 可见 `libc.so.6` / `ld-linux-x86-64.so.2`），Alpine 装不上。
- P1 的目标标签以 S0002 为准（`manylinux_2_34_aarch64`、`musllinux_1_2_x86_64`）；未在目标平台
  实装前只写「CI 已构建」，不写「已支持」。0.4.2 起两条流水线都在目标平台装包冒烟，口径改为「已发布」。

### P1 实施（2026-12-14）

三条 `tag_push` 流水线并行，产物与附件按平台拆开：

| 流水线 | 构建环境 | 产物 | 附件 |
| --- | --- | --- | --- |
| `release-linux` | `cnb:arch:amd64`（bookworm） | `manylinux_2_34_x86_64` wheel + sdist | `SHA256SUMS.txt`、说明、README |
| `release-aarch64` | `cnb:arch:arm64:v8`（bookworm） | `manylinux_2_34_aarch64` wheel | `SHA256SUMS-aarch64.txt` |
| `release-musllinux` | `alpine:3.20` 原生构建 | `musllinux_1_2_x86_64` wheel | `SHA256SUMS-musllinux.txt` |

- Release 由 `release-linux` 创建；另两条在上传前轮询 `releases/tags/<tag>`（默认最多 30 分钟），
  避免先跑完时上传 404。PyPI 侧三条各自 `--check-url` 补自己那份，文件名不重叠。
- musl 在 Alpine 原生构建：`apk` 装 Python 头文件，`rustup` 固定 1.100.0（Alpine 仓库的 Rust 低于
  MSRV 1.90），dist 走 rsproxy 镜像。绝不在 glibc 主机上 `musl-gcc` 交叉。
- 三条流水线都先跑 `scripts/ci/check-wheel-tag.sh`：标签由构建主机决定，错了不会在构建时报错，
  只会在用户 `pip install` 时变成「找不到匹配版本」，必须当场红。
- 每个平台一份校验文件：同名 `SHA256SUMS.txt` 传进同一个 Release 会互相覆盖，只剩最后一组。
- 首个实跑 `v0.4.2`（`8337bd9`，构建 `cnb-j8i-1k9qgp5h2`）：三条流水线 2m5s 全绿，Release 上传附件 9 个；
  PyPI 四个文件（三个 Linux wheel + sdist），`win_amd64` 由本机补发——本机补发改用
  `uvx twine upload --skip-existing`，因为 `uv publish` 不读 `~/.pypirc`，非交互终端会卡在 token 输入。

## 测试清单

- 手动：`make wheel` + `make wheel-smoke` 在 Windows 上通过；
- 手动：`check-wheel-tag.sh` 在 dist 为空、wheel 多于一个、标签不符时失败；
- CI：`release-linux` 在 tag 上产出 Release，附件含 wheel / sdist / SHA256SUMS；
- CI：首个 tag 跑通 `release-aarch64` 与 `release-musllinux`，附件含本平台 wheel 与校验文件；
- 文档：`make doc-lint` + `make adr-check`。

## 分期

| 期 | 内容 | 风险 |
|---|---|---|
| **P0** | 删 GitHub 发版工作流；CNB 出 Linux 组；Windows 本机补发；文档口径统一 | 低 |
| **P1** | aarch64（CNB arm64 节点）与 musllinux（Alpine）接入；实机验证 | 中 |

## 后果

- **正向**：发版链路只剩一个平台；文档与实际一致；不用维护两套 CI 与两套凭据。
- **负向**：每次发版必须有一台 Windows 机器参与，不能全自动。
- **风险与缓解**：Windows 机器缺失时先发 sdist + Linux wheel，Windows wheel 后补；
  长期可考虑把 Windows 构建放到自托管 runner（CNB 已停止新增接入，暂不可行）。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P0 | 已落地 | `.cnb.yml`、`.github/workflows/`、`docs/releasing.md`、`docs/specs/0002-distribution.md` | `scripts/ci/wheel-smoke.sh` | `feea54c` |
| P1 | 已落地 | `.cnb.yml`、`scripts/ci/build-wheel-musl.sh`、`crates/fcmd-cli/src/tools/repo/release/mod.rs` | `v0.4.2` 三条流水线全绿（`cnb-j8i-1k9qgp5h2`） | `abe8b2d` |

## 交接（会话结束更新）

- 当前阶段：P0、P1 均已落地，0.4.2 为首个三平台全绿的 tag
- 已完成：P1 三条流水线（x86_64 / aarch64 / musllinux）拆开并行；musl 在 Alpine 原生构建；
  Release 附件按平台等待与补传；wheel 标签断言；`v0.4.2` 实跑通过，S0002 状态改为「已发布」
- 下一步：后续 tag 只需看三条流水线是否仍全绿；平台矩阵如需再扩（如 aarch64 musl），按 P2 另起 ADR
- 已知坑：CNB 没有 Windows 节点；`cnb:arch:arm64:v8` 不能和 amd64 共用 workspace 与 target 缓存；
  Alpine 仓库的 Rust 低于 MSRV；三条流水线并行时 Release 可能尚未创建