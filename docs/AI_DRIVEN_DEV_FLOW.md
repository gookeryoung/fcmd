# AI 自动驱动开发流（fcmd）

> 阶段细则。执行契约、分级与命令预算见 [AGENTS.md](../AGENTS.md)；硬约束见 [CONSTRAINTS.md](CONSTRAINTS.md)。
> 本文件只写「每个阶段特有的输入 / 动作 / 产出 / 门禁」，不重复 AGENTS 的命令、分级与红线。

## 1. 阶段总览

```
需求意图 →[需求卡片]→ 方案 →[ADR]→ 实现 →[测试]→ 内环门禁 →[文档/版本]→ 推送 → CI 全量 → 发布
        ▲需求确认        ▲方案评审                 ▲make go                     ▲上线 tag
```

| 阶段 | 输入 / 触发 | AI 动作 | 产出物 | 客观门禁 | 人工卡点 |
|---|---|---|---|---|---|
| A 需求意图 | 用户口语需求 | 需求拆句（C1..Cn）、粗查影响面 | 需求卡片 `docs/requirements/NNNN-*.md` | 每条需求句有 C 编号，未决问题清零 | ✅ 需求确认 |
| B 方案制定 | 需求卡片 | 逐条核对代码、定不变量、收决策 D 表、分期 | ADR `docs/adr/NNNN-*.md`（S2 才写） | 约束逐条有落点、D 表无「待定」 | ✅ 方案评审 |
| C 代码编写 | 已确认方案 | 按 P0→P1→P2 小步实现，每期回填 ADR 落地状态 | `src/fcmd/**` | `make check-fast` | — |
| D 测试编写 | 与 C 同轮 | 单测 / CLI 集成；慢用例标 `slow` | `tests/**` | `make go`（定向） | — |
| E 集成与文档 | C + D 全绿 | 更新 README / docs、回填 ADR 交接、重生生成物 | README、docs、`_manifest_data.py` 等 | `make flow` → CI | — |
| F 推送与发布 | 评审通过 | 推全部 remote、打 tag | PyPI 包 + GitHub Release | `make push` + [release.yml](../.github/workflows/release.yml) | ✅ 上线 tag |

S0 / S1 / S2 的裁剪见 AGENTS §3.1：S0 直接从 C 开始，S1 从 A 开始但不写 ADR。

## 2. 阶段要点

### A 需求意图接入

把口语需求转成**需求卡片**（可实施约束 C1..Cn）：

1. 需求原句逐字保留（唯一副本，H16）；
2. 逐句拆成 C1..Cn 可实施约束表；
3. 粗查疑似受影响的现有能力，按编号给出候选 `file:line`（精查留给 B）。

模板见 [REQUIREMENT_CARD_TEMPLATE.md](REQUIREMENT_CARD_TEMPLATE.md)。**门禁**：每条需求句都有 C 编号约束，
未决问题清零。**人工卡点【需求确认】**。

### B 方案制定

读代码逐条核实影响面（确认 / 排除 / 新增，补 `file:line`）。需要长期留痕的设计决策写成 ADR：

- 口径表沿用 C1..Cn，只补「设计落点」，不复制原文；
- 决策结论写进 D1..Dn 台账（含被否决项与代码落点）；
- 分期按 P0（核心能力）→ P1（外围接入）→ P2（体验完善）。

**门禁**：约定逐条有落点、D 表无「待定」；`make adr-check` 通过（H7）。**人工卡点【方案评审】**。

### C 代码编写

按分期小步走，每改完即 `make go`；红了先修。每期完成时回填 ADR 的「落地状态」与「交接」。
改工具源码 / 别名 / 描述后重新生成清单（`uv run python -m fcmd.cli._manifest_data`），不手改生成物（H13）。

### D 测试编写与验证

与实现同轮写测试（H9）：核心逻辑单测、CLI 集成。定向用 `make go`；只重跑失败用 `make retest`；
全量与覆盖率（≥95%，口径固定在 [.coveragerc](../.coveragerc)，不得注水）用 `make flow` → `make cov`（H10）。

慢测试标记：单个用例常驻 > 0.5s（子进程 / 真实 IO / 超时等待 / 大文件生成）时加
`@pytest.mark.slow`；`make test` 默认跳过，CI 的 3.14 job 与 `make cov` / `make test-all` 全跑（H11）。

Qt 离屏测试的窗口必须**销毁**而不是只 `close()`：`close()` 只隐藏窗口，按需构建的页面 /
菜单 / 对话框常常没有父控件，会一直留在 `QApplication` 的顶层控件表里，累积后下一次
`apply_theme` 的 `setStyleSheet` 要为整棵旧树重新 polish（实测单次数秒），表现为 xdist
进度条停在 99%→100% 长时间不动。fixture 收尾统一走 `tests/helpers.py` 的
`qt_top_levels()` / `destroy_qt_top_levels()`（H12）。

慢用例在前：`tests/conftest.py` 的 `pytest_collection_modifyitems` 把 `slow` 用例排到最前，
xdist 先派发它们；否则超时等待 / 性能采样这类 5~11s 的用例掉到队尾，前面快用例跑完后还要干等。
真实的「等待超时」用例要用能被 `subprocess.run` 直接终止的子进程（如
`sys.executable -c "time.sleep(30)"`），不要用 `cmd /c ping` / 外部 shell：Windows 上只能杀直接子进程，
孙进程占着管道会让超时用例白等好几秒。

性能基准（`make bench-startup` / `make bench-filescan`）与基线比对，非零退出必须定位修复，
不放宽阈值（H14）。

### E 集成门禁与文档

`make flow`（check-fast + 全量测试）；改覆盖率口径 / 发版前跑 `make check`（含 pyrefly linux 与覆盖率）。
文档更新：README / `docs/*` / ADR 的「落地状态 + 交接」。**门禁**：
[ci.yml](../.github/workflows/ci.yml) 通过（`changes` job 按域分流：只改文档不跑测试）。

### F 推送与发布

`make push`（推全部 remote + tags）→ 打 tag `vX.Y.Z` →
[release.yml](../.github/workflows/release.yml)：构建 + PyPI（OIDC）+ GitHub Release。
**人工卡点【上线 tag】**：打 tag 前必须人工确认（H6）。
