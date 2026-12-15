//! 文件名通配：`*` / `?` / `[abc]` / `[!abc]`，供 `search` 与 `diff dir` 共用。
//!
//! 只匹配单个文件名，不处理路径分隔符；调用方负责逐段遍历目录。

pub(crate) fn glob_match(pattern: &str, name: &str, case_sensitive: bool) -> bool {
    let pattern: Vec<char> = if case_sensitive {
        pattern.chars().collect()
    } else {
        pattern.to_lowercase().chars().collect()
    };
    let name: Vec<char> = if case_sensitive {
        name.chars().collect()
    } else {
        name.to_lowercase().chars().collect()
    };
    glob_from(&pattern, &name)
}

fn glob_from(pattern: &[char], name: &[char]) -> bool {
    if pattern.is_empty() {
        return name.is_empty();
    }
    match pattern[0] {
        '*' => {
            let mut rest = &pattern[1..];
            while rest.first() == Some(&'*') {
                rest = &rest[1..];
            }
            (0..=name.len()).any(|index| glob_from(rest, &name[index..]))
        }
        '?' => !name.is_empty() && glob_from(&pattern[1..], &name[1..]),
        '[' => match match_class(pattern, name.first().copied()) {
            Some((matched, consumed)) => {
                matched && !name.is_empty() && glob_from(&pattern[consumed..], &name[1..])
            }
            None => !name.is_empty() && name[0] == '[' && glob_from(&pattern[1..], &name[1..]),
        },
        literal => !name.is_empty() && name[0] == literal && glob_from(&pattern[1..], &name[1..]),
    }
}

fn match_class(pattern: &[char], target: Option<char>) -> Option<(bool, usize)> {
    let target = target?;
    let mut index = 1;
    let negate = matches!(pattern.get(index), Some('!') | Some('^'));
    if negate {
        index += 1;
    }
    let mut matched = false;
    let mut first = true;
    while index < pattern.len() {
        if pattern[index] == ']' && !first {
            return Some((matched != negate, index + 1));
        }
        first = false;
        if index + 2 < pattern.len() && pattern[index + 1] == '-' && pattern[index + 2] != ']' {
            let start = pattern[index];
            let end = pattern[index + 2];
            if start <= target && target <= end {
                matched = true;
            }
            index += 3;
        } else {
            if pattern[index] == target {
                matched = true;
            }
            index += 1;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob_handles_star_and_question() {
        assert!(glob_match("*.py", "a.py", true));
        assert!(!glob_match("*.py", "a.pyc", true));
        assert!(glob_match("a?c", "abc", true));
        assert!(glob_match("*.PY", "a.py", false));
    }

    #[test]
    fn glob_handles_character_classes() {
        assert!(glob_match("[ab].txt", "a.txt", true));
        assert!(!glob_match("[!ab].txt", "a.txt", true));
        assert!(glob_match("[a-c].txt", "b.txt", true));
        assert!(glob_match("[", "[", true));
        assert!(!glob_match("[", "a", true));
    }
}
