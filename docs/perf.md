# 性能基线与回归判断

本文记录 `fcmd` 的性能基线口径与当前基线，决策见
[ADR 0029](adr/0029-performance-baseline.md)。性能工具不进入 `make check` /
CI 门禁，只在发版前或怀疑性能回退时手动运行。

## 1. 运行方式

```bash
make bench
make bench-compare BASELINE=docs/benchmarks/2026-12-16-windows-x86_64.json
make bench RUNS=5 SCENARIOS=version,hash_4m
```

等价脚本调用（Python 3.10+，只用标准库）：

```bash
python3 scripts/ci/bench.py --runs 21 --out /tmp/fcmd-bench.json
python3 scripts/ci/bench.py --compare docs/benchmarks/2026-12-16-windows-x86_64.json
python3 scripts/ci/bench.py --scenarios version --json
```

脚本会自行执行 `cargo build --release -p fcmd-cli --message-format=json`，
从 cargo 的 JSON 输出找到 release 二进制；测试夹具与 `FCMD_HOME` 都在临时目录里，
运行结束即清理，不读写真实 `~/.fcmd`，也不联网。

## 2. 固定场景

| 场景 id | 命令 | 说明 |
| --- | --- | --- |
| `version` | `fcmd --version` | 进程启动与版本输出；启动场景 |
| `info_json` | `fcmd info --json` | 启动 + JSON 信封；启动场景 |
| `schema_json` | `fcmd schema --json` | 启动 + 生成完整 schema；启动场景 |
| `hash_4m` | `fcmd hash <fixture>/hash_4m.bin --json` | 4 MiB 文件 SHA-256，覆盖文件读取与哈希吞吐 |
| `json_check_1m` | `fcmd json --check <fixture>/json_check_1m.json --json` | 约 1 MiB JSON 解析校验 |
| `search_content` | `fcmd search content <fixture>/search needle --json` | 500 个文件 × 20 行，覆盖递归遍历与内容匹配 |
| `yaml_to_json` | `fcmd yaml to-json <fixture>/yaml_200.yaml --json` | 约 200 行 YAML 解析与 JSON 序列化 |

每个场景先预热 1 次，再正式采样 `--runs` 次（默认 21 次）。
输出记录每次场景的 `median_ms`（中位数）与 `p95_ms`（最近秩百分位）。

## 3. 结果 JSON

`schema_version` 为 `fcmd-bench/1`，字段只增不改：

```json
{"schema_version":"fcmd-bench/1","generated_at":"2026-12-16T04:18:35Z","os":"windows","arch":"x86_64","rustc":"rustc 1.100.0","fcmd_version":"0.5.5","binary_bytes":4493312,"scenarios":[{"id":"version","command":["fcmd","--version"],"runs":21,"warmup":1,"median_ms":17.633,"p95_ms":18.991}]}
```

实际文件是缩进 JSON，`scenarios` 含全部固定场景；`command` 中的固定夹具路径
写成 `<fixture>/...` 占位符，避免把临时目录路径带进基线。

## 4. 基线文件与对比规则

- 基线文件放在 `docs/benchmarks/YYYY-MM-DD-<os>-<arch>.json`，一次测量一份，不手工改数字；
- `--compare BASELINE` 先核对 `os`、`arch`、`rustc`、`fcmd_version` 四项环境元数据，
  任意一项不一致就拒绝比较（退出 2），不跨环境、跨工具链比较；
- 环境一致时，按场景中位数判断回归：
  - 启动场景（`version` / `info_json` / `schema_json`）：当前中位数 > 基线 1.5 倍且绝对增量 ≥ 5 ms；
  - 工作负载场景（其余四个）：当前中位数 > 基线 1.3 倍且绝对增量 ≥ 20 ms；
- 命中回归时脚本退出 1，并在输出里标出 `REGRESSION`；没有命中退出 0；
- 升级 Rust 工具链、换机器或换系统后重新记录新基线，不做跨环境比较。

脚本退出码：0 成功（或对比无回归）；1 构建 / 场景运行失败或对比发现回归；
2 参数错误、基线格式不对或环境元数据不一致。

## 5. 当前基线

- [2026-12-16 · windows/x86_64](benchmarks/2026-12-16-windows-x86_64.json)
  （`fcmd 0.5.5`，`rustc 1.100.0`，release 二进制 4,493,312 字节，21 次采样）：

| 场景 | 中位数 (ms) | p95 (ms) |
| --- | --- | --- |
| `version` | 17.633 | 18.991 |
| `info_json` | 20.071 | 20.785 |
| `schema_json` | 19.688 | 21.116 |
| `hash_4m` | 19.378 | 20.648 |
| `json_check_1m` | 19.015 | 20.426 |
| `search_content` | 63.111 | 65.406 |
| `yaml_to_json` | 17.758 | 18.624 |

以上是当前开发机的一次实际测量，仅用于同机同工具链的回归对比，不代表其他平台或硬件。