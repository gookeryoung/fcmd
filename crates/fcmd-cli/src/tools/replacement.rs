//! 替换串兼容层：把旧版 Python `re` 风格的反向引用翻译成 Rust regex 的 `$` 语法。
//!
//! 支持 `\1` … `\9` 与 `\g<name>`；`\\` 保留为字面反斜杠，其余转义原样保留。
//! 这样迁移旧版 `regextool` / `filerename` 的替换串时不用逐条改写。

/// 把 Python 风格替换串翻译成 `regex-lite` 的 `$1` / `${name}` 语法。
pub fn normalize(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut output = String::with_capacity(input.len());
    let mut index = 0;
    while index < chars.len() {
        if chars[index] != '\\' || index + 1 >= chars.len() {
            output.push(chars[index]);
            index += 1;
            continue;
        }

        match chars[index + 1] {
            digit @ '1'..='9' => {
                output.push('$');
                output.push(digit);
                index += 2;
            }
            'g' if chars.get(index + 2) == Some(&'<') => {
                let Some(close) = chars[index + 3..].iter().position(|ch| *ch == '>') else {
                    output.push('\\');
                    output.push('g');
                    index += 2;
                    continue;
                };
                let name: String = chars[index + 3..index + 3 + close].iter().collect();
                output.push_str("${");
                output.push_str(&name);
                output.push('}');
                index += 4 + close;
            }
            '\\' => {
                output.push('\\');
                index += 2;
            }
            other => {
                output.push('\\');
                output.push(other);
                index += 2;
            }
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_groups_become_dollar_syntax() {
        assert_eq!(normalize(r"[\1]"), "[$1]");
    }

    #[test]
    fn named_groups_become_braced_syntax() {
        assert_eq!(normalize(r"[\g<word>]"), "[${word}]");
    }

    #[test]
    fn escaped_backslash_stays_literal() {
        assert_eq!(normalize(r"\\1"), r"\1");
    }

    #[test]
    fn unknown_escape_is_preserved() {
        assert_eq!(normalize(r"\n"), r"\n");
    }
}
