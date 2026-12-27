use super::{Atom, Columns};

// Keep limits on both recursion and total work, including empty matrix cells.
pub(super) fn parse(source: &str) -> Option<Atom> {
    if source.len() > 4096 {
        return None;
    }
    let mut parser = Parser {
        input: source,
        budget: 256,
    };
    let expression = parser.row(0, false)?;
    parser.input.is_empty().then_some(expression)
}

struct Parser<'a> {
    input: &'a str,
    budget: usize,
}

impl Parser<'_> {
    fn consume(&mut self, token: &str) -> bool {
        if let Some(rest) = self.input.strip_prefix(token) {
            self.input = rest;
            true
        } else {
            false
        }
    }

    fn row(&mut self, depth: usize, cell: bool) -> Option<Atom> {
        let mut row = vec![];
        loop {
            self.input = self.input.trim_start();
            if self.input.is_empty()
                || self.input.starts_with('}')
                || (cell && self.input.starts_with('&'))
                || (cell && self.input.starts_with(r"\\"))
                || (cell && self.input.starts_with(r"\end{"))
            {
                break;
            }
            let base = self.atom(depth)?;
            let next = self.scripts(base, depth)?;
            if let (Some(Atom::Text(prev)), Atom::Text(text)) = (row.last_mut(), &next) {
                prev.push_str(text);
            } else {
                row.push(next);
            }
        }
        Some(Atom::Row(row))
    }

    fn group(&mut self, depth: usize) -> Option<Box<Atom>> {
        self.input = self.input.trim_start().strip_prefix('{')?;
        let group = self.row(depth + 1, false)?;
        self.consume("}").then(|| Box::new(group))
    }

    fn scripts(&mut self, base: Atom, depth: usize) -> Option<Atom> {
        let mut upper = None;
        let mut lower = None;
        loop {
            self.input = self.input.trim_start();
            if self.consume("'") {
                if upper.is_some() {
                    return None;
                }
                let mut primes = "′".to_string();
                while self.consume("'") {
                    self.budget = self.budget.checked_sub(1)?;
                    primes.push('′');
                }
                upper = Some(Box::new(Atom::Text(primes)));
                continue;
            }
            let slot = if self.consume("^") {
                &mut upper
            } else if self.consume("_") {
                &mut lower
            } else {
                break;
            };
            if slot.is_some() {
                return None;
            }
            self.input = self.input.trim_start();
            *slot = Some(Box::new(self.atom(depth + 1)?));
        }
        if upper.is_none() && lower.is_none() {
            return Some(base);
        }
        Some(Atom::Scripts {
            base: Box::new(base),
            upper,
            lower,
        })
    }

    fn matrix(&mut self, depth: usize) -> Option<Atom> {
        let (name, rest) = self.input.strip_prefix('{')?.split_once('}')?;
        let fences = match name {
            "matrix" | "aligned" | "gathered" => ("", ""),
            "cases" | "dcases" => ("{", ""),
            "rcases" | "drcases" => ("", "}"),
            "pmatrix" => ("(", ")"),
            "bmatrix" => ("[", "]"),
            "Bmatrix" => ("{", "}"),
            "vmatrix" => ("|", "|"),
            "Vmatrix" => ("∥", "∥"),
            _ => return None,
        };
        let end = format!("\\end{{{name}}}");
        self.input = rest;
        let mut rows = vec![];
        loop {
            if rows.len() == 16 {
                return None;
            }
            let mut row = vec![];
            loop {
                if row.len() == 16 {
                    return None;
                }
                self.budget = self.budget.checked_sub(1)?;
                row.push(self.row(depth + 1, true)?);
                if !self.consume("&") {
                    break;
                }
            }
            rows.push(row);
            if self.consume(&end) {
                break;
            }
            if !self.consume(r"\\") {
                return None;
            }
            self.input = self.input.trim_start();
            if self.consume(&end) {
                break;
            }
            if self.input.starts_with('[') {
                return None;
            }
        }
        let alignment = match name {
            "aligned" => Columns::Equations,
            "cases" | "rcases" | "dcases" | "drcases" => Columns::Cases,
            _ => Columns::Centered,
        };
        Some(Atom::Matrix {
            fences,
            rows,
            alignment,
        })
    }

    // Only plain text and escaped punctuation. Leave nested TeX commands
    // to the literal fallback instead of treating them as display text.
    fn text_group(&mut self) -> Option<Atom> {
        let mut chars = self.input.strip_prefix('{')?.chars();
        let mut text = String::new();
        let mut space = false;
        while let Some(ch) = chars.next() {
            if ch == '}' {
                self.input = chars.as_str();
                return Some(Atom::Text(text));
            }
            self.budget = self.budget.checked_sub(1)?;
            if ch.is_whitespace() {
                if !space {
                    text.push('\u{a0}');
                }
                space = true;
                continue;
            }
            space = false;
            match ch {
                '\\' => match chars.next()? {
                    literal @ ('{' | '}' | '$' | '&' | '%' | '#' | '_') => text.push(literal),
                    _ => return None,
                },
                '{' | '$' | '&' | '%' | '#' | '_' | '^' | '~' => return None,
                _ => text.push(ch),
            }
        }
        None
    }

    fn atom(&mut self, depth: usize) -> Option<Atom> {
        if depth > 12 {
            return None;
        }
        self.budget = self.budget.checked_sub(1)?;
        if self.input.starts_with('{') {
            return self.group(depth).map(|g| *g);
        }
        let first = self.input.chars().next()?;
        self.input = &self.input[first.len_utf8()..];
        let text = match first {
            '}' | '$' | '%' | '&' | '#' | '^' | '_' | '\'' => return None,
            '\\' => {
                let n = self
                    .input
                    .bytes()
                    .take_while(u8::is_ascii_alphabetic)
                    .count();
                let name = &self.input[..n];
                self.input = self.input[n..].trim_start();
                match name {
                    "text" => return self.text_group(),
                    "begin" => return self.matrix(depth),
                    "frac" | "dfrac" | "tfrac" => {
                        return Some(Atom::Fraction(self.group(depth)?, self.group(depth)?))
                    }
                    "sqrt" => {
                        let index = if self.consume("[") {
                            let (digits, rest) = self.input.split_once(']')?;
                            if digits.is_empty()
                                || digits.len() > 4
                                || !digits.bytes().all(|b| b.is_ascii_digit())
                            {
                                return None;
                            }
                            self.input = rest;
                            Some(digits.to_owned())
                        } else {
                            None
                        };
                        return Some(Atom::Root(index, self.group(depth)?));
                    }
                    "sum" => return Some(Atom::Operator("∑")),
                    "prod" => return Some(Atom::Operator("∏")),
                    "lim" | "min" | "max" => {
                        return Some(Atom::Operator(match name {
                            "lim" => "lim",
                            "min" => "min",
                            _ => "max",
                        }))
                    }
                    "sin" | "cos" | "tan" | "log" | "ln" | "exp" => name.to_owned(),
                    "lVert" | "rVert" | "Vert" => "∥".to_owned(),
                    "lvert" | "rvert" | "vert" => "|".to_owned(),
                    "left" | "right" => return self.atom(depth + 1),
                    "leftarrow" => "←".to_owned(),
                    "cdots" => "⋯".to_owned(),
                    "vdots" => "⋮".to_owned(),
                    "ddots" => "⋱".to_owned(),
                    "dots" | "ldots" => "…".to_owned(),
                    "quad" => "\u{2003}".to_owned(),
                    "" if self.consume(",") => "\u{2009}".to_owned(),
                    "" => return None,
                    _ => {
                        let symbol = netcatty_notes_core::render_latex_math(&format!("\\{name}"));
                        if symbol.chars().count() != 1 {
                            return None;
                        }
                        symbol
                    }
                }
            }
            c if c.is_ascii_alphabetic() => return Some(Atom::Variable(c)),
            '+' | '=' | '−' => format!("\u{2005}{first}\u{2005}"),
            '-' => "−".to_owned(),
            c => c.to_string(),
        };
        Some(Atom::Text(text))
    }
}
