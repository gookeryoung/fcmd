# S0007 文本工具契约

规格编号：S0007
来源代码：`crates/fcmd-cli/src/tools/text/ascii.rs`、`crates/fcmd-cli/src/tools/text/pad.rs`
最后核对：2026-12-16
相关 ADR：[ADR 0012](../adr/0012-cli-output-contract.md)、[ADR 0027](../adr/0027-portable-machine-output.md)、[ADR 0028](../adr/0028-error-self-correction.md)
相关约束：H5、H6、H7

> 本规格承接 [S0001](0001-cli-contract.md) 的「工具契约」拆分，记录 `ascii` 与 `pad` 的 `data`、错误与退出码；
> 信封字段与退出码本身仍以 S0001 为准。

## `ascii`

字符与 Unicode 码点互查，以及码点表；旧版别名 `asciitool` 仍可用。只读，不改任何文件。

```text
fcmd ascii char <CHAR>
fcmd ascii code <CODE>
fcmd ascii table [--start N] [--end N]
```

### `--json` 数据

| 子命令 | 形状 |
| --- | --- |
| `char` | `{"action":"char","char":"A","code":65,"hex":"0x41"}` |
| `code` | `{"action":"code","code":65,"char":"A","hex":"0x41"}` |
| `table` | `{"action":"table","entries":[{"code":65,"hex":"0x41","char":"A"}]}` |

- `char`：`CHAR` 必须恰好含一个 Unicode 标量（空串或多字符退出 4，`ascii.invalid-char`）。
- `code`：接受十进制或 `0x` 十六进制，范围为 `0..=0x10FFFF` 且排除代理区 `0xD800..=0xDFFF`；
  非法写法 / 越界 / 代理区退出 4（`ascii.invalid-code`）。JSON 的 `char` 是字符本身；
  文本输出按 `code` / `hex` / `char` 三行，控制字符转义显示。
- `table`：`--start` 默认 32、`--end` 默认 126（含端点）；要求 `0 <= start <= end <= 0x10FFFF`
  且范围不落在或跨越代理区，否则退出 4（`ascii.invalid-range`）。
  `entries[].char` 中可打印字符原样，控制字符以 `\xNN`（码点大于 U+00FF 时为 `\u{XXXX}`）转义；
  文本模式每行 `<码点右对齐 3 位>  <hex>  <char>`。
- 全部错误带 `hint`（ADR 0028）。

## `pad`

按宽度对文本做左 / 右 / 居中 / 两端对齐；旧版别名 `padtool` 仍可用。只读，不改任何文件。

```text
fcmd pad left|right|center|justify <TEXT> --width N
```

- `--width` 默认 20，非负整数；负数或非数字由 clap 报用法错误（退出 2）。
- 宽度按 Unicode 标量个数计（与旧版 `padtool` 的 `str.ljust` 一致），不按终端显示宽度：CJK 字符按 1 计。
- `left` 右补空格，`right` 左补空格，`center` 两侧补齐且差 1 时多的一格在右；
  文本长度已 ≥ `width` 时原样返回，不截断。
- `justify`：按行处理（`\r\n` 归一为 `\n`），多行时末行左对齐；其余行按空白切词后在词间均分空格，
  空白行 / 单词行 / 总宽不足时退化为左对齐。
- 文本模式直接输出对齐结果（保留尾随空格）。

### `--json` 数据

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `action` | string | `left` / `right` / `center` / `justify` |
| `width` | number | 实际使用的宽度 |
| `result` | string | 对齐后的文本（内部换行以 `\n` 连接） |

```json
{"action":"left","width":5,"result":"hi   "}
{"action":"center","width":5,"result":" hi  "}
{"action":"justify","width":7,"result":"a     b\nc d e  "}
```