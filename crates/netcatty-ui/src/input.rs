mod document_colors;

use gpui_kit::base::TextViewStyle;
use gpui_kit::component::input::{Editor, EditorState, Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
pub use markdown_editor::{
    BlockEditor, BlockEditorEvent, BlockEditorState, BlockEditorStyle, BlockKind, EditorCommand,
    EditorToolbar, ImagePolicy, ToggleToolbar,
};

use crate::tokens::{MONO_FONT_FAMILY, RADIUS_MD, UiTokens};

/// Real editable multi-line textarea styled 1:1 with `components/ui/textarea.tsx`.
#[derive(IntoElement)]
pub struct NcTextarea {
    state: Entity<InputState>,
    tokens: UiTokens,
    min_height_px: f32,
    max_height_px: Option<f32>,
    monospace: bool,
    disabled: bool,
    error: bool,
}

impl NcTextarea {
    pub fn new(state: &Entity<InputState>, tokens: &UiTokens) -> Self {
        Self {
            state: state.clone(),
            tokens: *tokens,
            min_height_px: 80.0,
            max_height_px: None,
            monospace: false,
            disabled: false,
            error: false,
        }
    }

    pub fn min_h(mut self, height_px: f32) -> Self {
        self.min_height_px = height_px.max(40.0);
        self
    }

    pub fn max_h(mut self, height_px: f32) -> Self {
        self.max_height_px = Some(height_px.max(self.min_height_px));
        self
    }

    pub fn monospace(mut self, monospace: bool) -> Self {
        self.monospace = monospace;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn error(mut self, error: bool) -> Self {
        self.error = error;
        self
    }
}

impl RenderOnce for NcTextarea {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let border_col = if self.error { t.destructive } else { t.input };

        let input = Input::new(&self.state)
            .appearance(false)
            .disabled(self.disabled)
            .h_full();

        div()
            .w_full()
            .min_h(px(self.min_height_px))
            .when_some(self.max_height_px, |this, max_h| this.max_h(px(max_h)))
            .px(px(12.0))
            .py(px(8.0))
            .rounded(px(RADIUS_MD))
            .border_1()
            .border_color(border_col)
            .bg(t.background)
            .text_size(px(13.0))
            .text_color(t.foreground)
            .when(self.monospace, |this| this.font_family(MONO_FONT_FAMILY))
            .when(self.disabled, |this| this.opacity(0.5))
            .child(input)
    }
}

/// Monaco-grade source code / Markdown editor backed by `gpui_kit::component::input::EditorState` + `Editor`.
///
/// Supports line numbers, soft wrap, code folding, indent guides, auto-closing pairs,
/// built-in search/replace (`Cmd+F` / `Cmd+H`), and Tree-sitter syntax highlighting.
#[derive(IntoElement)]
pub struct NcCodeEditor {
    state: Entity<EditorState>,
    tokens: UiTokens,
    min_height_px: Option<f32>,
    height_px: Option<f32>,
    full_height: bool,
    bordered: bool,
    disabled: bool,
    readonly: bool,
    font_size_px: f32,
    line_height_px: Option<f32>,
    document_colors: bool,
    document_right_inset: f32,
}

impl NcCodeEditor {
    pub fn new(state: &Entity<EditorState>, tokens: &UiTokens) -> Self {
        Self {
            state: state.clone(),
            tokens: *tokens,
            min_height_px: None,
            height_px: None,
            full_height: true,
            bordered: true,
            disabled: false,
            readonly: false,
            document_colors: false,
            document_right_inset: 0.0,
            font_size_px: 13.0,
            line_height_px: None,
        }
    }

    pub fn min_h(mut self, height_px: f32) -> Self {
        self.min_height_px = Some(height_px.max(60.0));
        self.full_height = false;
        self
    }

    pub fn h(mut self, height_px: f32) -> Self {
        self.height_px = Some(height_px.max(60.0));
        self.full_height = false;
        self
    }

    pub fn h_full(mut self) -> Self {
        self.full_height = true;
        self
    }

    pub fn bordered(mut self, bordered: bool) -> Self {
        self.bordered = bordered;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn readonly(mut self, readonly: bool) -> Self {
        self.readonly = readonly;
        self
    }

    pub fn document_right_inset(mut self, pixels: f32) -> Self {
        self.document_right_inset = pixels;
        self
    }

    pub fn document_colors(mut self) -> Self {
        self.document_colors = true;
        self
    }

    pub fn font_size(mut self, size_px: f32) -> Self {
        self.font_size_px = size_px.clamp(10.0, 24.0);
        self
    }

    pub fn line_height(mut self, height_px: f32) -> Self {
        self.line_height_px = Some(height_px);
        self
    }
}

struct DocumentFont {
    family: SharedString,
    resolved: bool,
}
impl Global for DocumentFont {}

fn pick_document_font_family(installed: &[String]) -> &'static str {
    let candidates: &[&str] = if cfg!(target_os = "macos") {
        &["Menlo", "Monaco", "Courier New"]
    } else if cfg!(target_os = "windows") {
        &["Consolas", "Courier New"]
    } else {
        &["Droid Sans Mono", "monospace", "DejaVu Sans Mono"]
    };
    candidates
        .iter()
        .find(|name| installed.iter().any(|font| font.eq_ignore_ascii_case(name)))
        .copied()
        .unwrap_or(MONO_FONT_FAMILY)
}

/// Populate `document_font_family` from an already-scanned system font list without triggering
/// a duplicate OS font enumeration.
pub fn resolve_document_font_from_installed(installed: &[String], cx: &mut App) {
    let resolved = pick_document_font_family(installed);
    let changed = cx
        .try_global::<DocumentFont>()
        .is_none_or(|state| !state.resolved || state.family.as_ref() != resolved);
    if changed {
        cx.set_global(DocumentFont {
            family: resolved.into(),
            resolved: true,
        });
    }
}

/// Monaco chooses a system monospace family for the file editor on each platform.
/// Never blocks the UI thread: returns `MONO_FONT_FAMILY` immediately until the background
/// font scan completes, then refreshes windows if a preferred system family is installed.
pub fn document_font_family(cx: &mut App) -> SharedString {
    if let Some(font) = cx.try_global::<DocumentFont>() {
        return font.family.clone();
    }
    let fallback: SharedString = MONO_FONT_FAMILY.into();
    cx.set_global(DocumentFont {
        family: fallback.clone(),
        resolved: false,
    });
    let text_system = cx.text_system().clone();
    let probe = cx.background_executor().spawn(async move {
        let installed = text_system.all_font_names();
        pick_document_font_family(&installed)
    });
    cx.spawn(async move |cx| {
        let resolved = probe.await;
        let _ = cx.update(|cx| {
            let changed = cx
                .try_global::<DocumentFont>()
                .is_none_or(|state| !state.resolved || state.family.as_ref() != resolved);
            cx.set_global(DocumentFont {
                family: resolved.into(),
                resolved: true,
            });
            if changed {
                cx.refresh_windows();
            }
        });
    })
    .detach();
    fallback
}

impl RenderOnce for NcCodeEditor {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        use gpui_kit::component::Sizable as _;
        let mut editor = Editor::new(&self.state)
            .appearance(false)
            .bordered(false)
            .disabled(self.disabled)
            .readonly(self.readonly)
            .when(self.document_colors, |this| this.xsmall().pl(px(14.)).text_color(t.foreground).gutter_style(
                gpui_kit::component::input::GutterStyle::default()
                    .with_line_number_color(t.muted_foreground)
                    .with_active_line_number_color(t.foreground)
            ))
            .font_family(if self.document_colors { document_font_family(cx) } else { MONO_FONT_FAMILY.into() })
            .when_some(self.line_height_px, |editor, height| editor.line_height(px(height)))
            .text_size(px(self.font_size_px));
        if let Some(h) = self.height_px {
            editor = editor.h(px(h));
        } else if self.full_height {
            editor = editor.h(relative(1.0));
        }

        div()
            .relative()
            .w_full()
            .when(self.full_height, |this| this.flex_1().min_h_0().h_full())
            .when_some(self.min_height_px, |this, mh| this.min_h(px(mh)))
            .when_some(self.height_px, |this, h| this.h(px(h)))
            .rounded(px(RADIUS_MD))
            .when(self.bordered, |this| {
                this.border_1().border_color(t.input).bg(t.background)
            })
            .overflow_hidden()
            .text_color(t.foreground)
            .when(self.disabled, |this| this.opacity(0.5))
            .when(self.document_colors, |this| this
                .bg(t.background)
                .child(document_colors::before_editor_paint(self.state,t,self.document_right_inset)))
            .child(editor)
    }
}

/// Block-based WYSIWYG Markdown editor backed by `gpui-kit-markdown-editor` (`markdown_editor`).
///
/// Supports live headings, nested/task lists, blockquotes, fenced code blocks with Tree-sitter
/// syntax highlighting, editable tables with row/column handles, inline bold/italic/code/links,
/// Markdown input rules (`# `, `- `, ```` ``` ````), IME, undo/redo, and an optional formatting
/// toolbar.
///
/// Requires calling `netcatty_ui::init_markdown_editor(cx)` once at app startup after
/// `gpui_kit::init(cx)`.
#[derive(IntoElement)]
pub struct NcMarkdownEditor {
    state: Entity<BlockEditorState>,
    tokens: UiTokens,
    toolbar: bool,
    bordered: bool,
    full_height: bool,
    min_height_px: Option<f32>,
    padding_x_px: f32,
    padding_y_px: f32,
    padding_top_px: Option<f32>,
    font_size_px: f32,
    scroll_handle: Option<ScrollHandle>,
}

impl NcMarkdownEditor {
    pub fn new(state: &Entity<BlockEditorState>, tokens: &UiTokens) -> Self {
        Self {
            state: state.clone(),
            tokens: *tokens,
            toolbar: true,
            bordered: false,
            full_height: true,
            min_height_px: None,
            padding_x_px: 20.0,
            padding_y_px: 16.0,
            padding_top_px: None,
            font_size_px: NOTE_BODY_FONT_SIZE_PX,
            scroll_handle: None,
        }
    }

    pub fn toolbar(mut self, show: bool) -> Self {
        self.toolbar = show;
        self
    }

    pub fn bordered(mut self, bordered: bool) -> Self {
        self.bordered = bordered;
        self
    }

    pub fn full_height(mut self, full_height: bool) -> Self {
        self.full_height = full_height;
        self
    }

    pub fn min_h(mut self, height_px: f32) -> Self {
        self.min_height_px = Some(height_px.max(80.0));
        self.full_height = false;
        self
    }

    pub fn padding(mut self, px_x: f32, px_y: f32) -> Self {
        self.padding_x_px = px_x.max(0.0);
        self.padding_y_px = px_y.max(0.0);
        self
    }

    /// Top padding before the first block's own Electron margin is added.
    /// Defaults to the vertical padding from [`Self::padding`].
    pub fn padding_top(mut self, px_y: f32) -> Self {
        self.padding_top_px = Some(px_y.max(0.0));
        self
    }

    pub fn scroll_handle(mut self, handle: ScrollHandle) -> Self {
        self.scroll_handle = Some(handle);
        self
    }

    pub fn font_size(mut self, size_px: f32) -> Self {
        self.font_size_px = size_px.max(1.0);
        self
    }
}

const NOTE_BODY_FONT_SIZE_PX: f32 = 14.0;
const NOTE_BODY_LINE_HEIGHT: f32 = 1.75;
const NOTE_CODE_FONT_SIZE_PX: f32 = 13.0;
/// Electron `p { margin: 0.55rem 0 }` at its 16px root (`html` font-size 16px,
/// body 14px with `line-height: 1.75`, both read over CDP on 2006ae15).
const NOTE_PARAGRAPH_GAP_PX: f32 = 8.8;

/// Notes Live Preview typography, from Electron `components/notes/mdxEditor.css`
/// (`.netcatty-mdx-content` headings, paragraphs, inline code and blockquotes).
fn live_preview_text_style(
    tokens: &UiTokens,
    theme: &gpui_kit::base::Theme,
    readonly: bool,
    rem_px: f32,
) -> TextViewStyle {
    use gpui::{FontWeight, StyleRefinement, px, rems};
    // Per level: Electron's size, line height and margins from
    // `mdxEditor.css` (`1.1/1/0.85rem` above, `0.7/0.6/0.5rem` below,
    // `1.2/1.25/1.35` line heights), with the margin above reduced by the
    // 8.8px paragraph gap that always precedes the block here. gpui-base
    // scales its own heading gaps from the heading's size instead, which put
    // a heading 12 to 18 rows further down than Electron.
    let heading = |size_px: f32, top_px: f32, bottom_px: f32, line_px: f32| {
        StyleRefinement::default()
            .text_size(px(size_px))
            .font_weight(FontWeight::SEMIBOLD)
            .pt(px(top_px))
            .pb(px(bottom_px))
            .line_height(px(line_px))
    };
    let style = TextViewStyle::from_theme(theme)
        // Electron's rem is 16px; the app's is the theme font size (13px),
        // which would shrink a `rems(0.55)` gap to 7.15px, so the gap is given
        // in px and converted to whatever rem base the window has.
        .with_paragraph_gap(rems(NOTE_PARAGRAPH_GAP_PX / rem_px))
        .with_heading(move |level| match level {
            1 => heading(27.2, 8.8, 11.2, 32.64),
            2 => heading(20.8, 7.2, 9.6, 26.),
            3 => heading(16.8, 4.8, 8., 22.68),
            _ => StyleRefinement::default(),
        })
        .with_code_block(
            // No top padding: Electron's CodeMirror block starts flush with its
            // first line. The bottom padding is Electron's room below the last
            // code line, measured at 1400x900 dark (code line -> next block
            // ink top: 47px before a paragraph, 49px before a quote) with the
            // 8.8px paragraph gap that follows the block.
            StyleRefinement::default()
                .bg(gpui::transparent_black())
                .border_color(gpui::transparent_black())
                .px(px(0.))
                .pt(px(0.))
                .pb(px(16.4)),
        )
        .with_inline_code(gpui::HighlightStyle {
            background_color: Some(tokens.secondary.alpha(0.8)),
            ..Default::default()
        })
        .with_inline_code_style(
            StyleRefinement::default()
                .text_size(px(NOTE_CODE_FONT_SIZE_PX))
                .bg(tokens.secondary.alpha(0.8))
                .rounded(px(4.))
                .px(px(4.8))
                .py(px(1.92)),
        );
    if readonly {
        style
    } else {
        // Electron `blockquote { margin: 0.7rem 0; padding-left: 0.85rem }`,
        // and its margins collapse, so the quote box starts 11.2px after a
        // paragraph, a code block and a list alike (measured over CDP on
        // 2006ae15). Here the 8.8px paragraph gap already stands on each side;
        // Electron's exact remainder (2.4px above, 2.4px below) measured one
        // row short above and below the quote, because the body lines sit on
        // 24px boxes against Electron's 24.5px. 2px above and 3.2px below put
        // the quote and the block after it on Electron's ink rows
        // (code line -> quote 49, quote -> paragraph 36); the one row left
        // above a quote after a paragraph is the fractional line box, not the
        // margins.
        style.with_blockquote_style(
            StyleRefinement::default()
                .pl(px(13.6))
                .mt(px(2.))
                .mb(px(3.2)),
        )
    }
}

/// Electron's top margin of the first block, in px at a 16px rem
/// (`mdxEditor.css`: `h1 { margin: 1.1rem 0 0.7rem }`, `h2 { 1rem }`,
/// `h3 { 0.85rem }`, `p` / `ul` / `ol` `0.55rem`, `blockquote` `0.7rem`, code
/// block none), less what the heading style puts above the block:
/// `8.8/7.2/4.8px`. `gpui-base` gives a first heading no top gap at all
/// (`text/node.rs:4614`), so the canvas carries it instead. Headings below h3
/// are not styled by `mdxEditor.css` and stay at 0.
///
/// The heading values are the CSS ones less what the heading style above
/// already puts above the block (`8.8/7.2/4.8px`): the whole top margin
/// (17.6/16/13.6px at a 16px rem) is the sum of the two. h1's 7.8 is 1px less
/// because the 32.64px line box sets the taller ink row one device pixel
/// lower than Electron's same box does (measured at 1400x900 dark).
fn first_block_top_margin_px(kind: Option<BlockKind>) -> f32 {
    match kind {
        Some(BlockKind::Heading { level }) => match level {
            1 => 7.8,
            2 => 8.8,
            3 => 8.8,
            _ => 0.0,
        },
        Some(BlockKind::Paragraph) | Some(BlockKind::List { .. }) => 8.8,
        // 0.7rem less the 2px the blockquote style already puts above the block.
        Some(BlockKind::Blockquote) => 9.2,
        _ => 0.0,
    }
}

impl RenderOnce for NcMarkdownEditor {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let theme = gpui_kit::base::Theme::global(cx).clone();
        // Everything read from the editor state is taken before the globals
        // below are swapped, so the read borrow ends first.
        let (show_toolbar, readonly, scroll, first_kind) = {
            let state_ref = self.state.read(cx);
            let first_kind = state_ref
                .model()
                .document()
                .root()
                .children()
                .next()
                .map(|block| block.kind());
            (
                self.toolbar && !state_ref.is_toolbar_hidden(),
                state_ref.is_readonly(),
                self.scroll_handle.or_else(|| state_ref.scroll_handle()),
                first_kind,
            )
        };

        // Per gpui-kit-markdown-editor contract: apply `min_h_full()` and padding directly to
        // `BlockEditor` inside the scroll container so clicking anywhere in empty space focuses.
        let previous_defaults = cx.try_global::<gpui_kit::base::TextViewDefaults>().cloned();
        cx.set_global(
            gpui_kit::base::TextViewDefaults::new()
                .with_style(live_preview_text_style(
                    &t,
                    &theme,
                    readonly,
                    f32::from(window.rem_size()),
                )),
        );
        let padding_top_px = self.padding_top_px.unwrap_or(self.padding_y_px)
            + first_block_top_margin_px(first_kind);
        let editor_el = gpui::RenderOnce::render(
            BlockEditor::new(&self.state)
                .min_h_full()
                // The editor derives its body-relative metrics and its culling
                // geometry from the typography in effect where it is rendered,
                // so the note font size and line height are set on the editor
                // itself rather than only on the scroll container around it.
                .text_size(px(self.font_size_px))
                .line_height(px(self.font_size_px * NOTE_BODY_LINE_HEIGHT))
                .px(px(self.padding_x_px))
                .pt(px(padding_top_px))
                .pb(px(self.padding_y_px)),
            window,
            cx,
        )
        .into_any_element();
        match previous_defaults {
            Some(previous) => cx.set_global(previous),
            None => {
                cx.remove_global::<gpui_kit::base::TextViewDefaults>();
            }
        }

        let viewport = div()
            .id(("nc-md-editor-scroll", self.state.entity_id()))
            .text_size(px(self.font_size_px))
            .line_height(px(self.font_size_px * NOTE_BODY_LINE_HEIGHT))
            .w_full()
            .min_w_0()
            .when(self.full_height, |this| this.flex_1().min_h_0().h_full())
            .when_some(self.min_height_px, |this, mh| this.min_h(px(mh)))
            .overflow_y_scroll()
            .when_some(scroll, |this, handle| this.track_scroll(&handle))
            .text_color(t.foreground)
            .child(editor_el);

        div()
            .w_full()
            .min_w_0()
            .when(self.full_height, |this| this.flex_1().min_h_0().h_full())
            .flex()
            .flex_col()
            .when(self.bordered, |this| {
                this.rounded(px(RADIUS_MD))
                    .border_1()
                    .border_color(t.input)
                    .bg(t.background)
                    .overflow_hidden()
            })
            .when(show_toolbar, |this| {
                this.child(
                    div()
                        .flex_shrink_0()
                        .px(px(8.0))
                        .py(px(4.0))
                        .border_b_1()
                        .border_color(t.border.alpha(0.55))
                        .child(EditorToolbar::new(&self.state)),
                )
            })
            .child(viewport)
    }
}

/// Consistent form field label + optional required asterisk + helper/error text.
#[derive(IntoElement)]
pub struct NcField {
    tokens: UiTokens,
    label: SharedString,
    required: bool,
    description: Option<SharedString>,
    error: Option<SharedString>,
    control: Option<AnyElement>,
}

impl NcField {
    pub fn new(label: impl Into<SharedString>, tokens: &UiTokens) -> Self {
        Self {
            tokens: *tokens,
            label: label.into(),
            required: false,
            description: None,
            error: None,
            control: None,
        }
    }

    pub fn required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }

    pub fn description(mut self, desc: impl Into<SharedString>) -> Self {
        self.description = Some(desc.into());
        self
    }

    pub fn error(mut self, err: impl Into<SharedString>) -> Self {
        self.error = Some(err.into());
        self
    }

    pub fn control(mut self, control: impl IntoElement) -> Self {
        self.control = Some(control.into_any_element());
        self
    }
}

impl RenderOnce for NcField {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.foreground)
                            .child(self.label),
                    )
                    .when(self.required, |this| {
                        this.child(
                            div()
                                .text_size(px(12.0))
                                .text_color(t.destructive)
                                .child("*"),
                        )
                    }),
            )
            .when_some(self.control, |this, ctrl| this.child(ctrl))
            .when_some(self.error, |this, err| {
                this.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(t.destructive)
                        .child(err),
                )
            })
            .when_some(self.description, |this, desc| {
                this.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(t.muted_foreground)
                        .child(desc),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{NOTE_PARAGRAPH_GAP_PX, live_preview_text_style};
    use crate::tokens::UiTokens;
    use super::gpui::{StyleRefinement, Styled as _, px};

    #[test]
    fn first_block_top_margin_follows_electron_margins() {
        use super::{BlockKind, first_block_top_margin_px};
        assert_eq!(first_block_top_margin_px(Some(BlockKind::Heading { level: 1 })), 7.8);
        assert_eq!(first_block_top_margin_px(Some(BlockKind::Heading { level: 2 })), 8.8);
        assert_eq!(first_block_top_margin_px(Some(BlockKind::Heading { level: 3 })), 8.8);
        assert_eq!(first_block_top_margin_px(Some(BlockKind::Heading { level: 4 })), 0.0);
        assert_eq!(first_block_top_margin_px(Some(BlockKind::Paragraph)), 8.8);
        assert_eq!(first_block_top_margin_px(Some(BlockKind::List { ordered: false })), 8.8);
        assert_eq!(first_block_top_margin_px(Some(BlockKind::Blockquote)), 9.2);
        assert_eq!(first_block_top_margin_px(Some(BlockKind::CodeBlock)), 0.0);
        assert_eq!(first_block_top_margin_px(None), 0.0);
    }

    #[test]
    fn quote_spacing_only_refines_editable_notes() {
        let tokens = UiTokens::dark_midnight();
        let theme = gpui_kit::base::Theme::default();
        let editable = live_preview_text_style(&tokens, &theme, false, 13.0);
        let readonly = live_preview_text_style(&tokens, &theme, true, 13.0);
        let expected = StyleRefinement::default()
            .pl(px(13.6))
            .mt(px(2.))
            .mb(px(3.2));
        assert_eq!(editable.blockquote_style(), &expected);
        assert_eq!(readonly.blockquote_style(), &StyleRefinement::default());
        assert_eq!(editable.paragraph_gap(), readonly.paragraph_gap());
        assert_eq!(editable.code_block(), readonly.code_block());
    }

    #[test]
    fn paragraph_gap_is_electron_px_at_any_rem_base() {
        let tokens = UiTokens::dark_midnight();
        let theme = gpui_kit::base::Theme::default();
        for rem_px in [12.0, 13.0, 16.0] {
            let style = live_preview_text_style(&tokens, &theme, false, rem_px);
            let gap = f32::from(style.paragraph_gap().to_pixels(px(rem_px)));
            assert!((gap - NOTE_PARAGRAPH_GAP_PX).abs() < 0.001, "{gap} at rem {rem_px}");
        }
    }
}
