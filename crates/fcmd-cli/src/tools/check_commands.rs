//! `fcmd check commands`：文档里的 `fcmd <工具> [子命令]` 必须对得上 clap 命令树。
//!
//! 只检查**代码片段**（行内反引号与围栏代码块），不检查普通叙述；只校验工具名与
//! 第一层子命令，参数与文件名不管。`docs/adr`、`docs/releases`、`docs/benchmarks`
//! 是历史记录，允许出现被否决或已删除的命令名，不参与扫描。
//!
//! 规则：
//! - `unknown-tool`：`fcmd <名字>` 的 `<名字>` 不是当前构建里的工具（含可见别名）
//! - `unknown-subcommand`：工具需要子命令，但第二段不是它的子命令（含可见别名）

use super::*;

const CHECK: &str = "commands";
const SKIP_COMMANDS: [&str; 3] = ["docs/adr/", "docs/releases/", "docs/benchmarks/"];

#[derive(Debug)]
struct Node {
    names: Vec<String>,
    children: Vec<Node>,
}

impl Node {
    fn from_command(command: &clap::Command) -> Self {
        let mut names = vec![command.get_name().to_string()];
        names.extend(command.get_visible_aliases().map(ToString::to_string));
        let children = command
            .get_subcommands()
            .filter(|sub| sub.get_name() != "help" && !sub.is_hide_set())
            .map(Node::from_command)
            .collect();
        Self { names, children }
    }

    fn matches(&self, token: &str) -> bool {
        self.names.iter().any(|name| name == token)
    }

    fn find(&self, token: &str) -> Option<&Node> {
        self.children.iter().find(|child| child.matches(token))
    }
}

fn collect_markdown(dir: &Path, depth: usize, files: &mut Vec<PathBuf>) -> Result<(), FcmdError> {
    if depth > MAX_DEPTH {
        return Err(FcmdError::failure(format!(
            "{} 超过 {MAX_DEPTH} 层：疑似符号链接成环",
            dir.display()
        )));
    }
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
        Err(err) => {
            return Err(FcmdError::failure(format!(
                "无法读取目录 {}：{err}",
                dir.display()
            )));
        }
    };
    let mut entries: Vec<_> = entries
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| FcmdError::failure(format!("无法读取目录 {}：{err}", dir.display())))?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || name == "__pycache__" {
            continue;
        }
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|err| FcmdError::failure(format!("无法读取 {}：{err}", path.display())))?;
        let is_dir = if file_type.is_symlink() {
            path.is_dir()
        } else {
            file_type.is_dir()
        };
        if is_dir {
            collect_markdown(&path, depth + 1, files)?;
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("md") {
            files.push(path);
        }
    }
    Ok(())
}

fn tool_tree() -> Vec<Node> {
    let mut root = crate::command();
    root.build();
    root.get_subcommands()
        .filter(|sub| sub.get_name() != "help" && !sub.is_hide_set())
        .map(Node::from_command)
        .collect()
}

pub(super) fn check(root: &Path) -> Result<Outcome, FcmdError> {
    let tools = tool_tree();
    let mut files = Vec::new();
    for name in ["README.md", "AGENTS.md"] {
        let path = root.join(name);
        if path.is_file() {
            files.push(path);
        }
    }
    collect_markdown(&root.join("docs"), 0, &mut files)?;
    collect_markdown(&root.join(".agents/skills"), 0, &mut files)?;
    files.sort();
    files.dedup();

    let mut problems = Vec::new();
    let mut files_scanned = 0usize;
    let mut command_refs = 0usize;
    for path in &files {
        let rel = rel_posix(root, path)?;
        if SKIP_COMMANDS.iter().any(|prefix| rel.starts_with(prefix)) {
            continue;
        }
        let (text, _) = read_text(path)?;
        files_scanned += 1;
        let mut found = scan_text(&text, &rel, &tools);
        command_refs += found.1;
        problems.append(&mut found.0);
    }

    if files_scanned == 0 {
        return Err(FcmdError::precondition(
            "没有找到可扫描的文档（README.md / AGENTS.md / docs / .agents/skills）",
        ));
    }

    Ok(Outcome {
        scope: Scope::Commands,
        checked: files_scanned,
        detail: format!("{files_scanned} 个文件 · {command_refs} 条命令"),
        problems,
        warnings: Vec::new(),
    })
}

/// 返回（问题, 识别到的命令条数）。
fn scan_text(text: &str, rel: &str, tools: &[Node]) -> (Vec<Problem>, usize) {
    let mut problems = Vec::new();
    let mut refs = 0usize;
    let mut in_fence = false;
    for (index, line) in text.lines().enumerate() {
        let line_no = index + 1;
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            let content = trimmed.strip_prefix("$ ").unwrap_or(trimmed);
            if content.starts_with("fcmd") {
                refs += scan_command_line(content, rel, line_no, tools, &mut problems);
            }
            continue;
        }
        // 行内代码：按反引号切分取奇数段；只有整段以 `fcmd` 开头的才当作命令，
        // 避免把 `Copyright ... fcmd contributors` 这类说明误判成命令。
        for (index, segment) in line.split('`').enumerate() {
            if index % 2 == 0 {
                continue;
            }
            let content = segment.trim();
            let content = content.strip_prefix("$ ").unwrap_or(content);
            if content.starts_with("fcmd") {
                refs += scan_command_line(content, rel, line_no, tools, &mut problems);
            }
        }
    }
    (problems, refs)
}

/// 在一段代码里找出所有 `fcmd <token>`（可能用 `&&` 连着多条）。
fn scan_command_line(
    content: &str,
    rel: &str,
    line_no: usize,
    tools: &[Node],
    problems: &mut Vec<Problem>,
) -> usize {
    let mut count = 0usize;
    let mut cursor = 0usize;
    let bytes = content.as_bytes();
    for (index, _) in content.match_indices("fcmd") {
        if index < cursor {
            continue;
        }
        let before_ok = index == 0
            || !matches!(
                bytes[index - 1],
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'-'
            );
        let after = index + 4;
        let after_ok = after < bytes.len() && bytes[after].is_ascii_whitespace();
        if !before_ok || !after_ok {
            continue;
        }
        let rest = &content[after..];
        let Some((tool, consumed)) = next_word(rest) else {
            continue;
        };
        let tail = &rest[consumed..];
        // `.` / `/` 紧跟其后的是版本号或路径（`fcmd x.y.z`、`fcmd build/CI`），不是子命令。
        if tail.starts_with('.') || tail.starts_with('/') {
            cursor = after + consumed;
            continue;
        }
        count += 1;
        let Some(node) = tools.iter().find(|node| node.matches(tool)) else {
            problems.push(
                Problem::new(
                    CHECK,
                    "unknown-tool",
                    rel,
                    format!("`fcmd {tool}` 不是可用的工具（用 `fcmd tools` 看当前构建）"),
                )
                .at(line_no),
            );
            cursor = after + consumed;
            continue;
        };

        let tail_trimmed = tail.trim_start();
        let whitespace = tail.len() - tail_trimmed.len();
        if !node.children.is_empty()
            && let Some((sub, sub_consumed)) = next_word(tail_trimmed)
            && !tail_trimmed[sub_consumed..].starts_with('.')
            && !tail_trimmed[sub_consumed..].starts_with('/')
        {
            if node.find(sub).is_none() {
                let available: Vec<&str> = node
                    .children
                    .iter()
                    .filter_map(|child| child.names.first().map(String::as_str))
                    .collect();
                problems.push(
                    Problem::new(
                        CHECK,
                        "unknown-subcommand",
                        rel,
                        format!(
                            "`fcmd {tool} {sub}` 的子命令 `{sub}` 不存在（可用：{}）",
                            available.join(" / ")
                        ),
                    )
                    .at(line_no),
                );
            }
            cursor = after + consumed + whitespace + sub_consumed;
        } else {
            cursor = after + consumed;
        }
    }
    count
}

/// 读一段以空白开头的 ASCII 小写词（工具名/子命令的形态）；读不到返回 `None`。
fn next_word(text: &str) -> Option<(&str, usize)> {
    let trimmed = text.trim_start();
    let mut chars = trimmed.chars();
    if !matches!(chars.next(), Some(ch) if ch.is_ascii_lowercase()) {
        return None;
    }
    let started = text.len() - trimmed.len();
    let end = trimmed
        .char_indices()
        .take_while(|(_, ch)| ch.is_ascii_lowercase() || ch.is_ascii_digit() || *ch == '-')
        .map(|(index, ch)| index + ch.len_utf8())
        .last()?;
    let word = &trimmed[..end];
    Some((word, started + end))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<Node> {
        let mut root = crate::command();
        root.build();
        root.get_subcommands()
            .filter(|sub| sub.get_name() != "help")
            .map(Node::from_command)
            .collect()
    }

    #[test]
    fn valid_commands_have_no_problems() {
        let tools = sample();
        let text = "跑 `fcmd check` 或 `fcmd search content src TODO`；\n```sh\n$ fcmd schema --json\n```\n";
        let (problems, refs) = scan_text(text, "README.md", &tools);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(refs, 3);
    }

    #[test]
    fn unknown_tool_and_subcommand_are_reported_with_lines() {
        let tools = sample();
        let text = "第一行\n`fcmd no-such-tool`\n`fcmd search bogus`\n";
        let (problems, refs) = scan_text(text, "docs/guide.md", &tools);
        assert_eq!(refs, 2);
        assert_eq!(problems.len(), 2);
        assert_eq!(problems[0].rule, "unknown-tool");
        assert_eq!(problems[0].line, Some(2));
        assert_eq!(problems[1].rule, "unknown-subcommand");
        assert_eq!(problems[1].line, Some(3));
        assert!(problems[1].message.contains("name / content"));
    }

    #[test]
    fn prose_and_versions_are_not_commands() {
        let tools = sample();
        let text = "Copyright (c) 2026 fcmd contributors\n`fcmd x.y.z`\n`fcmd build/CI`\nfrom fcmd import api\n";
        let (problems, refs) = scan_text(text, "README.md", &tools);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(refs, 0);
    }

    #[test]
    fn aliases_are_accepted() {
        let tools = sample();
        let (problems, refs) = scan_text("`fcmd filesearch name . *.py`", "README.md", &tools);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(refs, 1);
    }
}
