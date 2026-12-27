//! Electron domain/chatTextFile.shared.mjs and domain/chatTextFileOffers.ts.
use regex::Regex;
use serde::Deserialize;
use std::{borrow::Cow, sync::LazyLock};

const MAX_BYTES: usize = 256 * 1024;
const MAX_ENCODED: usize = 6 * MAX_BYTES + 1024;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatTextFile {
    pub name: String,
    pub content: String,
}
impl ChatTextFile {
    pub fn extension(&self) -> &str {
        self.name.rsplit_once('.').map_or("", |(_, ext)| ext)
    }
    pub fn valid(&self) -> bool {
        static BAD_NAME: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r#"[\\/:<>"|?*\p{Cc}\p{Cf}]"#).unwrap());
        static RESERVED: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)^(?:CON|PRN|AUX|NUL|COM[1-9¹²³]|LPT[1-9¹²³])(?:[ .]|$)").unwrap()
        });
        self.name.encode_utf16().count() <= 128
            && self.name == self.name.trim()
            && !self.name.starts_with('.')
            && matches!(
                self.extension().to_ascii_lowercase().as_str(),
                "txt" | "md" | "csv" | "tsv" | "json"
            )
            && !BAD_NAME.is_match(&self.name)
            && !RESERVED.is_match(&self.name)
            && self.content.len() <= MAX_BYTES
            && !self.content.contains('\0')
    }
}
pub struct Reply<'a> {
    pub markdown: Cow<'a, str>,
    pub files: Vec<ChatTextFile>,
}
struct Fence<'a> {
    marker: u8,
    count: usize,
    label: &'a str,
}
fn fence(line: &str) -> Option<Fence<'_>> {
    let trimmed = line
        .trim_end_matches('\n')
        .strip_suffix('\r')
        .unwrap_or_else(|| line.trim_end_matches('\n'));
    let t = trimmed.trim_start_matches(' ');
    if trimmed.len() - t.len() > 3 || t.contains(['\n', '\r']) {
        return None;
    }
    let marker = *t.as_bytes().first()?;
    if marker != b'`' && marker != b'~' {
        return None;
    }
    let count = t.bytes().take_while(|b| *b == marker).count();
    (count >= 3).then(|| Fence {
        marker,
        count,
        label: &t[count..],
    })
}
pub fn split_offers(source: &str, omit_blocks: bool) -> Reply<'_> {
    if !source.contains("netcatty-file") {
        return Reply {
            markdown: Cow::Borrowed(source),
            files: vec![],
        };
    }
    let mut markdown = String::new();
    let mut files = Vec::new();
    let mut block: Option<(usize, usize, u8, usize, bool)> = None;
    let mut offset = 0;
    let mut keep_from = 0;
    for line in source.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let Some(f) = fence(line) else {
            continue;
        };
        if let Some((opening, content_start, marker, count, offer)) = block {
            if f.marker != marker || f.count < count || !f.label.trim().is_empty() {
                continue;
            }
            block = None;
            if !offer {
                continue;
            }
            let content = &source[content_start..start];
            let mut remove = omit_blocks;
            if !omit_blocks
                && files.len() < 4
                && content.len() <= 4 * MAX_ENCODED
                && content.encode_utf16().count() <= MAX_ENCODED
                && content.lines().count() == 1
            {
                if let Some(file) = serde_json::from_str::<serde_json::Value>(content)
                    .ok()
                    .and_then(|v| serde_json::from_value::<ChatTextFile>(v).ok())
                {
                    if file.valid() {
                        files.push(file);
                        remove = true;
                    }
                }
            }
            if remove {
                markdown.push_str(&source[keep_from..opening]);
                markdown.push('\n');
                keep_from = offset;
            }
        } else if f.marker != b'`' || !f.label.contains('`') {
            block = Some((
                start,
                offset,
                f.marker,
                f.count,
                f.label.trim() == "netcatty-file",
            ));
        }
    }
    let end = match block {
        Some((opening, _, _, _, true)) if omit_blocks => opening,
        _ => source.len(),
    };
    markdown.push_str(&source[keep_from..end]);
    Reply {
        markdown: markdown.into(),
        files,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn offer(name: &str, content: &str) -> String {
        format!(
            "~~~netcatty-file\n{}\n~~~\n",
            serde_json::json!({"name":name,"content":content})
        )
    }
    #[test]
    fn fenced_offers_are_bounded_and_literal_blocks_survive() {
        let valid = offer("notes.MD", "hi\nworld");
        let mixed = format!("before\n{valid}after\n{valid}{valid}{valid}{valid}");
        let split = split_offers(&mixed, false);
        assert_eq!(split.files.len(), 4);
        assert!(split.markdown.ends_with(&valid));
        assert_eq!(split.files[0].content, "hi\nworld");
        for x in [
            format!("~~~text\n{valid}~~~\n"),
            "~~~netcatty-file\nunfinished".into(),
            offer("x.sh", "hi"),
            "~~~netcatty-file\n{\"name\":\"x.md\",\n\"content\":\"a\"}\n~~~\n".into(),
        ] {
            assert!(split_offers(&x, false).files.is_empty());
            assert_eq!(split_offers(&x, false).markdown, x);
        }
        let private = format!(
            "prefix\n{}{}",
            offer("x.sh", "never send"),
            "~~~netcatty-file\nunterminated"
        );
        assert_eq!(split_offers(&private, true).markdown, "prefix\n\n");
        for name in [
            "/x.md",
            "..\\x.txt",
            ".x.md",
            " x.txt",
            "PRN.md",
            "COm¹.txt",
            "a\u{202e}.md",
            "a:1.csv",
            "file",
        ] {
            assert!(
                split_offers(&offer(name, "body"), false).files.is_empty(),
                "{name}"
            );
        }
        let chinese = "界".repeat(MAX_BYTES / 3);
        assert_eq!(
            split_offers(&offer("x.txt", &chinese), false).files.len(),
            1
        );
        assert!(
            split_offers(&offer("x.txt", &(chinese + "界")), false)
                .files
                .is_empty()
        );
    }
}
