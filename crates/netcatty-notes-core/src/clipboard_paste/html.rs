//! Clipboard fragment tokenization and image policy from domain/notes/clipboardPaste.ts.
pub(super) fn decode_html_entities(input: &str) -> String {
    let mut text = String::with_capacity(input.len());
    let mut pieces = input.split('&');
    text.push_str(pieces.next().unwrap_or_default());
    for part in pieces {
        if let Some((key, rest)) = part.split_once(';') {
            let decoded = match key.to_ascii_lowercase().as_str() {
                "nbsp" => Some(' '),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                k if k.starts_with("#x") => u32::from_str_radix(&k[2..], 16)
                    .ok()
                    .and_then(char::from_u32),
                k if k.starts_with('#') => k[1..].parse().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(ch) = decoded {
                text.push(ch);
                text.push_str(rest);
                continue;
            }
        }
        text.push('&');
        text.push_str(part);
    }
    text
}

// Preserve comparisons such as 2 < 3 and quoted > in alt/title text.
pub(super) fn tag_end(after_lt: &str) -> Option<usize> {
    let name = after_lt.strip_prefix('/').unwrap_or(after_lt);
    if !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '!') {
        return None;
    }
    let mut quote = None;
    for (i, ch) in after_lt.char_indices() {
        match quote {
            Some(q) if q == ch => quote = None,
            Some(_) => (),
            None => match ch {
                '>' => return Some(i),
                '<' => return None,
                '"' | '\'' => quote = Some(ch),
                _ => (),
            },
        }
    }
    None
}

pub(super) fn extract_attr(mut attrs: &str, name: &str) -> Option<String> {
    while !attrs.is_empty() {
        attrs = attrs.trim_start();
        let end = attrs
            .find(|c: char| c.is_whitespace() || c == '=')
            .unwrap_or(attrs.len());
        let key = &attrs[..end];
        attrs = attrs[end..].trim_start();
        let Some(rest) = attrs.strip_prefix('=') else {
            continue;
        };
        attrs = rest.trim_start();
        let raw = if attrs.starts_with(['"', '\'']) {
            let (value, rest) = attrs[1..].split_once(attrs.as_bytes()[0] as char)?;
            attrs = rest;
            value
        } else {
            let (value, rest) = attrs.split_once(char::is_whitespace).unwrap_or((attrs, ""));
            attrs = rest;
            value
        };
        if key.eq_ignore_ascii_case(name) {
            return Some(decode_html_entities(raw.trim()));
        }
    }
    None
}

fn image_src(raw: &str) -> Option<String> {
    let src = raw.trim();
    if src.is_empty() || src.contains(char::is_control) {
        return None;
    }
    if src.starts_with("//") && src[2..].starts_with(|c: char| c != '/' && !c.is_whitespace()) {
        return Some(format!("https:{src}"));
    }
    let path = src.strip_prefix('/').unwrap_or(src);
    if path
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("public/"))
    {
        return Some(format!("/{}", &path[7..]));
    }
    if let Some((scheme, rest)) = src.split_once(':') {
        if scheme.eq_ignore_ascii_case("http") && rest.starts_with("//") {
            return Some(format!("https:{rest}"));
        }
        if scheme.eq_ignore_ascii_case("https") && rest.starts_with("//") {
            return Some(src.to_owned());
        }
        if !scheme.contains(['/', '?', '#']) {
            return None;
        }
    }
    Some(src.to_owned())
}

pub(super) fn escape_attr(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn dimension(value: &String) -> bool {
    let number = value.strip_suffix('%').unwrap_or(value);
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    match number.split_once('.') {
        Some((a, b)) => digits(a) && digits(b),
        None => digits(number),
    }
}

pub(super) fn image(attrs: &str) -> Option<String> {
    let src = image_src(&extract_attr(attrs, "src")?)?;
    let alt = extract_attr(attrs, "alt")
        .unwrap_or_default()
        .replace(['[', ']'], "");
    let title = extract_attr(attrs, "title").filter(|v| !v.is_empty());
    let width = extract_attr(attrs, "width").filter(dimension);
    let height = extract_attr(attrs, "height").filter(dimension);
    if width.is_none() && height.is_none() {
        let dest = if src.contains(char::is_whitespace) || src.contains(['(', ')']) {
            format!("<{}>", src.replace(['<', '>'], ""))
        } else {
            src
        };
        let title = title
            .map(|v| format!(" \"{}\"", v.replace('"', "\\\"")))
            .unwrap_or_default();
        return Some(format!("![{alt}]({dest}{title})"));
    }
    let mut tag = format!(
        "<img src=\"{}\" alt=\"{}\"",
        escape_attr(&src),
        escape_attr(&alt)
    );
    for (name, value) in [("title", title), ("width", width), ("height", height)] {
        if let Some(value) = value {
            tag.push_str(&format!(" {name}=\"{}\"", escape_attr(&value)));
        }
    }
    tag.push_str(" />");
    Some(tag)
}

pub(super) fn contains_code_sample(source: &str) -> bool {
    use markdown::mdast::Node;
    let Ok(root) = markdown::to_mdast(source, &markdown::ParseOptions::default()) else {
        return false;
    };
    let mut pending = vec![&root];
    while let Some(node) = pending.pop() {
        match node {
            Node::InlineCode(code) if code.value.contains('<') => return true,
            Node::Code(code) if code.value.contains('<') => return true,
            _ => {
                if let Some(children) = node.children() {
                    pending.extend(children);
                }
            }
        }
    }
    false
}
