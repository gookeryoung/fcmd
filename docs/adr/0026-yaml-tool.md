# ADR 0026: 新增 `yaml` 工具与 YAML 解析依赖选型

Status: Implemented
Date: 2026-12-16
Related: `crates/fcmd-cli/src/tools/data/yaml.rs`、`crates/fcmd-cli/Cargo.toml`、`crates/fcmd-cli/src/registry.rs`、`Cargo.toml`、`Cargo.lock`、[S0001](../specs/0001-cli-contract.md)、[S0003](../specs/0003-tool-contracts-text-data.md)、[ADR 0014](0014-binary-installer-feature-switches-and-sdk.md)

## 背景

仓库已有 `json`、`toml`、`csv` 数据工具，但 CI 配置、部署清单、GitHub / CNB 流水线和本地配置中大量使用 YAML。此前只能把 YAML 当普通文本查看，或依赖外部 `yq` / Python；agent 也需要稳定的 YAML 校验、取值与转 JSON 能力。

YAML 1.2 包含缩进块、流式集合、多行标量、锚点与别名、标签等复杂语法，自写子集解析器容易在边界情况与安全上出错。因此本工具在 `fcmd` 工具链内实现，但把语法解析交给成熟 crate；同时要守住新依赖的许可证、MSRV、启动与体积约束。

## 决策记录

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
| --- | --- | --- | --- | --- | --- |
| D1 | 命令面与分类 | 新增 `fcmd yaml`，子命令 `get <FILE> <PATH>` / `keys <FILE>` / `to-json <FILE>` / `validate <FILE>`；`FILE` 为 `-` 时读 stdin；分类 `Data`，`read_only=true`，别名 `yamltool`；注册 `tool-yaml` feature 并加入 `full` | 与 `toml` 的取值 / 校验体验一致，`to-json` 明确命名转换结果；只读工具不需要 `--dry-run`；feature 可裁剪 | ①只做 `validate`：agent 仍需外部工具取值；②把 YAML 塞进 `convert` / `toml`：工具边界混乱；③增加写盘子命令：当前需求只读，写盘还需额外的 dry-run 契约 | `crates/fcmd-cli/src/tools/data/yaml.rs`、`crates/fcmd-cli/src/lib.rs`、`crates/fcmd-cli/src/registry.rs`、`crates/fcmd-cli/Cargo.toml` |
| D2 | 文档与路径语义 | 只解析单个 UTF-8 YAML 文档（剥离开头 BOM）；空文档视为 `null`；`get` 按点路径进入映射，数字段在数组上作 0 起下标；映射键先按字符串精确匹配，再按标量键字符串形式匹配；路径为空 / 空段 / 越界 / 非容器退出 4 | 单文档覆盖绝大多数配置；点路径与 TOML 一致并扩展数组；标量键字符串化让 `80: http` 这类 YAML 可用 | ①支持多文档 `---`：同一文件多个根会使 `get` / `keys` 语义含糊；②只允许字符串键：拒绝合法 YAML 标量键；③报错保留锚点 / 标签原结构：JSON 无对应表示 | `crates/fcmd-cli/src/tools/data/yaml.rs`、S0003 |
| D3 | JSON 转换边界 | 标量映射键（字符串 / 数字 / 布尔 / null）转字符串键，转换后冲突或键非标量退出 4；`!Tag` 标签丢弃并保留底层值；`.nan` / `.inf` 等非有限数退出 4；`keys` 顶层为 null 返回空数组，非映射退出 4 | JSON 对象键必须字符串；标签不影响底层数据；非有限数无法表示为 JSON；这些边界返回 `data` 错误而不是 panic / 有损转换 | ①非字符串键直接丢弃：静默丢数据；②标签 / 非有限数输出占位字符串：下游无法区分真实值；③多文档自动取第一个：静默丢后续文档 | `crates/fcmd-cli/src/tools/data/yaml.rs`、S0003 |
| D4 | YAML 解析依赖 | 选 `serde_yaml_ng 0.10`（MIT，MSRV 1.64），传递依赖 `unsafe-libyaml 0.2.11`（MIT，MSRV 1.56）与 `ryu 1.0.23`（Apache-2.0 OR BSL-1.0，MSRV 1.71）；作为 optional 依赖挂在 `tool-yaml` feature | 与本项目 serde / serde_json `Value` 模型直接对接；维护版本支持 Rust 1.90 MSRV；本机缓存与 crates.io 均可获取；全部许可证为宽松开源许可；上游 crate 内部的 unsafe 由依赖封装，本项目第一方代码仍零 unsafe | ①手写 YAML 子集：锚点 / 块标量 / 标签等边界成本高且易出解析 bug；②调用外部 `yq` / Python PyYAML：增加运行时依赖并破坏 wheel 自包含（H2）；③引入异步 / 运行时解析服务：违反 P0 不引入常驻服务与启动预算；④选已停止维护的旧 `serde_yaml`：长期风险高 | `Cargo.toml`、`crates/fcmd-cli/Cargo.toml`、`Cargo.lock` |
| D5 | 启动、体积与测试 | 解析库静态链接进 `fcmd-cli`，无全局初始化 / 线程 / 网络；不新设后台服务；新增单元测试覆盖路径、键、标签、非有限数、空文档，CLI E2E 覆盖 JSON 信封、stdin 与错误退出码 4 | 依赖只在调用 yaml 时执行解析，不改变其他工具启动路径；测试不联网且只用临时目录（H7） | ①不测依赖边界行为：序列化语义变化会直接漏到用户；②把测试放到外部脚本：破坏仓库单测布局（H7） | `crates/fcmd-cli/src/tools/data/yaml.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs` |

## 不变量

- **I1 单文档**：一次 `yaml` 调用只接受一个 YAML 文档；多文档输入退出 4、`error.kind="data"`，不静默取首文档。
- **I2 只读**：`yaml` 不写任何文件 / 配置，`read_only=true`；版本校验与转换结果只写 stdout / `data`。
- **I3 数据错误**：YAML 语法错误、路径不存在 / 非法、非标量映射键、键转换冲突、非有限数字都退出 4、`error.kind="data"`；文件读取失败退出 1；用法错误退出 2。
- **I4 JSON 形状稳定**：`get` 返回 `action/file/key/value`，`keys` 返回 `action/file/keys`，`to-json` 返回 `action/file/value`，`validate` 返回 `action/file/valid`；字段只增不改。
- **I5 可裁剪**：未启用 `tool-yaml` 时模块、命令、注册表条目与依赖都不进入构建；`tool-yaml` 可单独配合 `tool-tools` 成立。

## 方案

### 命令面

```text
fcmd yaml get <FILE> <PATH> [--json]
fcmd yaml keys <FILE> [--json]
fcmd yaml to-json <FILE> [--json]
fcmd yaml validate <FILE> [--json]
```

- `FILE` 为 `-` 时从 stdin 读取，否则读 UTF-8 文件并剥离 BOM；
- `get` 的 `PATH` 是点分路径，例如 `spec.template.spec.containers.0.image`；
- 文本模式：`get` 对标量输出原值、对数组 / 对象输出缩进 JSON；`keys` 每行一个键；`to-json` 输出缩进 JSON；`validate` 输出一行通过文案；
- JSON 模式统一走 `data` 对象，信封字段按 S0001。

### JSON 转换规则

| YAML 值 | JSON 结果 |
| --- | --- |
| `null` / `~` / 空文档 | `null` |
| 布尔 / 整数 / 有限浮点 | 对应 JSON 标量 |
| 字符串 / 序列 | 字符串 / 数组 |
| 映射 | 对象；键按字符串 / 数字 / 布尔 / null 字符串化 |
| `!Tag` 包装值 | 底层值（标签不保留） |
| `.nan` / `.inf` / 复合映射键 | 数据错误（退出 4） |

### 依赖与体积说明

- `serde_yaml_ng 0.10.0`：MIT；解析为 `serde_yaml_ng::Value`，同时支持 serde 反序列化；
- `unsafe-libyaml 0.2.11`：MIT；libyaml 的 Rust 转译实现（上游内部含 unsafe，第一方 crate 不写 unsafe）；
- `ryu 1.0.23`：Apache-2.0 OR BSL-1.0；浮点格式化；
- 新增依赖全部低于 workspace MSRV 1.90；optional feature 控制，默认 `full` 构建包含，裁剪构建可排除；
- 运行时无线程、无网络、无全局注册；调用 `yaml` 才读取并解析目标文件，其他工具启动路径不受影响。未编造具体二进制体积数字，后续以 release 构建记录为准。

### 兼容与迁移

- 新工具不改变既有工具与信封；`full` 的工具清单由 `Cargo.toml` 的 feature 列表与常编译命令自动推导，`scripts/ci/expected-tools.sh` 会自动包含 `yaml`（当前全集为 32 个工具）；
- `fcmd tools` / `fcmd info` / `fcmd schema` 自动包含 `yaml`，无需手工名单；
- 回滚：移除 `yaml` 模块、枚举变体、注册表条目、feature 与依赖即可，无数据迁移。

### 边界与例外

- 不支持多文档 YAML；不支持把 YAML 映射的非标量键无损映射到 JSON（直接报错）；
- 标签仅透明解包，不提供保留标签的自定义 JSON 表示；
- YAML 锚点与别名由解析库展开为普通值，转换后不保留锚点结构；
- `to-json` 不输出紧凑模式，需要紧凑结果可继续走 `fcmd json --compact`。

## 测试清单

| 层 | 覆盖 | 位置 |
| --- | --- | --- |
| 单元 | 点路径走映射 / 数组 / 标量键；空段 / 越界 / 非容器错误；顶层键与空文档；标签透明解包；非标量键与键冲突；`.nan` 非有限数；整数 / 浮点渲染 | `crates/fcmd-cli/src/tools/data/yaml.rs` |
| CLI E2E | `get` / `keys` / `to-json` / `validate` 的 `--json` 信封，`items.0.8080` 路径，坏 YAML / 缺键退 4，stdin `-` 输入 | `crates/fcmd-cli/tests/cli_e2e/main.rs` |
| 构建矩阵 | `full` 含 `yaml`；`--no-default-features` 不含；`tool-yaml,tool-tools` 可独立编译 | `scripts/ci/check-features.sh`、`scripts/ci/expected-tools.sh` |

## 分期

| 期 | 内容 | 风险 |
| --- | --- | --- |
| **P0** | YAML 解析、四个子命令、feature / 注册表 / 别名、依赖引入、单元与 E2E、S0001 / S0003 / README 同步 | 中：新依赖与 YAML 语义边界需要测试锁定 |

## 后果

- **正向**：fcmd 原生支持 YAML 校验、取值与转 JSON，agent / CI 无需外部 `yq` 或 Python；默认构建仍自包含；依赖可裁剪。
- **负向**：默认 `full` 二进制增加 YAML 解析库代码体积；多文档、标签、非有限数字等 YAML 特性被明确限制，用户需要了解边界。
- **风险与缓解**：依赖安全 / 维护 → 锁定 `serde_yaml_ng 0.10` 并跑 `make audit`；YAML 语义边界 → 单元与 E2E 双重覆盖；二进制体积增长 → 后续通过 feature 裁剪与发布构建测量跟踪。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
| --- | --- | --- | --- | --- |
| P0 | 已落地 | `crates/fcmd-cli/src/tools/data/yaml.rs`、`crates/fcmd-cli/Cargo.toml`、`crates/fcmd-cli/src/registry.rs`、`crates/fcmd-cli/src/lib.rs` | `crates/fcmd-cli/src/tools/data/yaml.rs`、`crates/fcmd-cli/tests/cli_e2e/main.rs` | `9158614` |

## 交接（会话结束更新）

- 当前阶段：P0 已落地
- 已完成：`yaml get/keys/to-json/validate`、依赖引入与 feature、契约文档与测试；`make test` 与 feature 矩阵通过
- 下一步：若后续要支持多文档或 `--compact`，先扩展 S0003 契约与 `action` 形状，不在现有命令上静默改变语义
- 已知坑：非 UTF-8 输入在读文件阶段按 I/O / 编码错误处理；非有限数字与非标量键是数据错误；标签解包后不保留；默认构建每次调用只初始化解析库，无后台线程