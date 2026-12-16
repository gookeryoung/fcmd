# ADR 0021: PyPI 单点写入：CI 只出 Release 附件

Status: Implemented
Date: 2026-12-15
Related: `.cnb.yml`（四条 tag 流水线）、`crates/fcmd-cli/src/tools/repo/release/mod.rs`、[ADR 0011](0011-release-only-on-cnb.md)、[ADR 0016](0016-release-command.md)、[ADR 0022](0022-windows-cross-compile.md)、[S0005](../specs/0005-tool-contracts-governance.md)

> 2026-12-16 修订：Windows 产物改由 CNB `release-windows` 交叉编译（[ADR 0022](0022-windows-cross-compile.md)）。
> 本文中「本机是唯一能产 Windows wheel 的地方」「本机补发 / 上传 Windows 附件，无凭据时只补 Release 附件」
> 的论据与流程图已被取代：四条流水线只出 Release 附件，本机 `--publish` 只等 15 个附件齐 → 取回 11 个文件
> 校验 → 一次性写 PyPI，不再构建、签名或上传 Release 附件。单点写入、15 附件齐全、无凭据跳过等决策不变。

## 背景

发版分成四块：三条 CNB tag 流水线（linux x86_64 / aarch64 / musllinux）各自构建并**立即**把本平台的文件推到 PyPI，
本机再补 Windows wheel。这个「谁先跑完谁先发」的形状有个结构性后果：

- **一个版本可以被发成半个**。0.5.0 的 musllinux 流水线红在 `wait-release`（Alpine 里没有 git），
  另外三条已经写进 PyPI；0.5.1 红在装工具链（rsproxy 的 dist 清单 504），同样只进了四个文件。
  PyPI 不允许覆盖同版本，补不回来，只能再发一个 patch——一个纯基础设施故障，代价是一个版本号。
- **失败点分散在三条流水线里**。哪条红了、红在第几步，只能翻日志；本地没有任何命令能回答
  「这个版本到底齐没齐」（`--status` 就是为此补的，见 §方案）。
- **令牌面更大**。三条流水线都 `imports` 同一份含 `PYPI_TOKEN` 的密钥文件，其中两条只用得上
  `MINISIGN_SECRET_KEY`（aarch64 与 musllinux 连签名都不做）。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | PyPI 由谁写 | 只由本机 `fcmd release --publish` 写一次，等 Release 上 15 个附件齐了再动手 | 本机是唯一能产 Windows wheel 的地方（ADR 0011），已经是发版链路的最后一环；把「写 PyPI」挪到这一环，前面任何失败都不会污染注册表 | 让最后一条跑完的流水线写（三条流水线互不知道对方完成时间，且 `--check-url` 只能跳过、不能保证顺序）；引入第四条汇总流水线（多一条要维护的流水线，仍然绕不开 Windows 本机） | `.cnb.yml` 三条流水线删掉 `publish-pypi`；`release.rs` 的 `publish()` |
| D2 | 流水线之间怎么算「齐」 | 等 Release 附件集合里出现**全部 15 个**预期文件，不是等 Release 存在 | `wait-release` 只保证 Release 建好了；附件是三条流水线分别补的，早退就会在缺平台的状态下开写 | 按各平台轮询 `SHA256SUMS-*.txt`（三条流水线各自的命名不统一，判定要写三份）；只等 PyPI 侧的四个文件（那时已经晚了） | `wait_release_assets` |
| D3 | 取回别的流水线的产物走哪条路 | `GET /{repo}/-/releases/download/{tag}/{filename}`，遇到 302 时**不带令牌**再取一次 | 该端点会跳到对象存储；curl 会把自定义头原样带到跳转目标，等于把 CNB 令牌交给第三方 | 开 `curl -L` 让它自动跟随（令牌会被带过去）；缓存到流水线 workspace（跨机器不可达） | `download_asset` + `http_request_full` 的 `%{redirect_url}` |
| D4 | 上传前怎么确认字节没坏 | 用 Release 上四份 `SHA256SUMS*.txt` 逐条校验本地 `dist/`；有一条对不上就停 | PyPI 不允许覆盖同版本，坏字节上去就收不回来；校验和本来就已经在 Release 上，不需要额外产物 | 只比对文件大小（挡不住截断与版本串包）；跳过校验直接传（正是这一版要消掉的风险） | `verify_checksums` / `parse_checksums` |
| D5 | 三条流水线还要不要 `imports` 密钥 | 只有 `release-linux` 保留（签名要 `MINISIGN_SECRET_KEY`），aarch64 与 musllinux 去掉 | 这两条只用 CNB 令牌（平台注入），不需要任何仓库密钥 | 三条都留（多两处令牌暴露面，且它们已经用不上 `PYPI_TOKEN`） | `.cnb.yml` 三条流水线的 `imports` |
| D6 | `--ci publish-pypi` 留不留 | 留着，降级为手动恢复手段，流水线不再调用 | 补发某一次漏传的文件时仍然有用；删掉会让「只补 PyPI」变成没有工具可用的手工操作 | 一并删除（省一个入口，但丢失应急能力）；继续由流水线调用（等于没改） | `run_ci` 的 `publish-pypi` 分支 |
| D7 | 发版卡住时怎么自查 | 新增 `fcmd release --status`：15 个附件 × 本地 / Release / PyPI 三列 | 发版失败时的第一问是「还差哪个文件」，现在只能手搓 API 查询 | 只靠 `--ci verify-release`（按平台拆开、要记参数，且不看本地） | `run_status` |
| D8 | P1 那份密钥文件还拆不拆 | 不拆（未采用）：`pypi.yml` 保持原名，只放 `MINISIGN_SECRET_KEY` | P0 之后三条 tag 流水线都不写 PyPI，只有 `release-linux` 为签名 imports 它，而文件里已无 `PYPI_TOKEN`——拆分剩下的只是文件名。改名的代价是先 Web 建新文件、再改 `imports`，顺序反了就让下个 tag 在解析配置阶段变红 | ①改名 `minisign.yml`：名实更符，但收益为零、风险不为零（窗口期内 `imports` 指向一个还不存在的文件）；②留一个只装 `PYPI_TOKEN` 的空文件占位：等于把令牌请回 CI 的可见范围，与 D1 相反 | `docs/releasing.md` §0（`.cnb.yml` 的 `imports` 不动） |

## 不变量

- **I1 半个版本不上 PyPI**：PyPI 上出现某版本的文件 ⇒ 该版本 Release 的 15 个附件已齐，且每个文件都通过了
  `SHA256SUMS*.txt` 校验。
- **I2 令牌不跨主机**：`release --publish` 在 302 跳转后发出的请求不带 `Authorization`。
- **I3 幂等重发**：同一版本重跑 `--publish` 不会因为「文件已存在」失败（`--check-url` / `--skip-existing`）。
- **I4 只读自查**：`--status` 不写文件、不改远端，缺口用退出码 5 表达。

## 方案

```text
tag push ─┬─ release-linux      → wheel(x86_64) + sdist + binary + sums + 签名 → Release
          ├─ release-aarch64    → wheel(aarch64) + sums aarch64              → Release
          ├─ release-musllinux  → wheel(musl) + sums musllinux               → Release
          └─ release-windows    → wheel(win) + zip + sums windows + 签名     → Release
                                       │
本机 release --publish ────────────────┴─ 等 15 个附件齐 → 取回 11 个文件 → 校验 → 一次性 uv publish 5 个
                                          → 回查 PyPI
```

### 兼容与迁移

无破坏性变更：CLI 参数、`--json` 信封与退出码都不变。`--ci publish-pypi` 保留，语义不变。
迁移只需一次 tag 发版验证；若新链路出问题，把三条流水线的 `publish-pypi` stage 加回去即可回退（一次提交）。

### 边界与例外

- 本机没有 PyPI 凭据时，`--publish` 只核对 Release 附件、跳过取回与上传：`collect` / `pypi` / `verify`
  三步都标 `Skipped`，也不轮询 PyPI——不去等一个注定不会出现的版本，命令照常成功结束。
- 等附件齐最多 30 分钟；超时不重试，直接报出还缺哪些文件——这说明某条流水线红了，重跑流水线比在本机等更有用。

## 测试清单

- 单元：`checksum_verification_catches_tampering`、`checksum_parse_ignores_noise`、`status_rows_mark_three_places_independently`、`status_table_lists_every_expected_artifact`、`publish_plan_waits_for_release_before_touching_pypi`、`publish_without_pypi_credentials_skips_collect_publish_and_verify`。
- CLI 端到端（2026-12-15，真实 Release `v0.5.2`）：`fcmd release --ci collect` 取回 13 个文件，四份 `SHA256SUMS*.txt` 逐条校验通过（含 302 跳转后不带令牌的下载路径）。
- 手动（同日）：`fcmd release --status` 对 `v0.5.2` 退 0（15 个附件 × 三处齐全）；对半发布的 `v0.5.1` 退 5，
  并把缺口点到名字（`fcmd-0.5.1-...musllinux_1_2_x86_64.whl`、`SHA256SUMS-musllinux.txt`）。

## 分期

| 期 | 内容 | 风险 |
|---|---|---|
| **P0** | 流水线删 `publish-pypi`；`--publish` 等齐 → 取回 → 校验 → 一次性上传；`--status` 自查 | 中：首个 tag 才能验证全链路 |
| **P1** | 把 `pypi.yml` 拆成「签名密钥」与「PyPI 令牌」两份，让 `release-linux` 只拿到前者（改判未采用，见 D8） | 低 |

## 后果

- **正向**：失败只会停在「Release 附件不齐」，PyPI 保持干净，重跑流水线即可，不必再赔一个版本号；
  PyPI 令牌只留在维护者本机；发版自查从「翻日志」变成一条命令。
- **负向**：发版多了「本机最后一步」的强依赖（本来也躲不开：Windows wheel 只有本机能出）；
  第一版要在 Windows 上下载约 9 MB 的 Linux 产物才能发布。
- **风险与缓解**：本机网络差时取回会失败——`--publish` 可重跑，已上传的文件由 `--check-url` 跳过。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P0 | 已落地 | `.cnb.yml`、`crates/fcmd-cli/src/tools/repo/release/mod.rs`、`docs/releasing.md` | `crates/fcmd-cli/src/tools/repo/release/mod.rs` 的 `mod tests`；真跑记录见「测试清单」 | 见 git log |
| P1 | 未采用 | `docs/releasing.md` §0 | — | — |

补充（2026-12-15）：P1 评估完成，不迁（D8）。密钥仓库 `gkzhou/secrets` 的 `pypi.yml` 经维护者确认只剩
`MINISIGN_SECRET_KEY`，`PYPI_TOKEN` 只留在本机；`release-linux` 已经拿不到任何 PyPI 凭据，拆分的收益只剩
「文件名更准」，不足以换一次 Web 手工编辑和一个 tag 解析期的风险窗口。约束改为写在 §0：这个文件只放签名私钥，
不要把令牌加回去。

## 交接（会话结束更新）

- 当前阶段：P0 已落地、P1 改判未采用——本 ADR 收口（Implemented）。
- 已完成：三条 tag 流水线只出 Release 附件；`--publish` 等 15 个附件齐 → 取回 13 个 → 四份校验和通过 →
  一次性发 5 个文件；`--status` 三处自查；无 PyPI 凭据时 `collect` / `pypi` / `verify` 三步标 `Skipped`
  且不再空等 PyPI；密钥文件的令牌面由 D1 / D5 / D8 合力收到「只剩签名私钥」。
- 下一步：下一个 tag 实跑验证 I1——`release-linux` 建 Release、另两条补附件、本机 `--publish` 之后
  `fcmd release --status` 应退 0；新增平台时要同步 `expected_release_assets` 的 15 项清单。
- 已知坑：下载端点会 302 到对象存储，不能开 `curl -L`（令牌会被带过去）。