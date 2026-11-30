# CLI 最短命令序列

本页只列跑通「参数化建模 → 网格 → 装药算例」链路的最短命令，详细参数用
`fcmd <tool> <subcommand> --help` 查看。所有示例模型与示例参数都是**示例占位**，
不含真实配方、材料参数或产品尺寸。

## dynacalc 一键演示

```powershell
fcmd dynacalc demo --out demo
```

内部依次执行：写示例参数（`demo/params.yaml`）→ 生成典型工况 01/02/03
（`demo/decks`）→ 假求解器 → 汇总（`demo/report.txt`）→ 对比 T01 vs T02 →
四项门控。不需要安装 LS-DYNA；假求解器数据只验证链路，不代表物理结论。

加 `--full` 则生成并运行全部工况（主矩阵 48 组 + 五项补充组 12 组 + 典型工况 3 组）：

```powershell
fcmd dynacalc demo --out demo --full
```

## 接入 paramcad 示例模型与 paramesh 三档网格

```powershell
fcmd paramcad example model.yaml --overwrite
fcmd paramesh example meshcfg.yaml --overwrite
fcmd paramesh generate model.yaml meshes --config meshcfg.mesh.yaml
fcmd dynacalc demo --out demo --model model.yaml --mesh-root meshes --mesh-level medium
```

- paramcad 示例模型的 digest 为
  `ed6f597a09a71381bfc86998daaade08e3276fa721a2e54d66abf51463f28dc4`；它没有
  `case_scope`，因此绑定示例参数里的全部工况（含 T01/02/03）。
- `paramesh generate` 需要网格配置；`paramesh example` 写出的占位配置可直接用
  （档位 1/1、1/2、1/4 只用于快速预览，正式使用改成 8/16/32）。
- 给出 `--mesh-root` 时必须同时给 `--model`：网格按模型指纹绑定，模板自动切到
  `axisymmetric-2d`；`--mesh-level` 取 `coarse` / `medium` / `fine`。

## 分步执行（不依赖一键演示）

```powershell
fcmd dynacalc example --out params.yaml
fcmd dynacalc params params.yaml
fcmd dynacalc matrix params.yaml
fcmd dynacalc generate params.yaml out --model model.yaml
fcmd dynacalc run out --plan-only
fcmd dynacalc run out --fake --concurrency 4
fcmd dynacalc report out --report-out report.csv --output-format csv
fcmd dynacalc compare out T01 T02
fcmd dynacalc gates out
```

有网格时：

```powershell
fcmd dynacalc generate params.yaml out --model model.yaml --mesh-root meshes --mesh-level medium
```

`gates` 的基准工况与配对来自参数文件的 `defaults.gates.reference` / `pairs`
（示例是 `T01` 对 `T02`、`T03`）；典型工况在汇总与门控里会标注「典型工况」，
与主矩阵、「补充组」区分。

## 启动性能基准

[bench_startup.py](../tests/cli/bench_startup.py) 测量 CLI 启动墙钟，覆盖
`env` / `env --json`、`graph` 的 tree/mermaid/layers、`fcmd <tool> --help` 与
`<tool>.exe --help` 两条入口，以及 `--version` 与 `python -c pass` 两条固定成本
地板。冷启动（空字节码缓存）与热启动分别采样取中位数，口径写在脚本 docstring：

```powershell
uv run python tests/cli/bench_startup.py          # 打印实测
uv run python tests/cli/bench_startup.py --check  # 与 BASELINES 比对，回归时非零退出
make bench-startup                                # 同上（独立 target，不参与 make test）
```

该基准不参与默认 `make test`：启动耗时受机器负载影响，且不同机型差异大。
`--check` 只在同机对比有意义；换机器请重采 `BASELINES`。

## 执行过程输出

框架默认只打人读的行，不暴露内部任务名（决策见 [ADR 0041](adr/0041-cli-progress-output.md)）：

```powershell
fcmd gitt i
# 完成  确保 Git 仓库已就绪  0.00s
# $ git add . :(exclude,glob)**/~$* :(exclude,glob)**/.~lock.*# :(exclude,glob)**/*.tmp
# 完成  暂存全部更改  0.02s
# [main fac721d] init commit
# 完成  检查并提交更改  0.05s
# 共 3 步，用时 0.08s
```

`gitt a` 要求当前目录已在 Git 仓库内（含仓库子目录），只做 add + commit（2 步）；
不在仓库内时直接报错并提示先运行 `fcmd gitt i`，不会隐式创建 `.git`。
需要「先初始化再提交」时用 `gitt i`（3 步，首步检查/创建仓库）。

暂存默认跳过办公文档临时产物：`~$*`（Word/Excel/PowerPoint 打开文档时生成的锁文件）、
`.~lock.*#`（LibreOffice 锁文件）与 `*.tmp`，任意目录深度都生效，
所以打开 docx 后留下的 `~$报告.docx` 不会进提交；这类文件需要入库时手工 `git add`。

- 每个步骤结束时一行 `完成 / 失败 / 跳过`，长命令在 `$ …` 之后实时输出；
- 多步成功补一行 `共 N 步，用时 X`；单步不补；
- 失败时给 `错误: …` + `提示: …`，返回码写在同一句里（如
  `命令执行失败: git push（返回码 1）`）；
- `-q/--quiet` 关闭框架行（工具自身输出保留），`--json` 时 stdout 只含信封。
