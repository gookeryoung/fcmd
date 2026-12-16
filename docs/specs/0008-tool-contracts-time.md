# S0008 时间工具契约

规格编号：S0008
来源代码：`crates/fcmd-cli/src/tools/calc/time.rs`
最后核对：2026-12-17
相关 ADR：[ADR 0012](../adr/0012-cli-output-contract.md)、[ADR 0027](../adr/0027-portable-machine-output.md)、[ADR 0028](../adr/0028-error-self-correction.md)
相关约束：H5、H6、H7

> 本规格承接 [S0001](0001-cli-contract.md) 的「工具契约」拆分，记录 `time` 的时区约定、`data`、错误与退出码；
> 信封字段与退出码本身仍以 S0001 为准。

## 时区约定

- 默认时区固定为 `+08:00`，不读系统时区；只有显式传 `--tz system`（或对应源 / 目标时区参数）或运行 `time tz` 才读取系统时区。
- 时区参数 `--tz` / `--from-tz` / `--target-tz` 接受固定偏移或 `system`：
  `UTC` / `Z` / `GMT`、`±H`、`±HH`、`±HH:MM`、`±HHMM`、`UTC±...`、`GMT±...`；
  偏移范围 `-12:00..=+14:00`。不支持 IANA 名称（如 `Asia/Shanghai`），不引入时区数据库或新依赖。
- 输入未带偏移时按对应源时区解释；输入自带 `Z` / `±HH:MM` 偏移时以输入为准。
- `system` 偏移取操作系统当前时区：Windows 读注册表 `ActiveTimeBias`，Unix 用 `date +%z`；
  `time tz` 的名称依次取 Windows `TimeZoneKeyName`，或 Unix 的 `TZ` / `/etc/timezone` / `/etc/localtime` 链接（取不到为 `null`）。

## 子命令

```text
fcmd time now [--tz TZ] [--format FMT]
fcmd time parse <TIME> [--tz TZ] [--format FMT]
fcmd time unix <TIME> [--tz TZ]
fcmd time fromunix <TS> [--tz TZ] [--format FMT]
fcmd time convert <TIME> --target-tz TZ [--from-tz TZ] [--format FMT]
fcmd time tz
```

- `<TIME>` 接受 `YYYY-MM-DD HH:MM:SS` 与 ISO 8601 `YYYY-MM-DDTHH:MM:SS`，可带小数秒（截断，不参与输出）
  与 `Z` / `±HH:MM` / `±HHMM` 偏移；年份范围 `0001..=9999`，严格校验日期（含闰年）。
- `--format` 默认 `%Y-%m-%d %H:%M:%S`，只影响输出；支持
  `%Y %m %d %H %M %S %z %Z %F %T %%`（`%z` 形如 `+0800`，`%Z` 形如 `+08:00`）。
- `now` 按 `--tz`（默认 `+08:00`）输出当前时间；`parse` 解析输入得到时刻后按 `--tz` 输出；
  `unix` 输出 Unix 秒；`fromunix` 把 Unix 秒（可负）按 `--tz` 输出；
  `convert` 按输入偏移或 `--from-tz`（默认 `+08:00`）解释，再输出到 `--target-tz`；
  `tz` 输出系统时区名称与当前偏移。

## `--json` 数据

```json
{"action":"now","result":"2026-12-17 15:04:05","timezone":"+08:00","offset_minutes":480,"unix":1765955045}
{"action":"unix","result":1704067200,"timezone":"+08:00","offset_minutes":480}
{"action":"tz","name":"China Standard Time","timezone":"+08:00","offset_minutes":480}
```

| action | `result` | 附加字段 |
| --- | --- | --- |
| `now` / `parse` / `fromunix` / `convert` | 格式化后的时间字符串 | `timezone`（输出时区）、`offset_minutes`、`unix` |
| `unix` | Unix 秒（整数） | `timezone`（解析输入所用时区）、`offset_minutes` |
| `tz` | 无 `result` | `name`（字符串或 `null`）、`timezone`、`offset_minutes` |

文本模式一般只打印 `result`；`tz` 在名称可得时打印 `name: <名称>` 与 `offset: +HH:MM`，否则只打印 `offset`。

## 错误码

| code | 退出码 | 场景 |
| --- | --- | --- |
| `time.invalid-time` | 4 | 时间字符串无法解析或日期非法 |
| `time.invalid-format` | 4 | `--format` 含不支持的 `%` 指令或末尾 `%` |
| `time.invalid-timezone` | 4 | 时区不是支持的偏移格式或 `system`，或偏移超出范围 |
| `time.out-of-range` | 4 | Unix 时间戳换算后年份超出 `0001..=9999` |
| `time.system-timezone-unavailable` | 1 | 无法读取系统时区（`--tz system` / `tz`） |

全部错误带 `hint`（ADR 0028）。