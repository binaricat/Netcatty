//! Track the shell context at the cursor before appending a literal path.
use regex::Regex;
use std::sync::LazyLock;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Frame {
    Single,
    AnsiSingle,
    Double,
    Backtick,
    Substitution { depth: usize, command: usize },
    Arithmetic(usize),
    ArithmeticBracket(usize),
    Parameter,
    Subscript(usize),
    Conditional(usize),
}

pub(super) fn portable_draft(draft: &str) -> bool {
    fish_draft(draft) && posix_draft(draft)
}

pub(super) fn fish_draft(draft: &str) -> bool {
    let mut quoted = None;
    let mut chars = draft.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if chars.next().is_none() {
                return false;
            }
            continue;
        }
        if Some(c) == quoted {
            quoted = None;
        } else if quoted.is_none() {
            if c == '$' && chars.peek().is_none() {
                return false;
            }
            if matches!(c, '\'' | '"') {
                quoted = Some(c);
            }
        }
    }
    quoted.is_none()
}

pub(super) fn posix_draft(draft: &str) -> bool {
    use Frame::*;
    static ARITHMETIC_COMPARISON: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?:^|\s)-(?:eq|ne|lt|le|gt|ge)\s+\S*$").unwrap());
    let chars: Vec<char> = draft.chars().collect();
    let mut stack = Vec::<Frame>::new();
    let mut root_command = 0;
    let mut i = 0;
    while i < chars.len() {
        let at = i;
        let c = chars[i];
        i += 1;
        let next = chars.get(i).copied();
        let top = stack.last().copied();
        if top == Some(Single) {
            if c == '\'' {
                stack.pop();
            }
            continue;
        }
        if c == '\\' {
            if next.is_none() {
                return false;
            }
            i += 1;
            continue;
        }
        if top == Some(AnsiSingle) {
            if c == '\'' {
                stack.pop();
            }
            continue;
        }
        if top == Some(Backtick) {
            if c == '`' {
                stack.pop();
            }
            continue;
        }
        let outer = matches!(top, None | Some(Substitution { .. } | Conditional(_)));
        if c == '$' && next.is_none() && outer {
            return false;
        }
        if c == '$' {
            let expansion = match next {
                Some('\'') if top != Some(Double) => Some(AnsiSingle),
                Some('(') if !matches!(top, Some(ArithmeticBracket(_))) => {
                    if chars.get(i + 1) == Some(&'(') {
                        i += 1;
                        Some(Arithmetic(0))
                    } else {
                        Some(Substitution {
                            depth: 0,
                            command: i + 1,
                        })
                    }
                }
                Some('[') if !matches!(top, Some(ArithmeticBracket(_))) => {
                    Some(ArithmeticBracket(0))
                }
                Some('{') if !matches!(top, Some(ArithmeticBracket(_))) => Some(Parameter),
                _ => None,
            };
            if let Some(frame) = expansion {
                stack.push(frame);
                i += 1;
                continue;
            }
        }
        if c == '`' {
            stack.push(Backtick);
            continue;
        }
        if top == Some(Double) {
            if c == '"' {
                stack.pop();
            }
            continue;
        }
        if c == '\'' {
            stack.push(Single);
            continue;
        }
        if c == '"' {
            stack.push(Double);
            continue;
        }
        match stack.last_mut() {
            Some(Arithmetic(depth)) => {
                if c == '(' {
                    *depth += 1
                } else if c == ')' && *depth > 0 {
                    *depth -= 1
                } else if c == ')' && next == Some(')') {
                    stack.pop();
                    i += 1;
                }
                continue;
            }
            Some(ArithmeticBracket(depth) | Subscript(depth)) => {
                if c == '[' {
                    *depth += 1
                } else if c == ']' {
                    if *depth > 0 {
                        *depth -= 1
                    } else {
                        stack.pop();
                    }
                }
                continue;
            }
            Some(Parameter) => {
                if c == '}' {
                    stack.pop();
                }
                continue;
            }
            _ => {}
        }
        if c == '(' && next == Some('(') {
            stack.push(Arithmetic(0));
            i += 1;
            continue;
        }
        if c == '['
            && next == Some('[')
            && (at == 0 || chars[at - 1].is_whitespace() || ";|&(".contains(chars[at - 1]))
            && chars.get(i + 1).is_none_or(|c| c.is_whitespace())
        {
            stack.push(Conditional(i + 1));
            i += 1;
            continue;
        }
        if matches!(top, Some(Conditional(_))) && c == ']' && next == Some(']') {
            stack.pop();
            i += 1;
            continue;
        }
        if c == '[' && at > 0 && (chars[at - 1].is_ascii_alphanumeric() || chars[at - 1] == '_') {
            stack.push(Subscript(0));
            continue;
        }
        if let Some(Substitution { depth, command }) = stack.last_mut() {
            if c == '(' {
                *depth += 1;
                *command = i;
                continue;
            }
            if c == ')' {
                if *depth > 0 {
                    *depth -= 1
                } else {
                    stack.pop();
                }
                continue;
            }
            if ";|&\n".contains(c) {
                *command = i;
            }
        } else if top.is_none() && ";|&\n(".contains(c) {
            root_command = i;
        }
    }
    if stack.iter().any(|f| {
        matches!(
            f,
            Arithmetic(_) | ArithmeticBracket(_) | Parameter | Subscript(_)
        )
    }) {
        return false;
    }
    let command = match stack.last() {
        Some(Conditional(start)) => {
            return !ARITHMETIC_COMPARISON.is_match(&chars[*start..].iter().collect::<String>())
        }
        Some(Substitution { command, .. }) => *command,
        None => root_command,
        _ => return false,
    };
    chars[command..]
        .iter()
        .collect::<String>()
        .split_whitespace()
        .next()
        != Some("let")
}
