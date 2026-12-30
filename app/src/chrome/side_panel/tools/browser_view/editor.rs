use super::*;
use crate::chrome::side_panel::state::BookmarkIconChoice;

fn address_hint(raw: &str) -> Option<String> {
    let url = url::Url::parse(raw.trim()).ok()?;
    Some(url[url::Position::BeforeHost..url::Position::AfterPort].to_owned())
}

fn submit(dispatch: &SidePanelDispatcher, w: &mut Window, cx: &mut App) {
    let owner = w.window_handle().window_id();
    let title = UiInputRegistry::value(owner, BROWSER_BM_TITLE_KEY, cx);
    let url = UiInputRegistry::value(owner, BROWSER_BM_URL_KEY, cx);
    if title.trim().is_empty() {
        UiInputRegistry::focus(BROWSER_BM_TITLE_KEY, w, cx);
    } else if address_hint(&url).is_none() {
        UiInputRegistry::focus(BROWSER_BM_URL_KEY, w, cx);
    } else {
        dispatch(
            SidePanelAction::BrowserAddBookmark {
                title: title.trim().into(),
                url: url.trim().into(),
            },
            w,
            cx,
        );
    }
}

pub(super) fn render(
    tokens: &NetcattyTokens,
    state: &HostBrowserPanelState,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let messages = crate::chrome::i18n::Messages::current(cx);
    let muted = tokens.muted_foreground;
    let border = tokens.border;
    let ui = to_ui_tokens(tokens);
    let title_input = UiInputRegistry::ensure(
        BROWSER_BM_TITLE_KEY,
        "",
        messages.text("terminal.browser.bookmarkTitlePlaceholder"),
        window,
        cx,
    );
    let url_input =
        UiInputRegistry::ensure(BROWSER_BM_URL_KEY, "", "https://example.com", window, cx);
    let draft = &state.bookmark_icon;
    let disabled = draft.busy || (draft.mode == BookmarkIconChoice::Image && draft.image.is_none());
    let owner = window.window_handle().window_id();
    let title = UiInputRegistry::value(owner, BROWSER_BM_TITLE_KEY, cx);
    let title = title.trim();
    let display = if title.is_empty() {
        messages.text("terminal.browser.untitledBookmark")
    } else {
        title
    }
    .to_owned();
    let host =
        address_hint(&UiInputRegistry::value(owner, BROWSER_BM_URL_KEY, cx)).unwrap_or_else(|| {
            messages
                .text("terminal.browser.bookmarkPreviewHint")
                .to_owned()
        });
    let mut glyph = UiInputRegistry::value(owner, BROWSER_BM_GLYPH_KEY, cx);
    if glyph.is_empty() {
        glyph.extend(title.chars().take(1));
    }
    let (image, glyph, color) = match draft.mode {
        BookmarkIconChoice::Website => (
            draft.site_icon_data_url.as_deref(),
            draft.site_icon_glyph.as_deref(),
            draft.site_icon_color.as_deref(),
        ),
        BookmarkIconChoice::Text => (None, Some(glyph.as_str()), Some(draft.color.as_str())),
        BookmarkIconChoice::Image => (draft.image.as_deref(), None, None),
    };
    let preview = div()
        .id("hb-preview")
        .debug_selector(|| "hb-preview".into())
        .flex()
        .flex_shrink_0()
        .min_w_0()
        .items_center()
        .gap(px(12.))
        .pb(px(16.))
        .border_b_1()
        .border_color(border.alpha(0.4))
        .child(bookmark_icons::bookmark_icon_preview(
            image, glyph, color, tokens,
        ))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .truncate()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(display),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(muted)
                        .child(host),
                ),
        );
    let label = |text: &'static str| {
        div()
            .text_size(px(12.))
            .line_height(px(16.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(muted)
            .child(text)
    };
    let field =
        |id: &'static str, text: &'static str, key: &'static str, input: &Entity<InputState>| {
            let input = input.clone();

            div()
                .id(id)
                .debug_selector(move || id.into())
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap(px(3.))
                .child(
                    label(text)
                        .mt(px(5.))
                        .id(key)
                        .on_click(move |_, w, cx| UiInputRegistry::focus(key, w, cx)),
                )
                .child(
                    NcInput::new(&input, &ui)
                        .size(NcInputSize::HostField)
                        .aria_label(text)
                        .height(px(36.))
                        .font_size(px(14.))
                        .padding_x(px(12.)),
                )
        };
    let focus = window
        .use_keyed_state("hb-scope-focus", cx, |_, cx| {
            cx.focus_handle().tab_stop(true)
        })
        .read(cx)
        .clone();
    let current = state.bookmark_shared;
    let ring = tokens.primary;
    let hover = tokens.muted.alpha(0.3);
    let scope = div()
        .id("hb-scope")
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap(px(10.))
        .child(label(messages.text("terminal.browser.scope")))
        .children([false, true].into_iter().map(|shared| {
            let (id, text, hint, icon) = if shared {
                (
                    "hb-scope-all",
                    "terminal.browser.allScope",
                    "terminal.browser.allScopeHint",
                    IconName::Globe,
                )
            } else {
                (
                    "hb-scope-host",
                    "terminal.browser.hostScope",
                    "terminal.browser.hostScopeHint",
                    IconName::Monitor,
                )
            };
            let selected = current == shared;
            let action = dispatch.clone();
            let keyboard = dispatch.clone();
            let click_focus = focus.clone();
            div()
                .id(id)
                .debug_selector(move || id.into())
                .role(Role::RadioButton)
                .aria_label(messages.text(text))
                .aria_selected(selected)
                .when(selected, |e| e.track_focus(&focus))
                .focus_visible(move |s| s.border_color(ring))
                .on_key_down(move |event, w, cx| {
                    let target = match event.keystroke.key.as_str() {
                        "up" | "down" | "left" | "right" => !shared,
                        "space" => shared,
                        _ => return,
                    };
                    w.prevent_default();
                    cx.stop_propagation();
                    keyboard(SidePanelAction::BrowserSetBookmarkScope(target), w, cx);
                })
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(12.))
                .px(px(12.))
                .py(px(10.))
                .rounded(px(8.))
                .border_1()
                .border_color(if selected {
                    ring.alpha(0.35)
                } else {
                    border.alpha(0.5)
                })
                .when(selected, |e| e.bg(ring.alpha(0.05)))
                .when(!selected, |e| e.hover(move |s| s.bg(hover)))
                .cursor_pointer()
                .on_click(move |_, w, cx| {
                    click_focus.focus(w, cx);
                    action(SidePanelAction::BrowserSetBookmarkScope(shared), w, cx)
                })
                .child(Icon::new(icon).size(px(15.)).text_color(if selected {
                    ring
                } else {
                    muted
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(messages.text(text)),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .line_height(px(17.875))
                                .text_color(muted)
                                .child(messages.text(hint)),
                        ),
                )
                .child(
                    div()
                        .size(px(16.))
                        .flex_shrink_0()
                        .rounded_full()
                        .border_1()
                        .border_color(if selected { ring } else { muted.alpha(0.4) })
                        .when(selected, |e| {
                            e.bg(ring).flex().items_center().justify_center().child(
                                Icon::new(IconName::Check)
                                    .size(px(10.))
                                    .text_color(tokens.primary_foreground),
                            )
                        }),
                )
        }));
    let save = dispatch.clone();
    let body = div()
        .id("hb-editor-body")
        .capture_key_down(move |event, w, cx| {
            if event.keystroke.key != "enter" {
                return;
            }
            let editing = [
                BROWSER_BM_TITLE_KEY,
                BROWSER_BM_URL_KEY,
                BROWSER_BM_GLYPH_KEY,
            ]
            .iter()
            .any(|key| {
                UiInputRegistry::input(w.window_handle().window_id(), key, cx).is_some_and(
                    |input| {
                        let state = input.read(cx);
                        state.focus_handle(cx).is_focused(w) && !state.is_composing()
                    },
                )
            });
            if editing {
                w.prevent_default();
                cx.stop_propagation();
                if !disabled {
                    submit(&save, w, cx);
                }
            }
        })
        .debug_selector(|| "hb-editor-body".into())
        .min_h_0()
        .flex_1()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .p(px(16.))
        .gap(px(16.))
        .child(preview)
        .child(field(
            "hb-title",
            messages.text("terminal.browser.bookmarkTitle"),
            BROWSER_BM_TITLE_KEY,
            &title_input,
        ))
        .child(field(
            "hb-url",
            messages.text("terminal.browser.websiteAddress"),
            BROWSER_BM_URL_KEY,
            &url_input,
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .child(bookmark_icon_controls(
                    draft,
                    tokens,
                    dispatch.clone(),
                    window,
                    cx,
                )),
        )
        .child(scope);
    let cancel = dispatch.clone();
    let footer = div()
        .flex_shrink_0()
        .border_t_1()
        .border_color(border.alpha(0.6))
        .px(px(16.))
        .py(px(12.))
        .flex()
        .items_center()
        .justify_end()
        .gap(px(8.))
        .child(
            NcButton::new("hb-bm-cancel", &ui)
                .variant(NcButtonVariant::Ghost)
                .size(NcButtonSize::Sm)
                .label(messages.text("common.cancel"))
                .on_click(move |_, w, cx| cancel(SidePanelAction::BrowserCancelBookmark, w, cx)),
        )
        .child(
            NcButton::new("hb-bm-save", &ui)
                .disabled(disabled)
                .variant(NcButtonVariant::Default)
                .size(NcButtonSize::Sm)
                .min_width(px(96.))
                .label(messages.text(if state.editing_bookmark.is_some() {
                    "common.save"
                } else {
                    "terminal.browser.addBookmark"
                }))
                .on_click(move |_, w, cx| submit(&dispatch, w, cx)),
        );
    div()
        .min_h_0()
        .flex_1()
        .flex()
        .flex_col()
        .child(body)
        .child(footer)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn bookmark_preview_only_exposes_host_and_non_default_port() {
        assert_eq!(
            address_hint("https://user:pass@[::1]:8443/doc?a=b#x").as_deref(),
            Some("[::1]:8443")
        );
        assert_eq!(
            address_hint("https://EXAMPLE.org:443/").as_deref(),
            Some("example.org")
        );
        assert_eq!(address_hint("https://"), None);
    }
}
