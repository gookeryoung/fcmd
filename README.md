# fcmd

极速 Python 工具集应用：DAG 任务调度 + 组合 CLI。

## 特性

- **极速冷启动**（< 100ms）：三层懒加载，重型依赖（Pillow/pymupdf/cryptography 等）仅在用到时导入。定位慢导入时设置 `FCMD_IMPORT_DEBUG=1`（默认 100ms 阈值）或 `FCMD_IMPORT_DEBUG=50`（毫秒），超阈值的模块与触发来源会输出到 stderr
- **DAG 任务调度**：四种执行策略（sequential/thread/async/dependency）
- **组合 API 简洁**：`@fx.task` 装饰器 + 自动依赖推断 + `@fx.tool` CLI 工具
- **基于 rich 的控制台渲染**：彩色输出、表格与终端宽度自适应
- **便捷脚本模式**：`fcmd pymake b` 一键调用
- **YAML 编排**：GitHub Actions 风格的 `jobs`/`needs`/`matrix`/`if` 任务图
- **零配置工具发现**：`fcmd/tools/` 下的模块自动注册为 CLI 子命令

## 安装

```bash
pip install fcmd          # 或 uv add fcmd
```

主包常驻依赖：Pillow、psutil、PyYAML、rich、markdown-it-py、Pygments（以及按 Python 版本选择的 PySide6 / PySide2），
装 `fcmd` 即具备图像处理与 GUI 能力，不需要再装额外分组。

可选依赖（按需安装）：

| Extra | 安装命令 | 提供的工具/能力 |
|-------|---------|---------------|
| `pdf` | `pip install fcmd[pdf]` | `pdftool` / `pdfcrypt` / `pdfsplit`（PyMuPDF + pypdf） |
| `ocr` | `pip install fcmd[ocr]` | `pdftool ocr`（pytesseract，需系统 tesseract） |
| `svg` | `pip install fcmd[svg]` | `img2ico` 的 SVG 输入（resvg-py） |
| `crypto` | `pip install fcmd[crypto]` | `cryptool`（cryptography Fernet） |
| `archive` | `pip install fcmd[archive]` | `zipencrypt`（pyzipper AES-256 ZIP） |
| `filecheck` | `pip install fcmd[filecheck]` | `filecheck` 的容器类型识别（puremagic） |
| `color` | `pip install fcmd[color]` | `colortool` 的颜色换算（coloraide） |
| `pe` | `pip install fcmd[pe]` | `reshack` / `reshackw` 的 PE 资源解析与写回（pefile） |
| `ppt` | `pip install fcmd[ppt]` | `pptmake` 的 PPTX 生成与导入（python-pptx） |
| `office` | `pip install fcmd[office]` | pdf + ocr + svg + ppt 全家桶 |
| `agent` | `pip install fcmd[agent]` | MCP 适配器（`fcmd mcp serve`，mcp 包） |
| `win32` | `pip install fcmd[win32]` | `docdiff` / `docdiffw` 的 Word 自动化（pywin32，仅 Windows） |
| `full` | `pip install fcmd[full]` | office + win32 + crypto + archive + filecheck + color + pe |
| `lint` | `pip install fcmd[lint]` | 开发用：ruff + pyrefly |
| `test` | `pip install fcmd[test]` | 开发用：pytest + cov + xdist |
| `dev` | `pip install fcmd[dev]` | lint + test + full + prek |

要求 Python ≥ 3.10（Python 3.10 使用 PySide2，3.11+ 使用 PySide6）。

Linux 上 PySide6 的 wheel 自带 Qt 库，但仍依赖发行版的图形系统库；Kali / 容器等精简装法常缺库，
表现是窗口工具报「Qt 前端已安装但加载失败」。按提示补装即可（Debian / Ubuntu / Kali）：

```bash
sudo apt install libegl1 libxcb-cursor0 libxcb-icccm4 libxcb-image0 \
  libxcb-keysyms1 libxcb-render-util0 libxcb-render0 libxcb-util1 libwayland-cursor0
```

## 快速上手

### Python API

```python
import fcmd as fx


@fx.task
def extract() -> list[int]:
    return [1, 2, 3]


@fx.task
def double(extract: list[int]) -> list[int]:
    return [x * 2 for x in extract]


graph = fx.graph(extract, double)  # double 自动依赖 extract
report = fx.run(graph)
print(report["double"])  # [2, 4, 6]
```

### CLI

```bash
fcmd                   # 列出所有工具
fcmd pymake b          # 构建
fcmd pymake tc         # 类型检查
fcmd info pymake       # 查看 pymake 子命令
fcmd graph pymake tc   # 输出 DAG（Mermaid）
fcmd env               # 查看运行环境
fcmd doctor            # 诊断环境问题
```

## 内建命令

`fcmd` 自带 7 个内建命令（不通过 `@fx.tool` 注册）：

| 命令 | 说明 |
|------|------|
| `fcmd graph <tool> [subcommand]` | 可视化工具子命令的 DAG（Mermaid/layers/describe） |
| `fcmd info [tool] [subcommand]` | 展示工具或子命令的元信息（不执行） |
| `fcmd completion --shell bash\|zsh\|fish\|powershell` | 生成 shell 补全脚本 |
| `fcmd yaml <file> [job]` | 从 YAML 加载任务图并执行（支持 `--dry-run`/`--strategy`） |
| `fcmd env [--json]` | 展示运行环境（fcmd 版本、Python、平台、工具数、可选依赖）；`--vars [--prefix P]` 只读列出环境变量 |
| `fcmd doctor` | 诊断环境问题（Python 版本、核心模块、工具模块、可选依赖、PATH 命令） |
| `fcmd profiler <script.py> [args] [-E html\|text] [-o FILE] [--no-browser]` | 分析含 `fx.run()` 的脚本，生成性能剖面报告（HTML/文本） |

shell 补全安装：

```bash
eval "$(fcmd completion --shell bash)"       # bash
eval "$(fcmd completion --shell zsh)"         # zsh
fcmd completion --shell fish | source         # fish
fcmd completion --shell powershell | Invoke-Expression   # PowerShell
```

## 工具列表

108 个工具，全部为 Python 模块（`@fcmd.tool` 注册），按用途分组：

工具名（如 `imagetool`）为官方入口并生成同名全局脚本；短名（如 `imaget`）是显式别名，同样保留全局脚本。例外：`taskkill` / `which` 与系统命令同名，不生成同名全局脚本（避免遮蔽系统命令），只保留短名 `taskk` / `wch` 脚本；规范名仍可通过 `fcmd taskkill` / `fcmd which` 使用。仓库不做 `tool`/`cmd` 后缀自动推断，拼错的命令会直接报「未找到工具」。

### GUI 主题

所有 GUI 窗口共用同一份主题注册表（`fcmd.gui.theme` 保存调色板 / 字号 / 持久化，`fcmd.gui.style` 负责翻译成 QSS），内置 `dark-blue`（深色科技蓝，默认）、`light`、`high-contrast`、`native`（接近原生）。每个窗口菜单栏的「主题」菜单可直接选择，**立即生效**并写入 `${FCMD_HOME:-~/.fcmd}/ui/theme.json`；也可手动编辑该文件（下次启动生效）：

```json
{ "theme": "light" }
```

还可以用 `overrides`（全局）与 `apps.<窗口名>`（按窗口）覆盖调色板 token、字号与控件度量；窗口名即设置文件名（`llmw` / `wslmanw` 等），窗口段优先，非法值逐项忽略：

```json
{
  "theme": "dark-blue",
  "overrides": { "radius": 10, "font_body": 10 },
  "apps": {
    "llmw": { "accent": "#ff7a00" },
    "wslmanw": { "control_height_extra": 11 }
  }
}
```

可覆盖的键：调色板字段（`accent` / `background` / `muted` 等）、字号 `font_small` / `font_body` / `font_heading` / `font_title`，以及度量 `radius` / `control_height_extra` / `run_control_height_extra` / `button_pad_x` / `input_pad_x`。在窗口菜单里切主题只改 `theme` 字段，手写的覆盖段会原样保留。

删除该文件、写入非法主题名或 JSON 损坏时，窗口启动会自动回退到 `dark-blue`，不会影响工具本身运行。

`native` 贴近系统原生配色（Qt Fusion + 系统调色板），其余主题保持填充式按钮与统一圆角。

高 DPI（125% / 150%）下 Qt 自动按逻辑像素缩放，按钮 / 输入框 / 下拉 / 数值框的高度统一由字体行高推导（主题的 `metrics.control_height_extra`），避免「字变大、控件不变」。

窗口外壳（设置 / 几何 / 主题 / 关闭）由 `gui/shell.py` 的 mixin 组合，分页窗口与单页窗口不再各存一份；应用页面继承 `gui/page.py` 的 `AppPage`，页面状态按 `PAGE_KEY` 写到自己的状态栏分页，不会串页。共享控件统一放在 `gui/widgets/` 包（`text` / `tables` / `buttons` / `tabs` / `rows` / `cards` / `forms` / `metrics` / `log` / `storage` / `sidebar_list` / `splitter` 子模块），`from fcmd.gui.widgets import Card` 即可复用。

任务日志是公共组件：窗口骨架（`QtMainWindow` / `QtToolWindow`）统一继承 `gui/logdialog.py` 的 `LogChannelMixin`，把「任务日志…」（`Ctrl+Shift+L`）挂在每个窗口的「帮助」菜单里；应用只调用 `self.log(...)` 写日志，不再在页面、页签或分栏里自建日志区。日志窗口回放最近 1000 行并支持复制 / 清空 / 导出，关闭主窗口时一并收起。

窗口设置统一以原子方式写入（临时文件 + 替换），并在每次有效写入前保留一份同名 `.bak` 备份。主文件缺失、损坏或顶层不是对象时，读取会自动回退到 `.bak`。

#### 字体

界面字体候选顺序为微软雅黑 → 苹方 → Noto / 思源黑体 → 文泉驿，Qt 取系统第一个可用族；
日志等宽控件用 Cascadia / Consolas / DejaVu Sans Mono。

字体不随 fcmd 打包（避免发行包膨胀），需要时用 `fonttool` 按需安装到当前用户字体目录：

```bash
fcmd fonttool install          # 安装 Cascadia Code + Noto Sans SC（下载并校验 SHA256）
fcmd fonttool status           # 查看安装状态与字体目录
fcmd fonttool remove --all-managed
```

Windows / macOS / Linux 下 Qt 直接使用系统字体；需要额外字体时按上面的 `fonttool` 命令安装。

### 项目构建与发布

| 工具 | 别名 | 说明 |
|------|------|------|
| `pymake` | `pm` | 项目构建/测试/检查/发布全流程（b/t/tc/cov/bump/all 等） |
| `autofmt` | - | 代码格式化与检查（封装 ruff format/check） |
| `bumpversion` | - | 版本号自动管理（patch/minor/major + git tag） |
| `packtool` | - | Python 打包（源码/依赖/wheel/嵌入式 Python/zip/清理） |
| `pyprof` | - | Python 代码性能分析（`run`/`module`/`load`；cProfile 采集 + 单文件 HTML 报告：热点排行、调用关系、火焰图、模块聚合） |
| `piptool` | `pipt` | pip 包管理（安装/卸载/重装/下载/升级/冻结，通配符展开与受保护包过滤） |

### 文件与目录

| 工具 | 别名 | 说明 |
|------|------|------|
| `writefile` | - | 写入文本内容到文件 |
| `filedate` | - | 文件日期前缀处理（添加/清除） |
| `filetime` | - | 读取/设置文件时间戳（mtime/atime/ctime；`set` 支持 ISO 8601 或 `@Unix` 秒，需 `--confirm`） |
| `filelevel` | - | 文件等级标记重命名（PUB/NOR/INT/CON/CLA）；等级 / 括号映射直接读 `~/.fcmd/filelevel.json`（不存在时按默认值自动生成），手工编辑后立即生效 |
| `filerename` | - | 文件批量重命名（replace/insert/case） |
| `filesearch` | - | 文件名/内容搜索（支持正则与通配符） |
| `folderback` | - | 文件夹备份（自动清理旧备份） |
| `folderzip` | - | 压缩当前目录下所有子文件夹 |
| `hashfile` | - | 文件哈希计算（md5/sha256/sha1，支持目录批量） |
| `checksum` | - | 校验和计算器（Qt：字符串/文件 + MD5/SHA1/SHA256/SHA384/SHA512/Blake2b/Blake2s + 期望值比较，设置持久化到 `~/.fcmd/ui/checksum.json`） |
| `pathtool` | - | 路径处理（show/rel/norm/diff/join/kind，含绝对/相对判定） |
| `archivex` | - | 归档解压（zip/tar/gz/bz2，跨平台） |
| `zipencrypt` | - | ZIP AES-256 加密（pyzipper，批量；需 7-Zip/WinRAR 等支持 AES 的解压器），依赖 `fcmd[archive]` |
| `filecheck` | - | 文件完整性检查（本地磁盘/移动硬盘/NAS；0 字节/尾部零填充/断链/容器签名，视频剧集场景含缺失集数检测），依赖 `fcmd[filecheck]` |

### 文本与编码

| 工具 | 别名 | 说明 |
|------|------|------|
| `txttool` | - | 文本处理（case/count/sort/unique；count 含行/词/字符/字节数） |
| `asciitool` | - | ASCII 码表（char/code/table） |
| `codetool` | - | 编解码（Base64/URL/HTML/Hex/ROT13） |
| `casetool` | - | 命名风格转换（camel/snake/kebab/pascal） |
| `colortool` | - | 颜色换算（hex2rgb/rgb2hex/rgb2hsl/hsl2rgb），依赖 `fcmd[color]` |
| `convtool` | - | 单位换算（length/weight/temp/datasize） |
| `csvtool` | - | CSV 处理（show/select/to-json/from-json/merge） |
| `hashtool` | - | 字符串哈希（md5/sha1/sha256/sha512） |
| `idtool` | - | ID 生成（uuid/timestamp/random） |
| `jsontool` | `jsont` | JSON 处理（pretty/minify/query/sort） |
| `mathtool` | - | 数学计算（eval/sqrt/pow/factorial） |
| `padtool` | - | 文本对齐（left/right/center/justify） |
| `randtool` | - | 随机生成（password/number/string/bytes） |
| `regextool` | - | 正则表达式（match/find/replace/split） |
| `regexvalidate` | - | 正则校验（匹配/全匹配/findall/分组与正则特征分析，支持 ignorecase/multiline/dotall） |
| `regexvalidatew` | - | 正则校验器窗口版（Qt：实时校验、20 个典型示例、历史记录与语法帮助（`F1`，公共帮助窗口，完整说明见 [src/fcmd/help/regexvalidatew.md](src/fcmd/help/regexvalidatew.md)），设置持久化到 `~/.fcmd/ui/regexvalidate.json`） |
| `stattool` | - | 统计工具（mean/median/percentile/stddev/variance/summarize） |
| `textdiff` | - | 文本比较（行级 diff，统一格式输出） |
| `timetool` | - | 时间工具（now/parse/unix/fromunix/convert） |
| `calcdate` | - | 日期计算（add/workdays/diff/compare） |
| `urltool` | - | URL 解析（parse/query/addquery/baseurl） |
| `cryptool` | - | 文本对称加密（genkey/encrypt/decrypt，cryptography Fernet + PBKDF2-HMAC-SHA256），依赖 `fcmd[crypto]` |

### 数据格式

| 工具 | 别名 | 说明 |
|------|------|------|
| `xmltool` | - | XML 处理（pretty/extract/minify/validate） |
| `yamtool` | - | YAML 处理（pretty/get/keys/convert/validate，可转 JSON / TOML） |
| `inifile` | - | INI 处理（get/set/list/keys，基于 configparser） |
| `tomltool` | - | TOML 处理（get/keys/format/convert/validate，可转 JSON / YAML，基于标准库 tomllib） |

### PDF（可选依赖）

| 工具 | 别名 | 说明 |
|------|------|------|
| `img2pdf` | - | 图片合并为 PDF（文件/目录输入、A3/A4/A5/B5/letter/legal 页面、DPI 与 EXIF 方向校正，Pillow 随主包安装） |
| `img2pdfw` | - | 图片转 PDF 转换器窗口版（Qt，文件/目录批量、页面尺寸与 DPI 可调、进度与日志） |
| `pdfcrypt` | - | PDF 批量加密/解密（扫描目录、按加密状态筛选、并发处理；加密输出 `.enc.pdf`，解密输出 `.dec.pdf`），依赖 `fcmd[pdf]` |
| `pdfcryptw` | - | PDF 加密解密窗口版（Qt，目录与密码输入、递归与并发可调、进度与日志），依赖 `fcmd[pdf]` |
| `pdfsplit` | - | PDF 分割（按份数 / 每份页数 / 页码范围提取，支持 `1,3-5,7-` 语法），依赖 `fcmd[pdf]` |
| `pdfsplitw` | - | PDF 分割窗口版（Qt，三种模式、进度与日志），依赖 `fcmd[pdf]` |
| `pdftool` | - | PDF 处理（merge/split/compress/encrypt/decrypt/extract/ocr/attach/compare/layout 等 18 子命令），依赖 `fcmd[pdf]`，OCR 需 `fcmd[ocr]`；产出文件的子命令支持目录批处理（`--recursive` / `--skip-existing` / `--silent`） |

### 办公文档（可选依赖）

| 工具 | 别名 | 说明 |
|------|------|------|
| `docdiff` | - | 对比两个 doc/docx 文档（调用本机 Word 生成带修订标记的对比文档，标题、original/revised 模式与是否显示修订可设），依赖 Windows + Word + `fcmd[win32]` |
| `docdiffw` | - | 文档对比窗口版（Qt，旧/新文档与输出选择、标题/模式/显示修订设置、后台对比与日志，设置持久化），依赖 Windows + Word + `fcmd[win32]` |
| `pptmake` | - | PPT 模板生成（`presets`/`init`/`inspect`/`export`/`import`/`validate`/`doctor`/`build`；二十四种版式 + 六套风格 + 八种场景模板 + 四种装饰，模板 JSON 导入导出，可渲染为 `.pptx` / `.potx` / PDF 或从 `.pptx` 反向导入主题、文字、多图、多表、字号阶梯、行距与裁剪焦点），导出依赖 `fcmd[ppt]` |
| `pptmakew` | - | PPT 模板设计器窗口版（Qt 侧边栏分页：`设计` 页缩略图排序器 + QPainter 实时预览 + 「内容 / 版式 / 备注」检查器，`样式` 页风格 / 画幅 / 装饰 / 字体 / 页脚 / 六色配色 / 设计令牌编辑 + 实时预览；支持撤销重做、自动草稿、图片 / 要点层级 / 页内强调色、页脚页码与 Logo、字体选择、F5 放映、页码选择导出与 PDF，设置持久化到 `~/.fcmd/ui/pptmakew.json`），导出依赖 `fcmd[ppt]` |

### 多媒体（可选依赖）

| 工具 | 别名 | 说明 |
|------|------|------|
| `img2ico` | - | 图像/SVG 转 ICO/ICNS（多尺寸、质量档位、目录批量），SVG 输入依赖 `fcmd[svg]` |
| `img2icow` | - | 图像转 ICO 转换器窗口版（Qt，单文件/目录批量、尺寸与质量可调），SVG 输入依赖 `fcmd[svg]` |
| `ncmconvertw` | - | NCM 音乐解锁转换器窗口版（Qt，批量添加/目录导入、后台逐文件解锁为 mp3/flac、进度与失败明细），依赖 `fcmd[crypto]` |
| `imagetool` | `imaget` | 图片处理（resize/crop/rotate/flip/convert/watermark/compress/info/exif/histogram/colors，Pillow 随主包安装） |
| `videoconv` | - | 视频格式转换（mp4/mkv/avi/mov/wmv/flv/webm/gif；编码器、比特率、帧率、缩放、CRF、预设与外部音轨可配，支持 `*`/`**` 通配符批量），依赖系统 ffmpeg |
| `videoconvw` | - | 视频转换器窗口版（Qt，文件/输出目录选择、格式与编码参数可视化、进度与日志实时回传、可中断），依赖系统 ffmpeg |

### 系统与进程

| 工具 | 别名 | 说明 |
|------|------|------|
| `alarmclock` | - | 定时提醒（Qt）（大号数字时钟面板 + 强调边框 + 放大字体与操作控件 + 宽高自适应缩放（不出现滚动条）+ `HH:MM:SS` 闹钟 + 分钟快捷延时 + 到点置顶闪烁提醒 + 每天重复，设置持久化到 `~/.fcmd/ui/alarmclock.json`） |
| `cmderw` | - | 双面板文件管理器窗口版（Qt，Total Commander 风格：顶部菜单栏按文件/选中/视图/工具/命令/配置/帮助分组、按选择数与面板状态动态启用；左右面板独立历史与多标签页（Ctrl+T/Ctrl+W/Ctrl+Tab，至少保留一个标签；支持锁定、关闭其他、重命名标签与选择记忆）、Ctrl+D 书签、Alt+Down 历史跳转、Alt+Left/Alt+Right 后退/前进，视图→同步浏览（Ctrl+Shift+S，一侧导航对侧按相同相对动作跟随）、视图→分支视图（Ctrl+B，递归平铺文件并显示相对路径，复制保留结构）、文件/右键「打开方式…」（最近程序持久化），F5 复制/F6 移动进入传输队列（逐项进度/按项取消/失败重试，可暂停恢复、任务内并行 1–8），Ctrl+Shift+C 目录比较（仅文件名/按大小/按时间（2 秒容差）/按内容，包含与排除掩码、仅比较文件）与预演式目录同步（左→右/右→左/双向镜像，总是覆盖/仅较新覆盖/跳过冲突，逐项勾选与全选/反选，复制入队、删除走回收站，执行后结果窗口），Ctrl+Q 内嵌快速查看（文本/图片/PE 与二进制，限读并提示截断；编码自动探测与手动切换、十六进制视图、图片缩放与适应窗口）、Ctrl+F8 只读目录树（跟随活动面板）、视图模式（Ctrl+F1 简要 / Ctrl+F2 详细 / Ctrl+Shift+F1 缩略图，每个标签独立记忆模式与列宽，详细列顺序固定、宽度可拖拽并持久化；缩略图异步加载 + Canvas 虚拟化 + 内存 LRU，PNG/GIF/PPM/JPEG/BMP/WebP/TIFF/ICO 统一由 Pillow 解码，非图片、超大或解码失败的文件显示类型徽标）、Ctrl+Enter 命令行栏（上下键历史与草稿恢复、Tab 补全首个路径/命令 token，删除类命令二次确认）、配置→颜色规则（按掩码/大小/类型/时间，持久化），F7 新建/F8 删除到回收站/Shift+F8 永久删除/F2 重命名/F3 查看，Num+/Num- 按掩码选择、Ctrl+S 快速过滤、定义过滤器（包含/排除掩码持久化）、Ctrl+M 多重命名工具（名称/扩展名掩码与日期时间占位符、普通/正则查找替换、大小写、计数器排序与补零、可勾选预览并标出冲突/非法/超长/覆盖、预设保存加载删除并持久化，分支视图可用）、Space 统计大小、「查找重复文件…」（大小预筛 + 哈希确认，可删除或移动），Ctrl+H 显示隐藏文件（菜单勾选同步），Alt+F5 打包/Alt+F9 解压、压缩包浏览与写入（Enter 进入、Backspace 逐级退出，F3/快速查看临时解压，F5/F6 按包内结构导出；zip/tar 可新增/删除/改名并设置压缩级别 0–9 与 zip AES-256 密码，7z/rar 仍只读）、文件分割/合并（按大小或份数、`.sha256` 校验）、Ctrl+F 搜索（区分大小写/整词/按大小与时间范围过滤，结果落入可排序临时面板并可直接复制/移动/删除/加入选择；归档视图内搜索成员名与内容，流式读取并跳过加密/超大成员）、路径栏卷下拉（盘符/挂载点与剩余空间，点击切换）、哈希与属性（批量修改时间戳、Windows 只读/隐藏切换）、用户命令（配置→用户命令…增删改/上下移/试运行，`%P`/`%T`/`%N`/`%S`/`%L` 占位符展开，可挂菜单/工具栏/右键并持久化）、生成与校验校验文件（`.sha256`/`.sha1`/`.md5`/`.sfv`，逐项列 OK/FAIL 与原因）、两个文本文件并排只读比较（增删改着色、行号对齐、同步滚动）、配置→主题（内置调色板写入设置，重开生效，非法值回落默认）、启动参数 `--left`/`--right`/`--select`（相对路径与非法路径容错），复用 archivex / infras.hashing / infras.fs，设置持久化到 `~/.fcmd/ui/cmderw.json`） |
| `envw` | - | 环境变量编辑器窗口版（Qt，参考 Rapid Environment Editor：用户/系统/当前进程作用域、搜索、新建/编辑/删除/重命名、PATH 逐条路径编辑、变量引用展开预览、JSON 备份恢复，设置持久化到 `~/.fcmd/ui/envw.json`） |
| `fonttool` | - | 推荐字体按需安装与管理（list/status/install/remove）：默认 Cascadia Code + Noto Sans SC，下载后校验 SHA256 并保存 OFL 许可证，安装到当前用户字体目录，不内置进发行包 |
| `sysinfo` | - | 系统信息收集（Python/平台/内存/磁盘/CPU，psutil） |
| `portcheck` | - | 端口占用检查（`c`）、扫描（`s`）与终止占用进程（`k`，需 `--force` 才执行；不带 `--pid` 则终止该端口全部有效占用进程，带 `--pid` 只终止指定进程，不带 `--force` 只列候选/预演，支持 `--dry-run`）；socket 探测 + psutil 查询占用进程 PID/名称/用户/exe/命令行，跨平台 |
| `taskkill` | `taskk` | 按名称终止进程（psutil terminate → kill）；与系统命令同名，仅 `taskk` 生成全局脚本 |
| `which` | `wch` | 查找可执行命令路径；与系统命令同名，仅 `wch` 生成全局脚本 |
| `clr` | - | 跨平台清屏 |
| `screenshot` | - | 跨平台截图（Windows PowerShell / macOS screencapture / Linux gnome-screenshot） |
| `reseticoncache` | - | 重置 Windows 图标缓存（非 Windows 打印提示） |
| `reshack` | - | PE 资源查看与修改（list/extract/replace/export-all；Icon/Bitmap 导出自动补 ICO/BMP 头，替换前自动备份，依赖 `fcmd[pe]`） |
| `reshackw` | - | PE 资源编辑器窗口版（Qt 侧边栏分页：资源页行卡平铺 + 类型筛选 + 行内展开文本/十六进制/图像预览（图像支持缩放/适应窗口、Ctrl+滚轮及右键复制/保存），行内导出/替换；文件页放文件信息、最近打开与全部导出；任务日志从「帮助 → 任务日志…」打开；设置持久化到 `~/.fcmd/ui/reshackw.json`，依赖 `fcmd[pe]`） |
| `peview` | - | PE 文件解析与安全编辑（stdlib，无第三方依赖）：info/headers/sections/directories/imports/exports/resources/relocations/debug/hex/check/fields；`edit` 默认预演，`--apply` 才写入并自动备份 `<文件名>.backup[N]`、写后重解析校验，结构性字段一律拒绝 |
| `pevieww` | - | PE 查看/编辑窗口版（Qt：分类树 + 详情 + 十六进制视图，字段编辑对话框常驻风险说明并要求确认，写入前自动备份、写后自校验，设置持久化到 `~/.fcmd/ui/pevieww.json`） |
| `filesync` | - | 文件夹比较与同步（参考 FreeFileSync）：`compare` 按时间与大小/仅大小/内容比较左右目录，`sync` 支持双向/镜像/更新三种模式；包含/排除通配符与跳过隐藏文件，`--preview` 预览，冲突项（时间相同但内容不同）自动跳过 |
| `filesyncw` | - | 文件夹比较与同步窗口版（Qt：侧边栏「比较 / 结果」分页（可折叠、按页隔离的状态栏），左右目录磁盘卡与中间「交换左右」，比较/同步模式与过滤、差异表与计划动作着色、后台比较与逐项同步进度、预演不写盘、冲突跳过、JSON 配置载入/保存，设置持久化到 `~/.fcmd/ui/filesyncw.json`） |
| `filescan` | - | 目录敏感内容扫描：关键词/正则/文件名/路径/时间/大小/文件类型/元数据/词典/哈希/高熵规则（可带校验器与命中阈值）与 and·or·not·near 表达式组合，后缀白名单（默认常见文本后缀，`--force-ext` 可强制扫描名单外后缀）、并行扫描与取消、按文件聚合命中并默认打码，支持文本/JSON/CSV 报告、规则集 JSON 导入导出、扫描配置复用（`scan --save-config` / `run --config`）与重复扫描缓存（`--no-cache` 关闭、`--clear-cache` 清理，报告区分实扫/复用）；统计区分「范围外」与「读取后跳过」，0 命中时给出白名单/规则诊断；帮助与示例见 [src/fcmd/help/filescan.md](src/fcmd/help/filescan.md) |
| `filescanw` | - | 敏感内容扫描窗口版（Qt：侧边栏「扫描 / 结果 / 规则 / 设置」分页（可折叠、按页隔离的状态栏）、扫描页改为任务列表（首项虚线添加任务，每行固定目录、扫描按钮居首加宽、单独开始/停止扫描，扫描按钮旁「更多扫描方式」菜单提供增量扫描（只重扫变更文件）与全量重扫（忽略缓存重读）、查看该任务结果、展开详情，扫描时间与命中摘要标签紧跟目录（折叠即可见），移除 / 清空固定在右上角且不确认，同名任务自动区分，旧 `paths` 自动迁移）、结果页任务下拉菜单标明 / 切换任务归属并可切回，状态栏进度与速度/剩余，设置页扫描范围表单与可编辑后缀白名单、扫描配置导入/导出、扫描缓存开关与清理，扫描结果按任务持久化，规则表（关键词 / 正则 / 文件名 / 路径 / 修改·创建·访问时间 / 大小，校验器与命中阈值，名称前显示 id）与组合式列表（可嵌套引用、单独启停，未启用组合式仍可作构件），命中树四列（文件 / 规则、严重级、行号、上下文；引擎 / 耗时并入文件行摘要）、首批 1000 行 + 子命中展开懒加载 + 加载更多、上下文换行完整显示且命中段带底色、紧凑模式（任务行 / 表格 / 结果上下文单行，可关）、跳过项默认隐藏且可开关显示、选中行定位文件与复制命中 / 扫描说明（默认打码，勾选导出/复制原文取原文）、规则/路径筛选、打码导出，添加任务 / 导入导出的文件对话框记住上次目录、「帮助 → 使用帮助」（`F1`）打开公共帮助窗口，设置持久化到 `~/.fcmd/ui/filescanw.json`） |
| `renamer` | - | 批量重命名（规则流水线）：`replace` 正则替换、`reorder` 用 `{0}/{1}/{name}` 重排捕获片段、`move` 把匹配文本搬到开头/结尾/锚点/指定位置，另有 `insert`/`case`/`sequence`；规则用 JSON 或 `@文件` 传入，`preview` 预览、`apply` 两阶段执行（支持互换与仅大小写改名），预览标记未变化/非法/冲突 |
| `renamerw` | - | 批量重命名窗口版（Qt：目标文件/目录列表、规则表增删改与上下移、正则/重排/搬移/插入/大小写/计数器表单、旧名→新名预览与冲突着色、两阶段执行与本次撤销、规则 JSON 导入导出；「帮助 → 使用帮助」（`F1`，公共帮助窗口）内含规则说明与五组典型示例，可一键载入，详见 [src/fcmd/help/renamerw.md](src/fcmd/help/renamerw.md)，设置持久化到 `~/.fcmd/ui/renamerw.json`） |
| `dynacalc` | - | 装药密度/尺寸/工艺缺陷 → 爆轰传递的参数化算例（不做物理求解）：YAML 参数矩阵（主矩阵 48 组 + 五项补充组 + 典型工况 01/02/03）与 `dynacalc-model/1` 模型映射（几何/拉拔/密度场/间隙/脱粘），按 LS-DYNA 关键字模板生成可复现 deck，调度求解（`--plan-only`、假求解器、并发/超时/重试/续跑），回收 glstat/matsum/history 输出 CSV/JSON/文本汇总与两工况对比，四项工程门控（阈值可配，属工程建议值）；一键演示 `fcmd dynacalc demo`（示例参数 → 生成 → 假求解 → 汇总 → 对比 → 门控，可接 paramcad 模型与 paramesh 网格，最短命令见 [docs/cli.md](docs/cli.md)）；不含任何真实配方或材料参数，未填项一律 TBD，详见 [docs/adr/0020-dynacalc.md](docs/adr/0020-dynacalc.md) 与 [docs/dynacalc-model-contract.md](docs/dynacalc-model-contract.md) |
| `dynacalcw` | - | 参数化算例窗口版（Qt：参数/模型/输出/模板/求解器选择，工况清单预览，生成 deck、dry-run、执行、作业状态、汇总与门控，设置持久化到 `~/.fcmd/ui/dynacalcw.json`） |
| `iptool` | - | IP 地址工具（parse/subnet/validate） |
| `nettool` | - | HTTP 客户端（GET/POST/HEAD，状态码/响应头） |
| `urlcheck` | - | URL 可访问性与访问速度检测（HEAD/GET 探测 + 并发测速排序，供镜像源选优） |
| `websave` | - | 网页内容保存（主页及同源相关子页面，过滤广告/静态资源） |
| `lscalc` | - | LS-DYNA 计算（run/mpi/status） |
| `dockercmd` | - | Docker 操作（login/push/pull，镜像仓库通用） |

### LLM 与模型

| 工具 | 别名 | 说明 |
|------|------|------|
| `llmbench` | - | OpenAI 兼容服务吞吐实测独立命令（`--name 服务名` 读本机服务状态，或 `--base-url` 直连任意兼容服务；`--prompt-tokens N` 模拟长上下文） |
| `llmchat` | - | OpenAI 兼容服务多轮流式对话独立命令（走 `/v1/chat/completions` SSE 并维护 `messages` 历史，兼容思考型模型的 `reasoning_content` 流；`--name` 读本机服务状态或 `--base-url` 直连；`--prompt` 单次提问，省略时进入交互模式，`/clear` 清空历史、`/exit` 退出） |
| `llmconvert` | - | HF safetensors 转 GGUF 独立命令（复用引擎目录内 `llama.cpp*.zip` 或在线源码，可选 `--quant` 再量化、`--tag` 指定源码版本） |
| `llmdoctor` | - | 运行环境体检独立命令（GPU / CUDA / 引擎 / 模型 / 端口 / 磁盘 / VC++ 运行库） |
| `llmdown` | - | 大模型仓库下载（`search`/`info`/`local`/`files`/`mirror`/`download`；ModelScope 搜索与详情、本地模型扫描，ModelScope 优先 + hf-mirror 兜底，两源同名分片实测吞吐自动选优，rich 展示进度/速度/剩余时间，支持 Range 断点续传、已存在跳过与 sha256 校验；未指定 `--quant` / `--file` 时默认整仓下载（配置 / 分词器 / LoRA 一并拉取，避免漏项）；`--quant UD-Q4_K_XL` 只下该量化的分片与 mmproj，并自动带上同仓库的 VAE / CLIP / T5 / 文本编码器组件（识别不出角色的 safetensors 不随量化拉取），`--all-quants` 仅为兼容开关；下载全部文件成功后写入大小 / sha256 完成记录（`.fcmd-download.json`），重启按记录判定已完成，残留 `.part` 不再误判为下载中） |
| `llmengine` | - | llama.cpp 引擎管理独立命令（`list`/`releases`/`install`/`use`/`check`/`inspect`；`releases` 列出 GitHub 上带 Windows 预编译包的版本与可用变体并附变体适用说明（`--assets` 展开资产名），`install --asset` 按选中资产下载/安装、`--zips` 一次解压引擎包 + cudart 运行库包；引擎下载默认优先国内镜像（`gh-proxy.com` / `gh-proxy.net`，失败自动回退 GitHub，`FCMD_GITHUB_MIRROR` 可覆盖或设为 `direct` 只用直连）、请求带超时；切换默认引擎、验证可运行、检查 zip 离线包类型/内容/CRC 完整性；窗口内入口在 `llmw` 设置页的「引擎」分页，提供版本列表下载） |
| `llmenv` | - | 路径与配置独立命令（`show`/`add`/`remove`/`reset`/`list`/`env`；打印 `FCMD_HOME` 目录布局、设置单一模型目录、列出服务状态、输出 `OPENAI_*` 环境变量；`FCMD_SERVE_DIR` / `FCMD_CONFIG` / `FCMD_ENGINES` 可分别覆盖服务目录、配置文件与引擎根目录；模型 / 引擎 / 服务目录统一由 `config.json` 落盘，转换产物默认写入模型目录下的 `converted` 子目录，旧多值配置与旧工作目录配置在读取时迁移或提示） |
| `llmmodel` | - | 模型扫描独立命令（`list`/`find`/`vram`；列出 GGUF、按量化定位文件、估算显存占用） |
| `llmpaint` | - | 本地扩散模型文生图独立命令（托管 stable-diffusion.cpp 的 `sd-server`；`models` 按角色 / 家族列出扩散模型与 VAE、文本编码器，`gen` 生成 PNG 并保存，`serve`/`stop`/`status` 管理常驻服务，`engine-list`/`engine-install`/`engine-use`/`engine-check` 管理画图引擎；默认 `127.0.0.1:1234`，出图写入 `${FCMD_HOME:-~/.fcmd}/paint/out`） |
| `llmqnt` | - | GGUF 量化（调用 `llama-quantize` 批量生成 Q2_K…Q8_0 与 IQ1_S…IQ4_XS 共 25 种量化版本；默认 Q4_K_M/Q5_K_M，输出到模型目录下的 `converted` 子目录，自动去掉输入文件 `-F16` 后缀，已存在输出默认跳过，`--overwrite` 强制重跑，`--out-dir` 指定输出目录，`--quantize-exe` / `FCMD_LLAMA_QUANTIZE` / 已装引擎 / PATH 依次解析量化器） |
| `llmserve` | - | 服务生命周期独立命令（`plan`/`start`/`stop`/`status`/`logs`；打印启动计划与显存估算、拉起引擎等待 `/health`、停止进程树、查看状态与日志；OpenAI 模型别名默认取 GGUF 文件名，可用 `--alias` 覆盖；`--tune auto/default/throughput/long-context/low-vram` 按实测预设调整 batch、并发槽、HTTP 线程与 KV 类型；`llmdown` 下载已量化模型时可用 `--quant UD-Q4_K_XL` / `--file` 精确选择，`--all-quants` 保留整仓下载） |
| `llmw` | - | LLM（原 LocLLM）：本地 LLM 服务管理窗口（Qt；3.11+ PySide6 / 3.10 PySide2，侧边栏分页：概览 / 模型 / 运行 / 对话 / 工作流 / 设置；工作流页用类型化节点链编排提示词 → LLM 润色 → sd.cpp 出图 → 保存，带内置模板与节点缓存（左侧工作流列表与对话页同构；右侧只保留「名称 + 任务属性」配置，场景由节点链自动判定，节点参数分常用 / 更多参数两层；「智能推荐」按场景、任务属性与当前参数匹配 LLM 与画图模型组合并给适配分，一键写回节点参数与运行页图像配置）；与 CLI 共用同一份配置与窗口设置）：概览页展示 CPU / GPU / 内存（首次检测写入配置，标题旁可重新检测），系统信息右侧用 GPU / CPU / 内存三块分段格图（格图 + 占用率，按余量分档配色：充足绿 / 偏紧琥珀 / 告急红）实时显示系统占用，三块统一为「主格图 + 副条」：主格图是设备占用，副条是该设备上另一维度（GPU 显存 / 服务进程 CPU / 内存交换），副条上方小字标出已用 / 总量与百分比，标题后小字提示功耗、频率、内存已用，主格图 + 占用率保持紧凑；系统信息底部「运行中的模型」逐个列出运行中的服务（含画图 sd.cpp 模型，画图行用生成进度代替 tok/s），把实时性能（解码 tok/s 大字 + 预填充 / 请求队列 / KV / 累计 tokens 小字、监控中 / 采样失败胶囊）绑定到各自的模型行，不再单独占一块「实时性能」面板，按硬件推荐模型与启动配置（性能来源用预测 / 实测胶囊标签，性能测试后优先用实测值；每条按显存余量 / 上下文 / KV / 解码速度打分，左侧圆形评分框与行边框按档位配色；推荐列表在卡片内独立滚动，页面高度不足时不叠加整页滚动条，启动服务按钮固定在列表卡片外）；运行页按「文本 / 图像」胶囊页签分页（无页签基线横条，页签与内容同底色衔接）：文本页使用 llama.cpp 启动参数表单（模型下拉列出全部 LLM，含对话 / 编程 / 推理），用模型下拉框列出 GGUF，识别精度并在选中后给出标签、接入地址、调优与显存适配建议，模型卡片下方按当前推理引擎与硬件 / 驱动给出适配提示（兼容 / 仅 CPU / GPU 不兼容 / 缺 mmproj / 受限）；图像页签与文本同构，顶部「选择模型」卡片（扩散模型下拉与 LLM 模型下拉同款自绘弹层与「✓ 已启动」标记，运行状态落盘、退出应用后重开仍复原，无「未找到扩散模型」占位项，模型行不再放状态胶囊 / 说明行，运行状态只看下拉标记与按钮文案；后台端口探针能识别状态文件丢失或外部启动的服务——端口可达但未登记时按钮变「停止服务」并确认后结束残留 sd-server，明细在概览页「运行中的模型」；+ 启动 / 停止 / 重启，按钮文案与配色对齐 LLM 服务，画图说明 / 缺模型提示统一写到底部状态栏；选择主模型后自动按家族配对 VAE / 文本编码器组件，模型卡片下方提示扩散模型与当前 sd.cpp 后端 / 硬件驱动的适配结论（兼容 / 仅 CPU / GPU 不兼容 / 家族未知 / 受限），模型组件行只保留「下载缺失组件」动作，不再单独显示模型家族 / 大小文字），下方「启动参数」卡片（加载方式、组件、CPU 卸载 / VAE 分块 / Diffusion FA、额外参数、命令预览、服务端口 / 自动启动）；运行页顶部用模型下拉框选择 GGUF（下拉项仅对已启动模型显示绿色「已启动」，默认恢复上次运行模型，每个模型的启动参数分别持久化），右侧按钮随所选模型显示启动服务或停止服务；档位与调优整合为带说明和主题色的「运行模式」方块选项（速度红 / 均衡蓝 / 长上下文绿 / 超长上下文琥珀 / 省显存灰），KV 也提供带说明选项，切换后同步高级参数；服务名自动按模型 / 运行中服务推导，无需手填；配置监听地址 / 端口 / 线程与高级参数（上下文 / KV / ubatch / 别名 / 并发槽 / HTTP 线程 / API Key / 等待就绪）；启动参数卡片提供只读启动命令预览、自定义启动参数输入与「保存参数」/「填入当前参数」（填入内容与预览命令一致，省略可执行文件 / 模型 / mmproj，不会重复追加）；启停与重启操作集中在顶部模型卡片（重启按钮仅在服务运行时可用，按当前参数停止并重新启动），不再保留底部操作栏；对话页左侧为对话历史栏（顶部新对话、下方可切换历史，底部支持删除当前与清空全部），对话框底部工具行只放 ⚙（模型与生成配置）、「对话」「画图」与发送，不再放模型胶囊；状态说明统一显示在窗口底部状态栏（按分页切换，切回对话页时恢复服务登记 / 生成进度 / 历史操作提示）；⚙ 里选已登记服务时地址 / 模型 / API Key 由运行页启动配置自动回填并只读展示（不重复填写），勾选「自定义接入」才展开手填（接外部 OpenAI 兼容服务）；生成参数（系统提示 / 输出上限 / temperature）与画图采样只在 ⚙ 里（配置窗口贴合内容，画图采样默认折叠、展开才长高），左侧「＋ 新对话」与运行页「启动服务」同尺寸，支持流式回复、思考过程单独展示、Ctrl+Enter 发送与导出 Markdown；画图并入对话页：对话 composer 提供「画图」启用项（勾选后发送提示词即出图，状态持久化），出图由 stable-diffusion.cpp 的 `sd-server` 完成（扫描扩散模型并按家族表配对 VAE / CLIP / T5 / 文本编码器（缺 VAE / 文本编码器时可直接点「下载缺失的 VAE…」从 Comfy-Org / 官方仓库补齐（也可用额外参数 --vae / --llm 指定本地路径），「画图」分类在线检索同时覆盖 Z-Image / z_image 写法），可切换 checkpoint / diffusion 加载方式与 CPU 卸载 / VAE 分块 / Diffusion FA、额外参数，生成前按组件指纹自动重启服务，PNG 保存到可配置出图目录），生成结果作为图片消息写进当前对话（历史只存路径）；画图设置分两处：采样参数（尺寸 / 步数 / CFG / 采样器 / 种子 / 批量）与输出目录合进对话的「模型与生成配置」窗口，引擎 / 模型组件（主模型、VAE / CLIP / T5 / 文本编码器、加载方式、CPU 卸载 / VAE 分块 / Diffusion FA、额外参数、命令预览、服务端口 / 自动启动）在运行页「图像」页签的「画图引擎配置」里，两处写同一份 `ui/llmw.json` 的 `paint` 字段；画图引擎（sd.cpp）的状态与「安装引擎…」（版本 / 变体下载、本地 zip 导入）挂在运行页「图像」页的「画图引擎」卡片；服务日志与性能测试都从顶部「帮助」菜单以非模态窗口打开：服务日志回放本次会话最近 1000 行，支持复制 / 清空 / 导出；性能测试支持短对话 / 长输出 / 代码补全 / 长上下文 8K / 32K / 并发 4 路，可选择被测服务、调重复次数 / 超时 / 输出上限并导出 CSV；设置页存储 / 推理引擎（llama.cpp）/ sd.cpp 引擎卡片分别维护模型目录列表、llama.cpp 引擎目录与 sd.cpp 引擎目录（单一来源；模型目录可登记多个，参考 Steam 用并排磁盘卡显示盘符 / 文件系统 / 剩余空间，首个为主目录即下载与转换产物落点，可添加 / 移除 / 设为主目录；画图 / 视频 / 音频共用同一个 sd.cpp 引擎目录与默认 tag，只留一张卡）；两张引擎卡片同构：紧凑单行显示已安装引擎（可执行文件、右侧默认状态或设为默认按钮、本机适配标签（适配 / 需 N 卡 / 驱动过旧 / 需 Vulkan / 需 AMD…，悬停显示驱动版本与最低要求）、CUDA / CPU 类别胶囊，画图引擎为后端胶囊）、列表随内容伸缩超过 6 行才滚动、空态由提示行承接，sd.cpp 引擎卡片提供引擎目录 / 打开 / 安装引擎… 与已安装列表（版本号取 release 资产名、后端胶囊按 engine.json / tag 解析，支持设为默认与双击行设为默认），引擎卡片「刷新」与标题同行靠右，目录行右侧提供「下载引擎」（GitHub 版本列表 + 变体选择 + 进度，对话框贴合内容、无多余留白 / 滚动条；获取版本期间只显示加载条与占位下拉，不出现下载按钮 / 进度条）、「导入目录」（复制到引擎目录）与「导入压缩包」三个入口，列表按内容伸缩、超过 6 行才滚动。窗口位置与大小（客户区，不含窗口装饰）记忆到 `~/.fcmd/ui/llmw.json`，避免每次启动因标题栏 / 边框叠加而漂移；切到模型页的本地扫描 / 在线列表加载与概览页硬件检测都在状态栏右侧显示带已用时的进度条（多任务聚合、不遮挡左侧状态文字）；模型页含 ModelScope 在线浏览（顶部按适合本机 / 全部 / 文本（对话 / 编程 / 推理，含 GGUF 社区量化仓库）/ 图像（看图 / 画图）/ 视频 / 音频筛选，另有来源（在线 / 已下载 / 全部来源）、发布方过滤与同名折叠（选项写入 llmw.json，下次启动恢复）；浏览结果为自定义列表行（标题显示模型名与发布方胶囊，副标题显示系列 / 任务，副标题行显示系列 / 任务，发布时间紧接其后；已安装 / 部分下载 / 仅本地 / UD / 不可转换 / 不可量化 / 已转换与量化精度胶囊同排展示（量化标签最多 4 个，其余折叠为 +N）；上一页左侧提供加宽的 250ms 防抖名称搜索框（走 ModelScope 服务端检索，`unsloth` 等组织名与不在当前页的新发布模型也能搜到），后接按下载量 / 发布时间 / 更新时间 / 星标 / 综合评分排序下拉，默认按下载量倒排；在线列表带 10 分钟内存 + 磁盘缓存（陈旧先回显再后台刷新），筛选条右侧「更新模型」可绕过缓存强制刷新并重扫本地，状态栏常驻显示最近更新时间，其右侧「导入模型」支持导入 GGUF 文件或模型文件夹（文件夹会识别 tensors / GGUF / diffusers / unknown 类型并给出导入或导入并转换选项）；未下载完的模型按钮显示「继续下载」并标出已下载进度；已全部下载完成的模型不再显示下载按钮（未完成显示「继续下载」、未安装显示「下载」，点击默认整仓下载、也可改选 UD 等单个量化；本地一级目录无法确定远程仓库时名称行显示「仅本地」胶囊且不建下载按钮），行内删除按钮已移除（删除统一走「模型管理」对话框），「模型管理」对话框列出全部本地模型（完整 / 未完成 .part），支持多选移除、清理未完成下载、空目录与模型列表缓存，已安装且匹配用途分类的置顶并按评分排序，下载弹窗默认选中「全部文件（整仓，避免漏项）」，也可改选单个量化（含 `UD-Q4_K_XL` 等动态量化）只拉取对应分片与 mmproj 及同仓库的 VAE / 文本编码器组件（仓库没有量化 GGUF 时不再静默整仓下载：自动探测同名 `-GGUF` 兄弟仓库并提示改下量化，找不到则按整仓体积确认后才开始），可转换模型显示「转换」按钮，已转换模型在名称行显示「已转换」胶囊，可量化模型提供「量化」并按名称下方标签显示已有精度（量化菜单对已量化精度打勾置灰并标注「已量化」，不可重复选用），有可用量化 GGUF 的仓库额外提供「启动服务」快捷按钮（默认选上次启动过的量化精度并在精度标签注明「· 上次启动」，多精度可弹出菜单切换后直接启动）；已下载扩散主模型（Flux / Qwen-Image 等）同样显示「启动服务」，点击切到运行页「图像」并启动 sd.cpp），展开行就地查看分页详情（「详细信息」元数据 + 「文件列表」路径 / 大小，切到文件页签时后台读取，文件可多选后「下载所选」单独拉取），行内「下载」/「转换」/「量化」按钮在底部右侧显示进度；下载源默认「自动测速」（两源实测吞吐选优 + 兜底源）、并发默认 / 上限 8，支持多模型并行下载（默认同时 2 个、可设 1–4，超出排队并在空闲后自动开始，连接数按并发分摊），选源结果与实测吞吐写入日志与状态栏；下载源 / 并发 / 校验 / 掩码与转换精度 / 解释器 / 脚本 / 覆盖在设置页维护并自动保存）、行内转换与量化（也可用 `fcmd llmdown` / `fcmd llmconvert`） |

**启动排错**：若模型启动失败且引擎日志出现 `unknown model architecture: 'xxx'`，说明当前 llama.cpp
引擎版本过旧、不认识该模型架构（例如 Qwen3-MoE 的 `qwen3moe`），换启动参数无效；请用
`fcmd llmengine install <新 tag>` 安装新版引擎后 `fcmd llmengine use <tag>`。引擎日志位于
`${FCMD_HOME:-~/.fcmd}/serve/logs/<服务名>.log`；llmw 的启动失败弹窗会直接给出升级命令与日志路径，
而不是只贴一段日志尾部。

### 开发环境

| 工具 | 别名 | 说明 |
|------|------|------|
| `gittool` | `gitt` | Git 操作（add+commit 要求已初始化仓库、`i` 初始化并提交、init-submodules/clean/push/pull；暂存默认跳过 `~$*` / `.~lock.*#` / `*.tmp` 这类办公文档临时产物） |
| `envdev` | - | 开发环境一键配置（分组入口 lang/app/mirror/check/all，镜像按服务（pip/conda/rustup/cargo/go/maven/npm）独立自动选优：以真实构件实测下载吞吐排序并可识别限速/门户页，避免误选「延迟低但被限速」的镜像；另含教育网镜像探测（动态拉取 MirrorZ 列表）与 `mirror --service <服务>` 测速、`--apply` 自动应用，以及工具链安装，Linux 含系统依赖） |
| `mirrortool` | - | 镜像源独立入口（薄壳，实现与 `envdev mirror` 共用）：教育网镜像站点探测；`--service <服务>` 对 pip/conda/rustup/cargo/go/maven/npm 实测下载吞吐排序并推荐最快镜像，`--apply` 立即写入对应服务配置 |
| `mirrortoolw` | - | 镜像搜索与配置窗口版（Qt）：服务镜像测速排序与一键应用、MirrorZ 教育网镜像站点探测二合一；结果按镜像名/地址实时过滤，展示延迟与实测吞吐并高亮推荐项，配置位置随服务切换提示，设置持久化到 `~/.fcmd/ui/mirrortoolw.json` |
| `setenv` | - | 设置当前进程环境变量（支持 `--default` 仅在未设置时写入） |
| `sshcopyid` | - | SSH 公钥部署到远程服务器（依赖 sshpass） |

查看任意工具的子命令与字段详情：

```bash
fcmd info <tool>                 # 列出工具所有子命令
fcmd info <tool> <subcommand>    # 展示 ToolSpec 完整字段
```

## 任务定义 API

### `@fx.task` —— Python 函数即任务

函数参数名即依赖名，fcmd 据此自动构建 DAG：

```python
import fcmd as fx


@fx.task
def fetch() -> str:
    return "raw data"


@fx.task
def parse(fetch: str) -> list[str]:
    return fetch.split()


@fx.task
def save(parse: list[str]) -> None:
    # parse 自动依赖 fetch，save 自动依赖 parse
    ...


report = fx.run(fx.graph(fetch, parse, save))
```

### `@fx.tool` —— 函数即 CLI 子命令

```python
import fcmd
from fcmd.infras.command import run_command


@fcmd.tool("gittool", subcommand="a", help="git add + commit")
def add_commit(message: str, amend: bool = False) -> None:
    """添加并提交。"""
    cmd = ["git", "add", "-A"]
    run_command(cmd, check=True)
    cmd = ["git", "commit", "-m", message]
    if amend:
        cmd.append("--amend")
    run_command(cmd, check=True)
```

CLI 参数映射规则：

- 无默认值参数 → 位置参数（`message` → `message`）
- 有默认值参数 → `--name` 选项（`amend: bool = False` → `--amend`）
- `bool = False` → `--name`（store_true）
- `bool = True` → `--no-name`（store_false，保留原参数名）
- `X | None` / `Optional[X]` → 自动解包为 `X`

### `cmd` / `aggregate` 任务

无需 Python 函数，直接用命令或聚合依赖：

```python
@fcmd.tool("mytool", subcommand="build", cmd=["uv", "build"], help="构建")
def _build() -> None: ...  # 函数体可空，cmd 优先执行


@fcmd.tool("mytool", subcommand="all", needs=["build", "test"], strategy="dependency")
def _all() -> None: ...  # aggregate：仅声明依赖
```

顺序流水线、前置断言与显式聚合：

```python
import fcmd as fx


def _require_repo() -> None:
    if not Path(".git").exists():
        raise RuntimeError("请先初始化仓库")


@fx.tool(
    "mytool",
    subcommand="release",
    aggregate=True,
    preconditions=[_require_repo],
    steps=[fx.step("_build", clean=True), "_test", "_publish"],
)
def release() -> None: ...
```

- `steps`：有序流水线（自动链式依赖），`step("task", key=value)` 的参数只注入该步骤，
  不进入 CLI / `--help`；
- `preconditions`：执行前断言，失败即中止（不进 DAG、不计步数，`--dry-run` 跳过）；
- `aggregate=True`：显式声明编排壳，不再依赖函数体推断；
- `needs` 仍用于并行前置任务，`conditions`（`TaskSpec`）仍用于「不满足则跳过」。

## YAML 编排

GitHub Actions 风格的 `jobs`/`needs`/`matrix`/`if`：

```yaml
# deploy.yaml
strategy: thread              # 图级默认策略
defaults:
  retry: {max_attempts: 3}
  timeout: 300
  env: {CI: "true"}

jobs:
  setup:
    cmd: ["git", "clone"]

  build:
    needs: [setup]
    cmd: ["uv", "build"]
    timeout: 120

  deploy:
    needs: [build]
    run: "twine upload dist/*"
    env: {TWINE_TOKEN: "..."}
    continue-on-error: true

  notify:
    needs: [build]
    if: "failure()"           # 仅 build 失败时执行
    cmd: ["python", "-m", "notify"]

  test:
    matrix:                    # 笛卡尔积展开为 4 个任务
      py: ["3.9", "3.10"]
      os: ["linux", "windows"]
    cmd: ["pytest"]
```

执行：

```bash
fcmd yaml deploy.yaml                  # 执行全部 jobs
fcmd yaml deploy.yaml build            # 仅执行 build 及其依赖
fcmd yaml deploy.yaml --dry-run        # 打印执行计划不执行
fcmd yaml deploy.yaml --strategy thread  # 覆盖执行策略
```

或 Python API：

```python
from fcmd.core.orchestration.yaml_loader import load_yaml
from fcmd.core.execution.executors import run

graph = load_yaml("deploy.yaml")
report = run(graph, strategy="dependency")
```

## 工具定义（Python）

工具统一用普通 Python 模块 + `@fcmd.tool` 装饰器定义：函数签名即 CLI 参数
（有默认值 → 选项，无默认值 → 位置参数；`list[str]` → 多值；`pathlib.Path` →
路径；`Literal[...]` → choices），函数体即逻辑。纯计算与基础操作放
`fcmd/infras/`，工具模块只做参数适配与输出。

```python
import fcmd as fx
from pathlib import Path


@fx.tool("hello", subcommand=None, help="向某人问好", param_help={"name": "目标名字", "count": "次数"})
def hello(name: str, count: int = 1) -> None:
    print(f"你好 {name} x{count}")


@fx.tool("deploy", subcommand="build", help="构建", cmd=["make", "build"], cwd=Path("."))
def build() -> None:
    """cmd 任务：函数体不执行，签名仅驱动 CLI。"""
```

`@fcmd.tool` 支持 `cmd`（str/list，`{参数名}` 插值）/ `needs`（DAG 依赖）/
`strategy` / `cwd` / `env` / `timeout` / `passthrough` / `hidden` /
`allow_upstream_skip` / `param_help`；模块级 `__tool_aliases__` 声明别名。
平台差异在模块导入期按 `sys.platform` 选择命令；需要特殊语义（环境变量回退、
输出管道、交互式透传）时直接写成普通函数。

## 执行策略

四种策略通过 `fx.run(graph, strategy=...)` 或 `fcmd yaml --strategy ...` 指定：

| 策略 | 说明 |
|------|------|
| `sequential` | 拓扑序串行执行，简单可预测 |
| `thread` | 同层任务用线程池并行（适合 I/O 密集） |
| `async` | 同层任务用 asyncio 并发（适合异步 I/O） |
| `dependency`（默认） | 仅按依赖关系调度，同层并行，兼顾效率与正确性 |

## 开发

```bash
git clone <repo-url>
cd fcmd
pip install -e ".[dev]"         # 安装开发依赖（lint + test + full + prek）

fcmd pymake tc                # 类型检查（pyrefly + ruff）
fcmd pymake t                 # 运行测试
fcmd pymake cov               # 测试 + 覆盖率
fcmd pymake chk               # 类型检查聚合（清理 + pyrefly + lint + fmt + test_fast）
```

工具链独立配置文件：`ruff.toml` / `pyrefly.toml` / `pytest.ini` / `.coveragerc` / `.bumpversion.toml` / `uv.toml` / `.pre-commit-config.yaml`。`pyproject.toml` 仅含项目元数据。

CI / 发布：GitHub Actions 负责官方 PyPI（OIDC）与 Windows / Linux 便携包；CNB（`.cnb.yml`）负责 Linux 质量门禁与 Tag 驱动的 Release 制品（sdist / wheel / 附件），平台分工与版本驱动链路见 [docs/cnb.md](docs/cnb.md)。

### 目录结构

```
src/fcmd/
  core/          # 运行时内核：DAG、报告、执行引擎、工具注册、编排
    toolkit/     #   函数签名 → argparse 的 CLI 工具基座
    execution/   #   sequential/thread/async/dependency 四种执行器
    orchestration/  # YAML 编排与 if 条件求值
  infras/        # 基础件：编解码/换算/哈希/加解密/文本/数据/文件/系统/网络/文件过滤/命令/版本等纯函数
  cli/           # 仅入口、工具发现、内建命令与诊断辅助
    _builtins/   #   graph/info/completion/yaml/env/doctor/profiler
    _entry.py    #   console script 通用入口（按 argv[0] 推断工具名）
    _manifest.py #   静态工具清单读取（快路径：只加载目标工具）
    _manifest_data.py  # 生成文件，勿手改
  gui/           # 展示基座（不参与工具发现）：Qt 窗口骨架 / 主题 / UI 设置持久化 / 几何纯函数
    qt/          #   Qt（PySide6 / 3.10 PySide2）基座：主题 QSS / 侧边栏 / 窗口骨架 / 后台任务 / 控件
  apps/          # 独立桌面应用（自动发现；如 cmder、filesync、llm）
  tools/         # 业务实现（自动发现）
    archive/ calc/ crypto/ data/ dev/ media/ net/ office/ pdf/ system/ text/
  help/          # 包内帮助文档（完整说明唯一来源，GUI「使用帮助」直接渲染）
  shared/        # 跨层纯标准库基础件（helpdoc / paths / formatting / pool：守护线程池）
  console.py     # rich 控制台薄封装
```

帮助文档：`--help` / `fcmd info` 的分段由 `ToolSpec.help_sections` 声明；完整说明放
`src/fcmd/help/<tool>.md`，GUI 调用 `load_help_doc` + `HelpMenuMixin.install_help_menu`
复用公共帮助窗口（见 [docs/help/README.md](docs/help/README.md) 与
[docs/adr/0052-help-doc-components.md](docs/adr/0052-help-doc-components.md)）。

新增 Python 工具：在 `src/fcmd/tools/<领域>/` 下新建模块（非 `_` 前缀、非 `main`），用 `@fcmd.tool` 装饰器注册即可，无需修改 `main.py`。可选在模块内定义 `__tool_aliases__: list[str]` 声明别名。目录按功能域划分；图形界面版命名为 `<工具名>w.py` 并放在其核心逻辑所在域（如 `media/img2icow.py`）。相互依赖、共享模型与运行时的本地 LLM 工具族统一放 `src/fcmd/apps/llm/`（如 `llm/llmconvert.py`）。独立桌面应用（如 `cmder`，命令 `cmderw`）放 `src/fcmd/apps/<应用>/`（一包一应用，入口 `app.py`），与 `tools` 共用工具发现与静态清单。

新增 / 删除 / 改名工具、调整别名或修改工具描述后，重新生成静态工具清单（`fcmd <tool>` 快路径据此只加载目标工具，`fcmd` 列表快路径据此直接取名字 / 别名 / 描述而不导入工具模块；清单缺失或过期会自动回退全量发现，功能不受影响，只影响启动速度）：

```bash
uv run python -m fcmd.cli._manifest_data
```

`tests/cli/test_tools_manifest.py` 会校验清单与实跑全量发现严格一致（含列表描述与源码内容指纹）。清单的内容指纹必须在**干净工作区**生成：若生成时存在其他未提交的工具源码改动，提交后指纹会与仓库内容不符，列表会回退全量发现。

公共 API（`import fcmd as fx`）名称保持稳定；原 `fcmd.apis.*` / `fcmd.engine.*` / `fcmd.models.*` / `fcmd.orchestration.*` 深路径已收敛：运行时内核在 `fcmd.core.*`，通用基础件在 `fcmd.infras.*`，不保留兼容 shim。

`fcmd.infras.*` 是**半公开**层：模块 `__all__` 列出的名字可被外部导入复用，但**不承诺跨版本稳定**，可能随版本调整、改名或迁移；稳定承诺仅限上段 `import fcmd as fx` 暴露的公共 API。

## 许可证

MIT
