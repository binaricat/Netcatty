use super::*;

pub(super) const NOTES_OUTLINE_WIDTH: f32 = 256.0;
pub(super) const NOTES_BODY_INSET: f32 = 32.0;
pub(super) const NOTES_SEARCH_PREFIX: &str = "vault.notes.search.";
pub(super) const NOTES_FOLDER_PREFIX: &str = "vault.notes.folder.";
pub(super) const NOTES_TITLE_PREFIX: &str = "vault.notes.title.";
pub(super) const NOTES_BODY_PREFIX: &str = "vault.notes.body.";
pub(super) const NOTES_TAG_PREFIX: &str = "vault.notes.tag.";
pub(super) const NOTE_EXPORT_KEYS: &str = "NetcattyNoteExportMenu";
pub(super) struct NoteExportBindings;
impl Global for NoteExportBindings {}

/// Official `MarkdownActionType` (`domain/notes.ts:782-968` & `NoteToolbar.tsx:71-91`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkdownAction {
    Undo,
    Redo,
    H1,
    H2,
    H3,
    H4,
    Bold,
    Italic,
    Strikethrough,
    Underline,
    Code,
    Bullet,
    Number,
    Task,
    Quote,
    CodeBlock,
    Math,
    Table,
    Divider,
    Link,
    Image,
}

impl MarkdownAction {
    pub(super) fn label_key(self) -> &'static str {
        match self {
            Self::Undo => "notes.toolbar.undo",
            Self::Redo => "notes.toolbar.redo",
            Self::H1 => "notes.toolbar.h1",
            Self::H2 => "notes.toolbar.h2",
            Self::H3 => "notes.toolbar.h3",
            Self::H4 => "notes.toolbar.h4",
            Self::Bold => "notes.toolbar.bold",
            Self::Italic => "notes.toolbar.italic",
            Self::Strikethrough => "notes.toolbar.strikethrough",
            Self::Underline => "notes.toolbar.underline",
            Self::Code => "notes.toolbar.inlineCode",
            Self::Bullet => "notes.toolbar.bulletList",
            Self::Number => "notes.toolbar.orderedList",
            Self::Task => "notes.toolbar.taskList",
            Self::Quote => "notes.toolbar.quote",
            Self::CodeBlock => "notes.toolbar.codeBlock",
            Self::Math => "notes.toolbar.mathFormula",
            Self::Table => "notes.toolbar.table",
            Self::Divider => "notes.toolbar.divider",
            Self::Link => "notes.toolbar.link",
            Self::Image => "notes.toolbar.image",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrapMarkdownResult {
    pub text: String,
    pub selection_start: usize,
    pub selection_end: usize,
}

pub(super) fn clamp_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

pub(super) fn format_selected_markdown_list_lines(
    content: &str,
    marker: impl Fn(usize) -> String,
) -> (String, usize, usize) {
    let mut cursor = 0usize;
    let mut item_index = 0usize;
    let mut sel_start: Option<usize> = None;
    let mut sel_end: Option<usize> = None;
    let mut out_lines = Vec::new();
    for line in content.split('\n') {
        if line.trim_matches(netcatty_domain::collation::js_whitespace).is_empty() {
            cursor += line.len() + 1;
            out_lines.push(line.to_string());
            continue;
        }
        let prefix = marker(item_index);
        item_index += 1;
        let formatted_line = format!("{prefix}{line}");
        if sel_start.is_none() {
            sel_start = Some(cursor + prefix.len());
        }
        sel_end = Some(cursor + formatted_line.len());
        cursor += formatted_line.len() + 1;
        out_lines.push(formatted_line);
    }
    (
        out_lines.join("\n"),
        sel_start.unwrap_or(0),
        sel_end.unwrap_or(0),
    )
}

pub(super) fn format_selected_markdown_quote_lines(content: &str) -> (String, usize, usize) {
    let mut cursor = 0usize;
    let mut sel_start: Option<usize> = None;
    let mut sel_end: Option<usize> = None;
    let mut out_lines = Vec::new();
    for line in content.split('\n') {
        let prefix = if line.is_empty() { ">" } else { "> " };
        let formatted_line = format!("{prefix}{line}");
        if !line.is_empty() {
            if sel_start.is_none() {
                sel_start = Some(cursor + prefix.len());
            }
            sel_end = Some(cursor + formatted_line.len());
        }
        cursor += formatted_line.len() + 1;
        out_lines.push(formatted_line);
    }
    (
        out_lines.join("\n"),
        sel_start.unwrap_or(0),
        sel_end.unwrap_or(0),
    )
}

/// 1:1 port of official `wrapMarkdownSyntax` (`domain/notes.ts:782-968`).
pub fn wrap_markdown_syntax(
    text: &str,
    start: usize,
    end: usize,
    action: MarkdownAction,
) -> WrapMarkdownResult {
    let start = clamp_char_boundary(text, start);
    let end = clamp_char_boundary(text, end.max(start));
    let before = &text[..start];
    let selected = &text[start..end];
    let after = &text[end..];
    let block_content = |fallback: &str| -> String {
        if selected.trim_matches(netcatty_domain::collation::js_whitespace).is_empty() {
            fallback.to_string()
        } else {
            selected.to_string()
        }
    };

    match action {
        MarkdownAction::Bold => {
            let content = if selected.is_empty() { "bold text" } else { selected };
            WrapMarkdownResult {
                text: format!("{before}**{content}**{after}"),
                selection_start: start + 2,
                selection_end: start + 2 + content.len(),
            }
        }
        MarkdownAction::Italic => {
            let content = if selected.is_empty() { "italic text" } else { selected };
            WrapMarkdownResult {
                text: format!("{before}*{content}*{after}"),
                selection_start: start + 1,
                selection_end: start + 1 + content.len(),
            }
        }
        MarkdownAction::Strikethrough => {
            let content = if selected.is_empty() {
                "strikethrough text"
            } else {
                selected
            };
            WrapMarkdownResult {
                text: format!("{before}~~{content}~~{after}"),
                selection_start: start + 2,
                selection_end: start + 2 + content.len(),
            }
        }
        MarkdownAction::Underline => {
            let content = if selected.is_empty() {
                "underlined text"
            } else {
                selected
            };
            WrapMarkdownResult {
                text: format!("{before}<u>{content}</u>{after}"),
                selection_start: start + 3,
                selection_end: start + 3 + content.len(),
            }
        }
        MarkdownAction::Code => {
            let content = if selected.is_empty() { "code" } else { selected };
            WrapMarkdownResult {
                text: format!("{before}`{content}`{after}"),
                selection_start: start + 1,
                selection_end: start + 1 + content.len(),
            }
        }
        MarkdownAction::CodeBlock => {
            let opening = "\n```bash\n";
            let insert = format!("{opening}{selected}\n```\n");
            WrapMarkdownResult {
                text: format!("{before}{insert}{after}"),
                selection_start: start + opening.len(),
                selection_end: start + opening.len() + selected.len(),
            }
        }
        MarkdownAction::H1 => {
            let content = if selected.is_empty() { "Heading 1" } else { selected };
            WrapMarkdownResult {
                text: format!("{before}\n# {content}\n{after}"),
                selection_start: start + 3,
                selection_end: start + 3 + content.len(),
            }
        }
        MarkdownAction::H2 => {
            let content = if selected.is_empty() { "Heading 2" } else { selected };
            WrapMarkdownResult {
                text: format!("{before}\n## {content}\n{after}"),
                selection_start: start + 4,
                selection_end: start + 4 + content.len(),
            }
        }
        MarkdownAction::H3 => {
            let content = if selected.is_empty() { "Heading 3" } else { selected };
            WrapMarkdownResult {
                text: format!("{before}\n### {content}\n{after}"),
                selection_start: start + 5,
                selection_end: start + 5 + content.len(),
            }
        }
        MarkdownAction::H4 => {
            let content = if selected.is_empty() { "Heading 4" } else { selected };
            WrapMarkdownResult {
                text: format!("{before}\n#### {content}\n{after}"),
                selection_start: start + 6,
                selection_end: start + 6 + content.len(),
            }
        }
        MarkdownAction::Quote => {
            let content = block_content("Quote");
            let (formatted, s0, s1) = format_selected_markdown_quote_lines(&content);
            WrapMarkdownResult {
                text: format!("{before}\n{formatted}\n{after}"),
                selection_start: start + 1 + s0,
                selection_end: start + 1 + s1,
            }
        }
        MarkdownAction::Bullet => {
            let content = block_content("List item");
            let (formatted, s0, s1) =
                format_selected_markdown_list_lines(&content, |_| "- ".to_string());
            WrapMarkdownResult {
                text: format!("{before}\n{formatted}\n{after}"),
                selection_start: start + 1 + s0,
                selection_end: start + 1 + s1,
            }
        }
        MarkdownAction::Number => {
            let content = block_content("List item");
            let (formatted, s0, s1) =
                format_selected_markdown_list_lines(&content, |idx| format!("{}. ", idx + 1));
            WrapMarkdownResult {
                text: format!("{before}\n{formatted}\n{after}"),
                selection_start: start + 1 + s0,
                selection_end: start + 1 + s1,
            }
        }
        MarkdownAction::Task => {
            let content = block_content("Task");
            let (formatted, s0, s1) =
                format_selected_markdown_list_lines(&content, |_| "- [ ] ".to_string());
            WrapMarkdownResult {
                text: format!("{before}\n{formatted}\n{after}"),
                selection_start: start + 1 + s0,
                selection_end: start + 1 + s1,
            }
        }
        MarkdownAction::Divider => {
            let insert = "\n---\n";
            WrapMarkdownResult {
                text: format!("{before}{insert}{after}"),
                selection_start: start + insert.len(),
                selection_end: start + insert.len(),
            }
        }
        MarkdownAction::Table => {
            let table = "\n| Column 1 | Column 2 | Column 3 |\n| :--- | :--- | :--- |\n| Cell 1 | Cell 2 | Cell 3 |\n";
            WrapMarkdownResult {
                text: format!("{before}{table}{after}"),
                selection_start: start + table.len(),
                selection_end: start + table.len(),
            }
        }
        MarkdownAction::Link => {
            let title = if selected.is_empty() { "Link text" } else { selected };
            let insert = format!("[{title}](https://)");
            WrapMarkdownResult {
                text: format!("{before}{insert}{after}"),
                selection_start: start + title.len() + 3,
                selection_end: start + title.len() + 11,
            }
        }
        MarkdownAction::Image => {
            let alt = if selected.is_empty() {
                "Image description"
            } else {
                selected
            };
            let insert = format!("![{alt}](https://)");
            WrapMarkdownResult {
                text: format!("{before}{insert}{after}"),
                selection_start: start + alt.len() + 4,
                selection_end: start + alt.len() + 12,
            }
        }
        MarkdownAction::Math => {
            let opening = "\n```latex\n";
            let insert = format!("{opening}{selected}\n```\n");
            WrapMarkdownResult {
                text: format!("{before}{insert}{after}"),
                selection_start: start + opening.len(),
                selection_end: start + opening.len() + selected.len(),
            }
        }
        MarkdownAction::Undo | MarkdownAction::Redo => WrapMarkdownResult {
            text: text.to_string(),
            selection_start: start,
            selection_end: end,
        },
    }
}

