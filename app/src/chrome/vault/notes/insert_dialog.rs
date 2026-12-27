use super::*;

const INPUT_PREFIX: &str = "vault.notes.insert.";
const URL_KEY: &str = "vault.notes.insert.url";
const TITLE_KEY: &str = "vault.notes.insert.title";
const WIDTH_KEY: &str = "vault.notes.insert.width";
const HEIGHT_KEY: &str = "vault.notes.insert.height";
const TEXT_KEY: &str = "vault.notes.insert.text";
// The editor's versioned inline Markdown clipboard format preserves marks,
// images and undo history. No system clipboard access is needed.
pub(super) const INLINE_MARKDOWN: &str = "gpui-kit/block-editor/inline-markdown/v1";

#[derive(Clone, Debug)]
pub struct InsertDialog {
    caret: Option<Bounds<Pixels>>,
    body_key: String,
    action: MarkdownAction,
    selection: CapturedRange,
    existing: Option<BlockSelection>,
    selected: bool,
    dimensions: [String; 2],
    url: String,
    title: String,
    text: String,
}

impl InsertDialog {
    pub(super) fn new(
        body_key: &str,
        action: MarkdownAction,
        editor: &Entity<BlockEditorState>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Self> {
        let caret = editor.update(cx, |ed, cx| {
            let selection = ed.selected_text_range(false, window, cx)?;
            let mut range = selection.range;
            if action == MarkdownAction::Link && ed.selection().is_collapsed() {
                // Lexical anchors a collapsed selection at the beginning of
                // its formatted text node. A selection uses its full bounds.
                if let Some(start) = run_start_utf16(ed) {
                    range = start..start;
                }
            }
            ed.bounds_for_range(range, Bounds::default(), window, cx)
        });
        let state = editor.read(cx);
        let selected = !state.selection().is_collapsed();
        let mut text = format_toolbar::selected_text(state).replace(['\r', '\n'], " ");
        let mut existing = None;
        let mut url = String::new();
        let mut title = String::new();
        if action == MarkdownAction::Link && !selected {
            if let Some(href) = state.link_at_caret() {
                let block = state.model().caret()?.block;
                let (range, current_title) = link_at_selection(state, &href)?;
                text = state
                    .model()
                    .document()
                    .block(block)?
                    .text()?
                    .get(range.clone())?
                    .to_owned();
                url = href.to_string();
                title = current_title;
                existing = Some(BlockSelection::Text {
                    anchor: BlockPosition::new(block, range.start),
                    head: BlockPosition::new(block, range.end),
                });
            }
        }
        let dialog = Self {
            caret,
            body_key: body_key.into(),
            action,
            selection: state.capture_selection().ok()?,
            existing,
            selected,
            dimensions: Default::default(),
            url,
            title,
            text,
        };
        UiInputRegistry::remove_prefix(window.window_handle().window_id(), INPUT_PREFIX, cx);
        window.on_next_frame(|window, cx| UiInputRegistry::focus(URL_KEY, window, cx));
        Some(dialog)
    }

    pub(super) fn edit_image(
        body_key: &str,
        editor: &Entity<BlockEditorState>,
        target: BlockSelection,
        image: &gpui_kit::base::text::editor_host::ImageNode,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Self> {
        let mut dialog = Self::new(body_key, MarkdownAction::Image, editor, window, cx)?;
        dialog.existing = Some(target);
        dialog.url = image.url.to_string();
        dialog.text = image.alt.as_deref().unwrap_or_default().to_owned();
        dialog.title = image.title.as_deref().unwrap_or_default().to_owned();
        dialog.dimensions = [image.width, image.height].map(|length| match length {
            Some(DefiniteLength::Absolute(AbsoluteLength::Pixels(n))) => f32::from(n).to_string(),
            _ => String::new(),
        });
        Some(dialog)
    }

    fn submit(&self, send: &NotesActionCallback, window: &mut Window, cx: &mut App) {
        let owner = window.window_handle().window_id();
        let url = UiInputRegistry::value(owner, URL_KEY, cx);
        let url = url.trim();
        if url.is_empty() || url.chars().any(char::is_control) {
            UiInputRegistry::focus(URL_KEY, window, cx);
            return;
        }
        let label = UiInputRegistry::value(owner, TEXT_KEY, cx);
        let title = UiInputRegistry::value(owner, TITLE_KEY, cx);
        let image = self.action == MarkdownAction::Image;
        let mut dimensions = [None, None];
        if image {
            for (slot, key) in dimensions.iter_mut().zip([WIDTH_KEY, HEIGHT_KEY]) {
                let raw = UiInputRegistry::value(owner, key, cx);
                if raw.trim().is_empty() {
                    continue;
                }
                let Ok(n) = raw.trim().parse::<u32>() else {
                    UiInputRegistry::focus(key, window, cx);
                    return;
                };
                *slot = (n > 0).then_some(n);
            }
        }
        let title = title.trim();
        let label = if image { label.as_str() } else { label.trim() };
        let editor = get_block_editor_entity(owner, &self.body_key, cx);
        send(NotesAction::ClosePopovers, window, cx);
        let Some(editor) = editor else { return };
        if !editor.read(cx).is_capture_current(&self.selection) {
            return;
        }
        editor.update(cx, |editor, cx| {
            if let Some(range) = &self.existing {
                if editor.set_selection(range.clone(), cx).is_err() {
                    return;
                }
            }
            if !image && (self.selected || (self.existing.is_some() && label == self.text)) {
                use netcatty_ui::markdown_editor::{EditorCommand, MarkChange};
                let mark = MarkChange::new().with_link(
                    url.to_owned(),
                    (!title.is_empty()).then(|| title.to_owned().into()),
                );
                let _ = editor.run(EditorCommand::ApplyMark(mark), cx);
                return;
            }
            let md = markdown(image, label, url, title, dimensions);
            editor.paste(
                ClipboardItem::new_string_with_metadata(md, INLINE_MARKDOWN.to_owned()),
                false,
                cx,
            );
        });
        window.focus(&editor.focus_handle(cx), cx);
    }

    pub(super) fn render(
        &self,
        ui: UiTokens,
        labels: netcatty_ui::i18n::Messages,
        send: NotesActionCallback,
    ) -> impl IntoElement {
        let submit = {
            let dialog = self.clone();
            let send = send.clone();
            std::rc::Rc::new(move |_: String, w: &mut Window, cx: &mut App| {
                dialog.submit(&send, w, cx)
            })
        };
        let save = submit.clone();
        let image = self.action == MarkdownAction::Image;
        let field = |key: &'static str, title: &'static str, initial: String| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(5.))
                .child(
                    div()
                        .text_color(ui.muted_foreground)
                        .text_size(px(11.5))
                        .line_height(px(17.))
                        .child(title),
                )
                .child(
                    VaultLiveInput::new(key, initial, "", &ui)
                        .size(NcInputSize::Compact)
                        .on_submit(submit.clone()),
                )
        };
        let fields = div()
            .id("note-insert-fields")
            .flex()
            .flex_col()
            .gap(px(11.5))
            .p(px(if image { 18. } else { 4. }))
            .when(image, |el| {
                el.child(
                    div()
                        .text_size(px(15.))
                        .line_height(px(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(labels.text("notes.insert.imageHeading")),
                )
            })
            .child(field(
                URL_KEY,
                if image {
                    labels.text("notes.insert.imageUrl")
                } else {
                    "URL"
                },
                self.url.clone(),
            ))
            .when(image || !self.selected, |el| {
                el.child(field(
                    TEXT_KEY,
                    labels.text(if image {
                        "notes.insert.imageAlt"
                    } else {
                        "notes.insert.linkText"
                    }),
                    self.text.clone(),
                ))
            })
            .child(field(
                TITLE_KEY,
                labels.text(if image {
                    "notes.insert.title"
                } else {
                    "notes.insert.linkTitle"
                }),
                self.title.clone(),
            ))
            .when(image, |el| {
                el.child(
                    div()
                        .flex()
                        .gap(px(11.))
                        .child(field(
                            WIDTH_KEY,
                            labels.text("notes.insert.width"),
                            self.dimensions[0].clone(),
                        ))
                        .child(field(
                            HEIGHT_KEY,
                            labels.text("notes.insert.height"),
                            self.dimensions[1].clone(),
                        )),
                )
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .mt(px(5.))
                    .border_t_1()
                    .border_color(ui.border)
                    .pt(px(12.))
                    .child(
                        NcButton::new("note-insert-save", &ui)
                            .variant(NcButtonVariant::Default)
                            .size(NcButtonSize::Compact)
                            .label(labels.text("common.save"))
                            .on_click(move |_, w, cx| save(String::new(), w, cx)),
                    )
                    .child(
                        NcButton::new("note-insert-cancel", &ui)
                            .variant(NcButtonVariant::Outline)
                            .size(NcButtonSize::Compact)
                            .label(labels.text("common.cancel"))
                            .on_click(move |_, w, cx| send(NotesAction::ClosePopovers, w, cx)),
                    ),
            );
        div().absolute().top_0().left_0().child(
            deferred(DialogPanel {
                image,
                caret: self.caret,
                ui,
                fields: fields.into_any_element(),
            })
            .with_priority(Z_POPOVER + 2),
        )
    }
}

#[derive(IntoElement)]
struct DialogPanel {
    image: bool,
    caret: Option<Bounds<Pixels>>,
    ui: UiTokens,
    fields: AnyElement,
}

impl RenderOnce for DialogPanel {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let viewport = window.viewport_size();
        let width =
            px(if self.image { 383. } else { 318. }).min((viewport.width - px(16.)).max(px(1.)));
        let height =
            px(if self.image { 380. } else { 260. }).min((viewport.height - px(16.)).max(px(1.)));
        let center = point(viewport.width / 2., viewport.height / 2.);
        let position = if self.image {
            center - point(px(0.), height / 2.)
        } else if let Some(caret) = self.caret {
            let below = caret.bottom() + px(10.);
            let y = if below + height + px(8.) > viewport.height && caret.top() > height + px(18.) {
                caret.top() - height - px(10.)
            } else {
                below
            };
            point(caret.center().x, y)
        } else {
            center - point(px(0.), height / 2.)
        };
        let panel = div()
            .id("note-insert-dialog")
            .debug_selector(|| "note-insert-dialog".into())
            .occlude()
            .w(width)
            .max_h(height)
            .overflow_y_scroll()
            .rounded(px(if self.image { 12. } else { 6. }))
            .border_1()
            .border_color(self.ui.border)
            .shadow(if self.image {
                self.ui.dialog_shadow()
            } else {
                self.ui.shadow_md()
            })
            .bg(if self.image {
                self.ui.popover
            } else {
                self.ui.background
            })
            .text_color(self.ui.foreground)
            .child(self.fields);
        div()
            .when(self.image, |el| {
                el.child(
                    anchored().position(point(px(0.), px(0.))).child(
                        div()
                            .w(viewport.width)
                            .h(viewport.height)
                            .bg(self.ui.background.alpha(0.52)),
                    ),
                )
            })
            .child(
                anchored()
                    .anchor(Anchor::TopCenter)
                    .position(position)
                    .snap_to_window_with_margin(px(8.))
                    .child(panel),
            )
    }
}

fn escape_attr(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace(['\n', '\r'], " ")
}

pub(super) fn markdown(
    image: bool,
    label: &str,
    url: &str,
    title: &str,
    [width, height]: [Option<u32>; 2],
) -> String {
    if image && (width.is_some() || height.is_some()) {
        // MDXEditor exports an HTML element only for explicitly sized images.
        let mut tag = String::from("<img");
        for (key, value) in [("height", height), ("width", width)] {
            if let Some(n) = value {
                tag.push_str(&format!(" {key}=\"{n}\""));
            }
        }
        for (key, value) in [("alt", label), ("title", title), ("src", url)] {
            if !value.is_empty() {
                tag.push_str(&format!(" {key}=\"{}\"", escape_attr(value)));
            }
        }
        return tag + " />";
    }
    let label = if !image && label.trim().is_empty() {
        if title.is_empty() { url } else { title }
    } else {
        label
    };
    let mut text = String::new();
    for c in label.chars() {
        if c.is_ascii_punctuation() {
            text.push('\\');
        }
        text.push(if c.is_control() { ' ' } else { c });
    }
    let prefix = if image { "!" } else { "" };
    let url = url
        .replace('\\', "%5C")
        .replace('<', "%3C")
        .replace('>', "%3E")
        .replace(' ', "%20");
    let title = if title.is_empty() {
        String::new()
    } else {
        let value = title
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace(['\r', '\n'], " ");
        format!(" \"{value}\"")
    };
    format!("{prefix}[{text}](<{url}>{title})")
}

// The editor exposes a link URL at the caret, but its title is in the Markdown marks.
fn run_start_utf16(state: &BlockEditorState) -> Option<usize> {
    let model = state.model();
    let caret = model.caret()?;
    let text = model.document().block(caret.block)?.text()?;
    let (run, _) = model.caret_runs()?.find(|(r, _)| {
        r.contains(&caret.offset) || (caret.offset == text.len() && r.end == caret.offset)
    })?;
    Some(text.get(..run.start)?.encode_utf16().count())
}

fn link_at_selection(
    state: &BlockEditorState,
    url: &str,
) -> Option<(std::ops::Range<usize>, String)> {
    let model = state.model();
    let caret = model.caret()?;
    let mut runs: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for (span, mark) in model.caret_runs()? {
        let Some(link) = mark.link.as_ref().filter(|l| l.url.as_ref() == url) else {
            continue;
        };
        let title = link
            .title
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default();
        if let Some((prev, old)) = runs.last_mut() {
            if prev.end == span.start && *old == title {
                prev.end = span.end;
                continue;
            }
        }
        runs.push((span, title));
    }
    runs.into_iter()
        .rev()
        .find(|(r, _)| r.start <= caret.offset && caret.offset <= r.end)
}
