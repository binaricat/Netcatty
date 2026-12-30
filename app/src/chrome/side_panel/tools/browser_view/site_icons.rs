use super::*;
use crate::chrome::side_panel::state::{BookmarkIconChoice, BrowserTabItem};
use netcatty_ui::prelude::{NcContextMenu, NcContextMenuEntry, NcDialog};

pub(super) fn tab_icon(
    tab: &BrowserTabItem,
    state: &HostBrowserPanelState,
    tokens: &NetcattyTokens,
) -> AnyElement {
    if tab.loading {
        let id = format!("hb-tab-loading-{}", tab.id);
        return div()
            .debug_selector(move || id)
            .size(px(14.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(netcatty_ui::controls::NcSpinner::new().size(13.))
            .into_any_element();
    }
    let icon = state.site_icon(&tab.url);
    let body = if let Some(image) = icon
        .and_then(|v| v.data_url.as_deref())
        .and_then(browser_bookmark_image)
    {
        netcatty_ui::preview::image_preview(image)
            .size_full()
            .rounded(px(2.8))
            .object_fit(ObjectFit::Contain)
            .into_any_element()
    } else if let Some(glyph) = icon.filter(|v| !v.glyph.is_empty()) {
        div()
            .min_w_0()
            .truncate()
            .text_size(px(12.))
            .when_some(
                crate::chrome::vault::host_icon::parse_hex_color(&glyph.color),
                |el, color| el.text_color(rgb(color)),
            )
            .child(glyph.glyph.clone())
            .into_any_element()
    } else {
        Icon::new(IconName::Globe)
            .size(px(14.))
            .text_color(tokens.muted_foreground)
            .into_any_element()
    };
    let id = format!("hb-tab-icon-{}", tab.id);
    div()
        .debug_selector(move || id)
        .size(px(14.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .child(body)
        .into_any_element()
}

pub(super) fn menu(
    state: &HostBrowserPanelState,
    tokens: &NetcattyTokens,
    dispatch: SidePanelDispatcher,
    messages: Messages,
) -> Option<AnyElement> {
    let (tab_id, at) = state.site_icon_menu.as_ref()?;
    let tab = state.tabs.iter().find(|tab| tab.id == *tab_id)?;
    let entries = [
        (
            "hb-site-edit",
            "terminal.browser.changeIcon",
            SidePanelAction::BrowserEditSiteIcon(tab_id.clone()),
        ),
        (
            "hb-site-reset",
            "terminal.browser.resetIcon",
            SidePanelAction::BrowserResetSiteIcon(tab_id.clone()),
        ),
    ]
    .into_iter()
    .map(|(id, key, action)| {
        let click = dispatch.clone();
        NcContextMenuEntry::item(id, messages.text(key))
            .disabled(tab.url.is_empty())
            .on_click(move |_, w, cx| click(action.clone(), w, cx))
    })
    .collect();
    Some(
        NcContextMenu::new("hb-site-menu", entries, &to_ui_tokens(tokens))
            .standard_rows(16.)
            .min_w(134.)
            .position(f32::from(at.x), f32::from(at.y))
            .on_close(move |w, cx| dispatch(SidePanelAction::BrowserSiteMenu(None), w, cx))
            .into_any_element(),
    )
}

pub(super) fn editor(
    state: &HostBrowserPanelState,
    tokens: &NetcattyTokens,
    dispatch: SidePanelDispatcher,
    w: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    use bookmark_icons::Editor::Site;
    let edit = state.site_icon_editor.as_ref()?;
    let draft = &edit.draft;
    let ui = to_ui_tokens(tokens);
    let messages = Messages::current(cx);
    // A navigation inside the same origin still edits the same site icon.
    let origin = netcatty_domain::browser_bookmarks::icons::origin;
    let target = origin(&edit.url);
    let tab = state
        .tabs
        .iter()
        .find(|t| t.id == edit.tab_id && target.is_some() && origin(&t.url) == target);
    let title = tab
        .map(|t| t.title.as_str())
        .filter(|t| !t.is_empty())
        .unwrap_or(&edit.url);
    let glyph = UiInputRegistry::value(w.window_handle().window_id(), BROWSER_SITE_GLYPH_KEY, cx);
    let (image, text) = match draft.mode {
        BookmarkIconChoice::Image => (draft.image.as_deref(), None),
        BookmarkIconChoice::Text => (None, Some(glyph.as_str())),
        BookmarkIconChoice::Website => (None, None),
    };
    let disabled = edit.saving
        || draft.busy
        || tab.is_none()
        || (image.is_none()
            && text
                .unwrap_or_default()
                .trim_matches(netcatty_domain::collation::js_whitespace)
                .is_empty());
    let preview = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .min_w_0()
        .child(bookmark_icons::preview(
            Site,
            image,
            text,
            Some(&draft.color),
            tokens,
        ))
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(14.))
                .line_height(px(20.))
                .child(title.to_owned()),
        );
    let save = dispatch.clone();
    let cancel = dispatch.clone();
    let enter = dispatch.clone();
    let controls = bookmark_icons::icon_controls(Site, draft, tokens, dispatch.clone(), w, cx);
    Some(
        NcDialog::new(
            "hb-site-dialog",
            messages.text("terminal.browser.changeIcon"),
            &ui,
        )
        .shadcn_layout()
        .backdrop_alpha(0.)
        .width(384.)
        .title_line_height(24.75)
        .content_gap(16.)
        .on_dismiss(move |w, cx| dispatch(SidePanelAction::BrowserCancelSiteIcon, w, cx))
        .child(preview)
        .child(
            div()
                .id("hb-site-controls")
                .capture_key_down(move |ev, w, cx| {
                    if ev.keystroke.key == "enter"
                        && UiInputRegistry::input(
                            w.window_handle().window_id(),
                            BROWSER_SITE_GLYPH_KEY,
                            cx,
                        )
                        .is_some_and(|input| {
                            let s = input.read(cx);
                            s.focus_handle(cx).is_focused(w) && !s.is_composing()
                        })
                    {
                        w.prevent_default();
                        cx.stop_propagation();
                        if !disabled && !ev.is_held {
                            enter(SidePanelAction::BrowserSaveSiteIcon, w, cx);
                        }
                    }
                })
                .child(controls),
        )
        .footer(
            div()
                .flex()
                .w_full()
                .justify_end()
                .gap(px(8.))
                .border_t_1()
                .border_color(tokens.border.alpha(0.5))
                .pt(px(12.))
                .child(
                    NcButton::new("hb-site-cancel", &ui)
                        .variant(NcButtonVariant::Ghost)
                        .size(NcButtonSize::Sm)
                        .label(messages.text("common.cancel"))
                        .on_click(move |_, w, cx| {
                            cancel(SidePanelAction::BrowserCancelSiteIcon, w, cx)
                        }),
                )
                .child(
                    NcButton::new("hb-site-save", &ui)
                        .size(NcButtonSize::Sm)
                        .label(messages.text("common.save"))
                        .disabled(disabled)
                        .on_click(move |_, w, cx| {
                            save(SidePanelAction::BrowserSaveSiteIcon, w, cx)
                        }),
                ),
        )
        .into_any_element(),
    )
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests;
