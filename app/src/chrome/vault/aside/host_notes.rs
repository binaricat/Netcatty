//! View state is separate from the registered textarea, so hiding a draft never clears it.
use super::*;
use crate::chrome::vault::notes::trim_note_field;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::text::{TextView, TextViewStyle};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Surface {
    Host,
    Group,
    Serial,
}

#[derive(IntoElement)]
pub(super) struct HostNotes {
    pub owner: WindowId,
    pub ui: UiTokens,
    pub surface: Surface,
    pub visible: bool,
    pub preview: bool,
}

impl RenderOnce for HostNotes {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            owner,
            ui,
            surface,
            visible,
            preview,
        } = self;
        let m = netcatty_ui::i18n::Messages::current(cx);
        if surface == Surface::Serial {
            return div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(
                            Icon::new(IconName::FileText)
                                .size(px(14.))
                                .text_color(ui.muted_foreground),
                        )
                        .child(m.text("hostDetails.notes.label")),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(ui.muted_foreground)
                        .child(m.text("hostDetails.notes.help")),
                )
                .child(editor(owner, KEY_SERIAL_NOTES, preview, ui, w, cx))
                .into_any_element();
        }
        let card = NcSectionCard::new(m.text("hostDetails.notes.label"), &ui)
            .help_text(m.text("hostDetails.notes.help"))
            .icon(IconName::FileText);
        if surface == Surface::Group {
            return card
                .child(editor(owner, KEY_GROUP_NOTES, preview, ui, w, cx))
                .into_any_element();
        }
        let focus = w
            .use_keyed_state("host-notes-focus", cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        let title = m.text(if visible {
            "hostDetails.notes.toggle.hide"
        } else {
            "hostDetails.notes.toggle.show"
        });
        let toggle = NcSwitch::new("host-notes-toggle", visible, &ui)
            .labelled_focus(focus, title)
            .on_change(move |show, _, cx| {
                HostAsideInteractiveState::update(owner, cx, |s| {
                    s.notes_visible = show;
                    s.notes_preview = false;
                })
            });
        card.header_action(toggle)
            .when(visible, |card| {
                card.child(editor(owner, KEY_HOST_NOTES, preview, ui, w, cx))
            })
            .into_any_element()
    }
}

fn editor(
    owner: WindowId,
    key: &'static str,
    preview: bool,
    ui: UiTokens,
    w: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let m = netcatty_ui::i18n::Messages::current(cx);
    let tabs = NcSegmentedControl::new(
        "host-notes-tabs",
        vec![
            NcSegmentItem::new("edit", m.text("hostDetails.notes.tab.edit")),
            NcSegmentItem::new("preview", m.text("hostDetails.notes.tab.preview")),
        ],
        if preview { "preview" } else { "edit" },
        &ui,
    )
    .compact_tabs_layout(4.)
    .track(ui.muted)
    .on_select(move |tab, _, cx| {
        HostAsideInteractiveState::update(owner, cx, |s| {
            s.notes_preview = tab.as_ref() == "preview"
        })
    });
    let card = div().w_full().flex().flex_col().gap(px(8.)).child(tabs);
    if !preview {
        let input = UiInputRegistry::ensure_textarea(
            key,
            "",
            m.text("hostDetails.notes.placeholder"),
            w,
            cx,
        );
        // Five 20px text lines plus 8px vertical padding and a 1px border
        // on each side fit the same 120px box as the preview.
        return card.child(
            netcatty_ui::controls::tab_panel("host-notes-editor")
                .debug_selector(|| "host-notes-editor".into())
                .h(px(120.))
                .flex_shrink_0()
                .rounded(px(RADIUS_MD))
                .border_1()
                .border_color(ui.input)
                .bg(ui.background)
                .px(px(12.))
                .py(px(8.))
                .child(
                    Textarea::new(&input)
                        .appearance(false)
                        .bordered(false)
                        .aria_label(m.text("hostDetails.notes.label"))
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .text_color(ui.foreground)
                        .h(px(102.)),
                ),
        );
    }
    let text = UiInputRegistry::value(owner, key, cx);
    let text = trim_note_field(&text);
    let area = netcatty_ui::controls::tab_panel("host-notes-preview")
        .debug_selector(|| "host-notes-preview".into())
        .h(px(120.))
        .flex_shrink_0()
        .overflow_y_scroll()
        .rounded(px(RADIUS_MD))
        .border_1()
        .border_color(ui.border.alpha(0.6))
        .bg(ui.muted.alpha(0.2))
        .p(px(12.))
        .text_size(px(14.))
        .line_height(px(20.));
    if text.is_empty() {
        card.child(
            area.text_color(ui.muted_foreground).child(
                div()
                    .debug_selector(|| "host-notes-preview-empty".into())
                    .child(m.text("hostDetails.notes.preview.empty")),
            ),
        )
    } else {
        let mut style = TextViewStyle::default();
        style.is_dark = ui.is_dark;
        card.child(
            area.text_color(ui.foreground.alpha(0.9)).child(
                div()
                    .debug_selector(|| "host-notes-preview-content".into())
                    .child(
                        TextView::markdown("host-notes-markdown", text.to_owned())
                            .style(style)
                            .selectable(true)
                            // Keep imported notes inert, just like the vault's host hover preview.
                            .image_source(|_| ImageSource::Custom(std::sync::Arc::new(|_, _| None)))
                            .link(|_, _| None),
                    ),
            ),
        )
    }
}
