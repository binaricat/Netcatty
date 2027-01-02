mod folders;
use super::*;
use crate::autocomplete::{suggest, Preferences, Suggestion};
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::{AnyElement, App, ScrollHandle, StatefulInteractiveElement};
use std::time::{Duration, Instant};

fn path_completion_icon(kind: &str) -> Option<AnyElement> {
    let (icon, color) = match kind {
        "folder" => (IconName::Folder, 0x38bdf8),
        "file" => (IconName::File, 0x94a3b8),
        "symlink" => (IconName::Link, 0xa78bfa),
        _ => return None,
    };
    Some(
        div()
            .size(px(18.))
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .child(Icon::new(icon).size(px(14.)).text_color(gpui_kit::rgb(color)))
            .into_any_element(),
    )
}

/// CSS `#RRGGBB15` is an 8-bit alpha of 0x15, not a 15% mix.
const SOURCE_TINT_ALPHA: f32 = 21.0 / 255.0;

struct SourceChip {
    label: &'static str,
    name: &'static str,
    color: u32,
}

fn source_chip(kind: &str) -> SourceChip {
    let (label, name, color) = match kind {
        "history" => ("h", "History", 0xfbbf24),
        "command" => ("c", "Command", 0x34d399),
        "subcommand" => ("s", "Subcommand", 0x60a5fa),
        "option" => ("o", "Option", 0xa78bfa),
        "argument" => ("a", "Argument", 0xf87171),
        "snippet" => ("{}", "Snippet", 0xc084fc),
        "plugin" => ("P", "Plugin", 0xf472b6),
        _ => ("p", "Path", 0x38bdf8),
    };
    SourceChip { label, name, color }
}

fn is_path_completion(kind: &str) -> bool {
    matches!(kind, "file" | "folder" | "symlink" | "path")
}

pub(super) struct PopupPaint {
    pub bg: gpui_kit::Hsla,
    pub fg: gpui_kit::Hsla,
    pub border: gpui_kit::Hsla,
    pub dim: gpui_kit::Hsla,
    pub selected: gpui_kit::Hsla,
    pub hover: gpui_kit::Hsla,
    pub rail: Vec<gpui_kit::BoxShadow>,
    pub shadow: Vec<gpui_kit::BoxShadow>,
}

fn popup_paint(
    background: gpui_kit::Hsla,
    foreground: gpui_kit::Hsla,
    cursor: gpui_kit::Hsla,
    selection: gpui_kit::Hsla,
    upward: bool,
) -> PopupPaint {
    use crate::themes::mix_srgb_hsla;
    use gpui_kit::{hsla, point, px, BoxShadow, Rgba};
    let accent = [cursor, selection, foreground]
        .into_iter()
        .find(|color| Rgba::from(*color).a > 0.0)
        .unwrap_or(foreground);
    let rail = mix_srgb_hsla(accent, background, 0.60);
    PopupPaint {
        bg: mix_srgb_hsla(foreground, background, 0.08),
        fg: foreground,
        border: mix_srgb_hsla(foreground, background, 0.25),
        dim: mix_srgb_hsla(foreground, background, 0.50),
        selected: mix_srgb_hsla(accent, background, 0.26),
        hover: mix_srgb_hsla(accent, background, 0.12),
        rail: vec![BoxShadow {
            color: rail,
            offset: point(px(2.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(0.),
            inset: true,
        }],
        shadow: vec![BoxShadow {
            color: hsla(0.0, 0.0, 0.0, 0.15),
            offset: point(px(0.), px(if upward { -2. } else { 2. })),
            blur_radius: px(6.),
            spread_radius: px(0.),
            inset: false,
        }],
    }
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Selectable detail copy. Snippets keep their line breaks in a `<pre>`.
fn detail_body(snippet: bool, body: &str, font: &str, color: gpui_kit::Hsla) -> gpui_kit::AnyElement {
    let html = if snippet {
        format!(
            "<pre style=\"white-space:pre-wrap;font-family:{font}\">{}</pre>",
            escape_html(body)
        )
    } else {
        format!("<p>{}</p>", escape_html(body).replace('\n', "<br>"))
    };
    div()
        .id("terminal-completion-detail-body")
        .debug_selector(|| "terminal-completion-detail-body".into())
        .child(
            gpui_kit::base::text::TextView::html("terminal-completion-detail-copy", html)
                .selectable(true)
                .text_size(px(if snippet { 11. } else { 12. }))
                .line_height(px(if snippet { 15.4 } else { 18. }))
                .text_color(color),
        )
        .into_any_element()
}

fn dir_chevron(scope: usize, index: usize, visible: bool, color: gpui_kit::Hsla) -> gpui_kit::AnyElement {
    div()
        .id(("terminal-completion-dir-chevron", scope * 1000 + index))
        .debug_selector(move || format!("terminal-completion-dir-chevron-{scope}-{index}"))
        .ml(px(2.))
        .flex_shrink_0()
        .text_size(px(10.))
        .text_color(color)
        .opacity(if visible { 0.6 } else { 0.0 })
        .child("›")
        .into_any_element()
}

#[derive(Default)]
pub(super) struct Completion {
    folders: Vec<folders::Folder>,
    focused_folder: Option<usize>,
    ghost: Option<String>,
    last_query: Option<Instant>,
    baseline: String,
    prompt_base: Option<String>,
    visible_line: String,
    query_policy: Option<(&'static str, bool, bool)>,
    query_suppressed: bool,
    suggestions: Vec<Suggestion>,
    dismissed: Option<String>,
    selected: Option<usize>,
    hovered: Option<usize>,
    hover_clear_at: Option<Instant>,
    revision: u64,
    pending_echo: Option<(String, Instant)>,
    scroll: ScrollHandle,
    pub(in crate::view) esc_meta: Option<Instant>,
    tracker: crate::autocomplete_runtime::AutocompleteInputTracker,
}
const ECHO_WAIT: Duration = Duration::from_millis(700);

impl Completion {
    // A recently sent live preview can run ahead of the PTY. Reuse only a
    // reliable prefix-aligned line, as resolve_autocomplete_query_input does.
    fn preview_echo_pending(&self, observed: &str) -> bool {
        self.pending_echo.as_ref().is_some_and(|(sent, since)| {
            since.elapsed() < ECHO_WAIT
                && self.tracker.typed_buffer_reliable
                && self.tracker.typed_input_buffer == *sent
                && self.visible_line == *sent
                && (sent.starts_with(observed) || observed.starts_with(sent))
        })
    }

    fn should_query(&self, line: &str, policy: (&'static str, bool, bool)) -> bool {
        // A preview keeps the typed baseline until it is accepted, edited or dismissed.
        let policy_changed = !self.tracker.preview_active && self.query_policy != Some(policy);
        policy_changed || (self.visible_line != line && self.baseline != line)
    }

    fn awaiting_shell_redraw(&mut self, line: Option<&str>) -> bool {
        let Some((expected, since)) = &self.pending_echo else { return false };
        // A delayed PTY can still show the parent or a partial child. Keep
        // that listing hidden until the echo changes; key acceptance retains
        // its own deadline in preview_echo_pending.
        let folder_prefix = self.tracker.preview_active
            && self.focused_folder.and_then(|i| self.folders.get(i)).is_some_and(|folder| {
                line.is_some_and(|s| s.starts_with(&folder.parent) && expected.starts_with(s))
            });
        if line != Some(expected.as_str()) && (since.elapsed() < ECHO_WAIT || folder_prefix) {
            return true;
        }
        self.pending_echo = None;
        false
    }
    fn clear(&mut self) {
        self.folders.clear();
        self.focused_folder = None;
        self.pending_echo = None;
        self.revision = self.revision.wrapping_add(1);
        self.ghost = None;
        self.baseline.clear();
        self.prompt_base = None;
        self.visible_line.clear();
        self.suggestions.clear();
        self.selected = None;
        self.hovered = None;
        self.hover_clear_at = None;
    }
    fn dismiss(&mut self, line: String) {
        self.clear();
        self.pending_echo = Some((line.clone(), Instant::now()));
        self.dismissed = Some(line)
    }
}

mod state;
mod popup;

#[cfg(test)]
#[path = "autocomplete_tests.rs"]
mod autocomplete_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod ghost_tests;
mod ghost;
#[cfg(all(test, feature = "ui-tests"))]
mod snippet_completion_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod autocomplete_keyboard_tests;
