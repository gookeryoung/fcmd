//! `fcmd adr init` / `new`：模板、编号分配与草稿创建。

use super::*;

/// `adr init` 写出的模板；与仓库里的 `docs/adr/TEMPLATE.md` 逐字一致，由单测对齐。
pub(super) const TEMPLATE_BODY: &str = r#"# ADR NNNN: <决策标题>

Status: Proposed
Date: YYYY-MM-DD
Related: <涉及的代码文件 / 相关 ADR>

## 背景

<为什么现在要做这个决策。现状是什么，问题在哪，用 `文件:行号` 标注证据。>

## 决策记录

**这张表是 ADR 存在的理由。** 「被否决项」一列必须写完——它是唯一能阻止同一话题
被反复重启的东西，也是只有当时在场的人才知道的信息。

| # | 议题 | 结论 | 依据 | 被否决项（及理由） | 代码落点 |
|---|---|---|---|---|---|
| D1 | <议题；整体方案选型也占一行> | <结论> | <依据> | <否决了什么，为什么> | <文件 / 端点> |

门禁：`Proposed` → `Accepted` 前本表不得有「待定」。结论只在本表出现一次，别处只引用编号。

## 不变量

跨需求长期生效、且**未来改动必须遵守**的性质。违反了就是 bug，不是「实现细节不同」。

- **I1 <不变量名>**：<判定口径，要能被测试断言>
- **I2 <不变量名>**：<判定口径>

若某条不变量需要长期硬性约束，在 `Accepted` 前登记进 `docs/CONSTRAINTS.md`，来源写 `ADR NNNN I#`。

## 方案

<目录 / 数据模型 / 接口 / 算法 / 兼容与迁移。不适用的小节保留标题写「无」，便于横向对照。>

### 兼容与迁移

<破坏性变更的影响范围、迁移步骤、回滚方式。无则写「无破坏性变更」。>

### 边界与例外

<边界条件与处理口径。>

## 测试清单

<按层列出：单元 / CLI E2E / wheel E2E / 手动验证。>

## 分期

| 期 | 内容 | 风险 |
|---|---|---|
| **P0** | <最小可用切面> | 低 |
| **P1** | <扩展> | 中 |

## 后果

- **正向**：<收益>
- **负向**：<成本 / 复杂度上升点>
- **风险与缓解**：<可选>

被否决的替代方案见「决策记录」对应行，此处不重复。

## 落地状态（随实现更新）

| 期 | 状态 | 代码落点 | 测试 | 提交 |
|---|---|---|---|---|
| P0 | 未开始 | `<path>` | `<test path>` | — |
| P1 | 未开始 | `<path>` | `<test path>` | — |

> 状态只取「未开始 / 进行中 / 已落地 / 未采用」。标「已落地」的期必须有真实存在的代码与测试路径。

## 交接（会话结束更新）

- 当前阶段：<P?>
- 已完成：<具体>
- 下一步：<具体动作>
- 已知坑：<环境 / 测试 / 数据约束>
"#;

/// `adr init` 写出的口径文档：只说跨仓库通用的规则，不写某个仓库的落地细节。
pub(super) const README_BODY: &str = r#"# ADR 索引与口径

> 决策记录（Architecture Decision Record）按编号存于本目录，文件名 `NNNN-<topic>.md`。
> 它记录「当时选了什么、否决了什么、为什么」——这部分才是半年后重新讨论同一话题时最贵的信息。

## 什么时候写

- 改 CLI 契约、配置 schema、持久化格式、分发方式或数据迁移；
- 架构或协作流程有实质分叉，且选错的代价高；
- 引入需要权衡的硬约束（体积 / 启动开销 / 跨平台）。

按仓库的变更分级决定：最高一级写 ADR，小改与常规功能写进任务描述即可。

## 状态口径

| `Status` | 含义 |
| --- | --- |
| `Proposed` | 已起草，待人工评审 |
| `Accepted` | 已评审通过，但仍有未开始的分期 |
| `Implemented` | 分期全部落地 |

不使用 `Superseded` / `Deprecated`：被替代或作废的 ADR 连同索引与引用一起删除，
追溯走 `git log`；编号不再复用。

## 新建

```bash
fcmd adr new <slug>    # 取现有最大编号 +1，按 TEMPLATE.md 落一份草稿
fcmd adr init          # 只补 TEMPLATE.md 与 README.md（已存在则保留）
```

`adr new` 优先用本目录的 `TEMPLATE.md`，没有才用内置模板；标题缺省由 slug 推出，
`Date` 只在给了 `--date YYYY-MM-DD` 时才写。

## 校验

```bash
fcmd adr check         # 接入 CI 与提交前门禁
fcmd adr               # 未落地项一览（只读，不参与门禁）
```

规则：文件名编号与标题编号一致、编号唯一、`Status` 只取三值、落地表五列、期状态只取
未开始 / 进行中 / 已落地 / 未采用；标「已落地」的期，代码落点必须真实存在且填了提交号；
交接小节必须有「当前阶段」与「下一步」。
"#;

pub(super) fn run_init(ctx: &Ctx, args: &InitArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let report = prepare(&args.root, args.dir.as_deref(), args.force)?;

    if printer.is_json() {
        printer.data(&report);
        return Ok(());
    }

    if report.created.is_empty() {
        printer.ok(format!(
            "{} 已有 TEMPLATE.md 与 README.md，未改动",
            report.adr_dir
        ));
        return Ok(());
    }
    for path in &report.created {
        printer.ok(format!("写入 {path}"));
    }
    for path in &report.kept {
        printer.line(printer.paint(Style::MUTED, &format!("保留 {path}（已存在）")));
    }
    printer.line(printer.paint(Style::MUTED, "下一步：fcmd adr new <slug>"));
    Ok(())
}

/// 建目录并写入模板与口径；已存在的文件默认保留，`force` 才覆盖。
pub(super) fn prepare(
    root: &Path,
    dir: Option<&Path>,
    force: bool,
) -> Result<InitReport, FcmdError> {
    let dir = resolve_dir(root, dir);
    if dir.exists() && !dir.is_dir() {
        return Err(
            FcmdError::precondition(format!("{} 不是目录", dir.display()))
                .with_code("adr.invalid-dir")
                .with_hint("把 --dir 指向目录后重试"),
        );
    }
    std::fs::create_dir_all(&dir).map_err(|err| {
        FcmdError::precondition(format!("无法创建 {}：{err}", dir.display()))
            .with_code("adr.write-failed")
            .with_hint("检查目标目录权限后重试")
    })?;

    let mut report = InitReport {
        adr_dir: display_path(root, &dir),
        created: Vec::new(),
        kept: Vec::new(),
    };
    for (name, body) in [(TEMPLATE_FILE, TEMPLATE_BODY), (README_FILE, README_BODY)] {
        let path = dir.join(name);
        if path.exists() && !force {
            report.kept.push(display_path(root, &path));
            continue;
        }
        fcmd_core::fsutil::write_atomic(&path, body.as_bytes()).map_err(|err| {
            let message = format!("无法写入 {}：{err}", path.display());
            if err.is_symlink_precondition() {
                FcmdError::precondition(message)
                    .with_code("adr.write-failed")
                    .with_hint("检查目标路径的符号链接后重试")
            } else {
                FcmdError::failure(message)
                    .with_code("adr.write-failed")
                    .with_hint("检查目标目录权限与占用后重试")
            }
        })?;
        report.created.push(display_path(root, &path));
    }
    Ok(report)
}

pub(super) fn run_new(ctx: &Ctx, args: &NewArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    let report = create_draft(
        &args.root,
        args.dir.as_deref(),
        &args.slug,
        args.title.as_deref(),
        args.date.as_deref(),
    )?;

    if printer.is_json() {
        printer.data(&report);
        return Ok(());
    }
    printer.ok(format!(
        "新建 {}（ADR {} · {}）",
        report.file, report.number, report.title
    ));
    if report.date.is_none() {
        printer.line(printer.paint(
            Style::MUTED,
            "未写 Date 行：需要时补一行 Date: YYYY-MM-DD（不给 --date 就不猜本地时区）",
        ));
    }
    printer.line(printer.paint(
        Style::MUTED,
        "下一步：写背景与决策记录，再跑 fcmd adr check",
    ));
    Ok(())
}

/// 取下一号落一份草稿：模板优先用目录里的，标题缺省由 slug 推。
pub(super) fn create_draft(
    root: &Path,
    dir: Option<&Path>,
    slug: &str,
    title: Option<&str>,
    date: Option<&str>,
) -> Result<NewReport, FcmdError> {
    let slug = slug.trim();
    if !valid_slug(slug) {
        return Err(FcmdError::data(format!(
            "slug「{slug}」不合法：只允许小写字母、数字与单个短横线（如 release-command）"
        ))
        .with_code("adr.invalid-slug")
        .with_hint("slug 只用小写字母、数字和单个短横线（如 release-command）"));
    }

    let date = match date {
        Some(text) if valid_date(text.trim()) => Some(text.trim().to_string()),
        Some(text) => {
            return Err(
                FcmdError::data(format!("--date 应为 YYYY-MM-DD，实际 {}", text.trim()))
                    .with_code("adr.invalid-date")
                    .with_hint("--date 使用 YYYY-MM-DD 格式"),
            );
        }
        None => None,
    };

    let dir = resolve_dir(root, dir);
    if !dir.is_dir() {
        return Err(FcmdError::precondition(format!(
            "找不到 ADR 目录 {}（先跑 fcmd adr init）",
            dir.display()
        ))
        .with_code("adr.missing-dir")
        .with_hint("先运行 fcmd adr init"));
    }

    let number = format!("{:04}", next_number(&dir)?);
    let title = title
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| slug.replace('-', " "));
    let path = dir.join(format!("{number}-{slug}.md"));
    if path.exists() {
        return Err(FcmdError::precondition(format!(
            "{} 已存在，换个 slug",
            display_path(root, &path)
        ))
        .with_code("adr.file-exists")
        .with_hint("换一个 slug 后重试"));
    }

    let template = std::fs::read_to_string(dir.join(TEMPLATE_FILE))
        .ok()
        .filter(|text| !text.trim().is_empty())
        .unwrap_or_else(|| TEMPLATE_BODY.to_string());
    let body = render_template(&template, &number, &title, date.as_deref());
    fcmd_core::fsutil::write_atomic(&path, body.as_bytes()).map_err(|err| {
        let message = format!("无法写入 {}：{err}", path.display());
        if err.is_symlink_precondition() {
            FcmdError::precondition(message)
                .with_code("adr.write-failed")
                .with_hint("检查目标路径的符号链接后重试")
        } else {
            FcmdError::failure(message)
                .with_code("adr.write-failed")
                .with_hint("检查目标目录权限与占用后重试")
        }
    })?;

    Ok(NewReport {
        adr_dir: display_path(root, &dir),
        file: display_path(root, &path),
        number,
        title,
        date,
    })
}

/// 下一号：现有 `NNNN-*.md` 的最大编号 + 1，从 0001 起。
pub(super) fn next_number(dir: &Path) -> Result<u32, FcmdError> {
    let mut max = 0u32;
    let entries = std::fs::read_dir(dir)
        .map_err(|err| FcmdError::failure(format!("无法读取 {}：{err}", dir.display())))?;
    for entry in entries {
        let entry = entry
            .map_err(|err| FcmdError::failure(format!("无法读取 {}：{err}", dir.display())))?;
        let name = entry.file_name().to_string_lossy().to_string();
        if let Some(number) = number_of(&name).and_then(|text| text.parse::<u32>().ok()) {
            max = max.max(number);
        }
    }
    if max >= 9999 {
        return Err(FcmdError::data("ADR 编号已用到 9999，无法再分配")
            .with_code("adr.number-exhausted")
            .with_hint("ADR 编号已到上限，需调整编号方案"));
    }
    Ok(max + 1)
}

pub(super) fn valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= SLUG_LIMIT
        && !slug.starts_with('-')
        && !slug.ends_with('-')
        && !slug.contains("--")
        && slug
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
}

/// 只校验形状与范围：日期算术归 `fcmd date`，这里不重复实现日历。
pub(super) fn valid_date(text: &str) -> bool {
    if !text.is_ascii() || text.len() != 10 {
        return false;
    }
    let parts: Vec<&str> = text.split('-').collect();
    if parts.len() != 3
        || parts[0].len() != 4
        || parts[1].len() != 2
        || parts[2].len() != 2
        || parts[0].parse::<u32>().is_err()
    {
        return false;
    }
    let (Ok(month), Ok(day)) = (parts[1].parse::<u32>(), parts[2].parse::<u32>()) else {
        return false;
    };
    (1..=12).contains(&month) && (1..=31).contains(&day)
}

/// 用模板生成正文：替换编号与标题，按需补 / 去 `Date` 行。
pub(super) fn render_template(
    template: &str,
    number: &str,
    title: &str,
    date: Option<&str>,
) -> String {
    let mut out = String::new();
    let mut titled = false;
    for line in template.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("Date:") {
            if let Some(date) = date {
                out.push_str(&format!("Date: {date}\n"));
            }
            continue;
        }
        if !titled && trimmed.starts_with("# ADR ") {
            out.push_str(&line.replace("NNNN", number).replace("<决策标题>", title));
            out.push('\n');
            titled = true;
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    if !titled {
        out.insert_str(0, &format!("# ADR {number}: {title}\n\n"));
    }
    out
}
