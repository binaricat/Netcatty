//! Folding for the editor's lexical highlighters. A paired region owns both
//! marker lines, even when there is no indentation inside the region.
use super::{FoldRange, Regex};

pub(super) fn markers(language: &str) -> Option<(Regex, Regex)> {
    let (open, close) = match language {
        "powershell" => (r"#region\b", r"#endregion\b"),
        "batch" => (r"(?:::\s*|REM\s+)#region", r"(?:::\s*|REM\s+)#endregion"),
        "dart" => (r"#?region\b", r"#?endregion\b"),
        "fsharp" => (
            r"//\s*#region\b|\(\*\s*#region.*\*\)",
            r"//\s*#endregion\b|\(\*\s*#endregion\s*\*\)",
        ),
        "vb" => (r"#Region\b", r"#End Region\b"),
        _ => return None,
    };
    // Monaco's JS word boundaries use ASCII word characters.
    let pattern = |source: &str| {
        Regex::new(&format!(r"^\s*(?:{})", source.replace(r"\b", r"(?-u:\b)"))).unwrap()
    };
    Some((pattern(open), pattern(close)))
}

fn indent(line: &str) -> Option<usize> {
    let mut width = 0;
    for byte in line.bytes() {
        match byte {
            b' ' => width += 1,
            b'\t' => width += 2 - width % 2,
            _ => return Some(width),
        }
    }
    None
}

pub(super) fn ranges(text: &str, markers: Option<&(Regex, Regex)>) -> Vec<FoldRange> {
    let count = text.split('\n').count();
    // Scan upwards. Each marker fences off its own indentation stack so
    // indentation-driven folds cannot cross the region's closing line.
    let mut levels = Vec::<(usize, usize)>::new();
    let mut boundaries = vec![(0, count)];
    let mut found = Vec::new();
    for (index, line) in text.rsplit('\n').enumerate() {
        let row = count - index - 1;
        let line = line.strip_suffix('\r').unwrap_or(line);
        let Some(depth) = indent(line) else { continue };
        let &(base, boundary) = boundaries.last().unwrap();
        if let Some((open, close)) = markers {
            if close.is_match(line) {
                boundaries.push((levels.len(), row));
                continue;
            }
            if boundary != count && open.is_match(line) {
                boundaries.pop();
                levels.truncate(base);
                found.push((depth, FoldRange::new(row, boundary)));
                levels.push((depth, row));
                continue;
            }
        }
        let before = levels.len();
        while levels.len() > base && levels.last().unwrap().0 > depth {
            levels.pop();
        }
        if before > levels.len() {
            let limit = levels[base..].last().map_or(boundary, |&(_, next)| next);
            found.push((depth, FoldRange::new(row, limit - 1)));
        }
        if let Some((_, next)) = levels[base..].last_mut().filter(|(d, _)| *d == depth) {
            *next = row;
        } else {
            levels.push((depth, row));
        }
    }
    // Match Monaco's default cap, retaining shallower levels and earlier lines.
    const LIMIT: usize = 5000;
    if found.len() > LIMIT {
        found.select_nth_unstable_by_key(LIMIT, |(depth, range)| (*depth, range.start_line));
        found.truncate(LIMIT);
        found.sort_unstable_by_key(|(_, range)| range.start_line);
    } else {
        found.reverse();
    }
    found.into_iter().map(|(_, range)| range).collect()
}

// Monaco's CSS worker supplies syntax folds for SCSS and LESS. Keep the
// closing brace visible when it's the first token on its line.
pub(super) fn stylesheet(text: &str) -> Vec<FoldRange> {
    let mut braces = Vec::new();
    let mut regions = Vec::new();
    let mut ranges = Vec::new();
    let mut comment = None;
    let mut quote = None;
    for (row, line) in text.split('\n').enumerate() {
        let mut chars = line.char_indices().peekable();
        let mut has_token = false;
        while let Some((at, ch)) = chars.next() {
            if let Some(start) = comment {
                if ch == '*' && chars.next_if(|(_, c)| *c == '/').is_some() {
                    if row > start {
                        ranges.push(FoldRange::new(start, row));
                    }
                    comment = None;
                    has_token = true;
                }
                continue;
            }
            if ch == '\\' {
                chars.next();
                has_token = true;
                continue;
            }
            if let Some(end) = quote {
                if ch == end {
                    quote = None;
                }
                has_token = true;
                continue;
            }
            match ch {
                ' ' | '\r' | '\t' => continue,
                '"' | '\'' => quote = Some(ch),
                '{' => braces.push(row),
                '}' => {
                    if let Some(start) = braces.pop() {
                        let end = if has_token {
                            row
                        } else {
                            row.saturating_sub(1)
                        };
                        if end > start {
                            ranges.push(FoldRange::new(start, end));
                        }
                    }
                }
                '/' if chars.peek().is_some_and(|(_, c)| matches!(c, '/' | '*')) => {
                    let block = chars.next().unwrap().1 == '*';
                    let tail = &line[at + 2..];
                    if block {
                        comment = Some(row);
                    }
                    if !block || tail.trim_start().starts_with('#') && tail.contains("*/") {
                        let marker = tail
                            .trim_start()
                            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '#')
                            .next();
                        match marker {
                            Some("#region") => regions.push(row),
                            Some("#endregion") => {
                                if let Some(start) = regions.pop().filter(|start| *start < row) {
                                    ranges.push(FoldRange::new(start, row));
                                }
                            }
                            _ => {}
                        }
                    }
                    if !block {
                        break;
                    }
                }
                _ => {}
            }
            has_token = true;
        }
    }
    if let Some(start) = comment {
        let end = text.split('\n').count() - 1;
        if end > start {
            ranges.push(FoldRange::new(start, end));
        }
    }
    ranges.sort_unstable_by_key(|r| (r.start_line, r.end_line));
    let mut previous_end = 0;
    ranges.retain(|r| {
        if r.start_line < previous_end && r.end_line > previous_end {
            return false;
        }
        previous_end = r.end_line;
        true
    });
    ranges.truncate(5000);
    ranges
}

#[cfg(test)]
#[path = "lexical_folding_tests.rs"]
mod tests;
