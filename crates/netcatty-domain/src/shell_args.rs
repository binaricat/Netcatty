//! Electron's literal quoting convention for local PTY arguments.
//! Only an unquoted backslash before an apostrophe is an escape.
pub fn parse(input: &str) -> Vec<String> {
    let mut args = vec![];
    let mut quote = None;
    let mut token = None;
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if quote == Some(ch) {
            quote = None;
        } else if quote.is_none() && ch.is_whitespace() {
            args.extend(token.take());
        } else {
            let s = token.get_or_insert_with(String::new);
            match ch {
                '"' | '\'' if quote.is_none() => quote = Some(ch),
                '\\' if quote.is_none() && chars.peek() == Some(&'\'') => {
                    chars.next();
                    s.push('\'');
                }
                _ => s.push(ch),
            }
        }
    }
    args.extend(token);
    args
}

pub fn format(args: &[String]) -> String {
    args.iter()
        .map(|a| {
            if a.is_empty() || a.contains(char::is_whitespace) || a.contains(['"', '\'']) {
                format!("'{}'", a.replace('\'', "'\\''"))
            } else {
                a.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shell_args_round_trip() {
        let args = parse(r#"--login "" "a b" 'C:\Program Files\' a\'b '"abc"' c"d" 'unclosed"#);
        assert_eq!(
            args,
            [
                "--login",
                "",
                "a b",
                "C:\\Program Files\\",
                "a'b",
                "\"abc\"",
                "cd",
                "unclosed"
            ]
        );
        assert_eq!(parse(&format(&args)), args);
    }
}
