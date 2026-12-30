use super::*;
use crate::chrome::side_panel::state::{BookmarkIconChoice, BookmarkIconDraft};
use gpui_kit::base::A11yDisabledExt;

const COLORS: [&str; 8] = [
    "#247969", "#2563eb", "#7c3aed", "#c026d3", "#e11d48", "#ea580c", "#ca8a04", "#64748b",
];

fn button(
    element: Stateful<Div>,
    disabled: bool,
    ring: Hsla,
    action: SidePanelAction,
    dispatch: &SidePanelDispatcher,
) -> AnyElement {
    let click = dispatch.clone();
    let key = dispatch.clone();
    let keyboard_action = action.clone();
    element
        .when(disabled, |el| el.opacity(0.5))
        .when(!disabled, |el| {
            el.cursor_pointer()
                .focusable()
                .tab_index(0)
                .focus_visible(move |s| {
                    s.shadow(vec![
                        BoxShadow::new(px(0.), px(0.), ring).spread_radius(px(1.))
                    ])
                })
                .on_key_down(move |ev, w, cx| {
                    if matches!(ev.keystroke.key.as_str(), "enter" | "space")
                        && ev.keystroke.modifiers == Modifiers::default()
                    {
                        w.prevent_default();
                        cx.stop_propagation();
                        if !ev.is_held {
                            key(keyboard_action.clone(), w, cx);
                        }
                    }
                })
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    click(action.clone(), w, cx);
                })
        })
        .a11y_disabled(disabled)
        .into_any_element()
}

pub(super) fn bookmark_icon_controls(
    draft: &BookmarkIconDraft,
    tokens: &NetcattyTokens,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    icon_controls(Editor::Bookmark, draft, tokens, dispatch, window, cx)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Editor {
    Bookmark,
    Site,
}

impl Editor {
    fn selector(self, name: &str) -> String {
        match self {
            Self::Bookmark => name.to_owned(),
            Self::Site => name.replacen("hb-", "hb-site-", 1),
        }
    }
}

pub(super) fn icon_controls(
    editor: Editor,
    draft: &BookmarkIconDraft,
    tokens: &NetcattyTokens,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let initial = (editor == Editor::Site).then(|| {
        window
            .use_keyed_state(
                SharedString::from(format!("hb-site-first-{}", draft.revision)),
                cx,
                |w, cx| {
                    let handle = cx.focus_handle().tab_stop(true);
                    handle.focus(w, cx);
                    handle
                },
            )
            .read(cx)
            .clone()
    });
    use BookmarkIconChoice::*;
    let messages = Messages::current(cx);
    let label = messages.text("terminal.browser.icon");
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let mut modes = div()
        .id("hb-icon-modes")
        .role(Role::Group)
        .aria_label(label)
        .flex()
        .w_full()
        .gap(px(4.))
        .p(px(4.))
        .rounded(px(6.))
        .bg(tokens.muted.alpha(0.5));
    for (mode, key, id, icon) in [
        (
            Website,
            "terminal.browser.website",
            "hb-icon-website",
            IconName::Globe,
        ),
        (
            Text,
            "terminal.browser.text",
            "hb-icon-text",
            IconName::Type,
        ),
        (
            Image,
            "terminal.browser.image",
            "hb-icon-image",
            IconName::ImagePlus,
        ),
    ] {
        if editor == Editor::Site && mode == Website {
            continue;
        }
        let selected = draft.mode == mode;
        let el = div()
            .id(id)
            .debug_selector(move || editor.selector(id))
            .when(mode == Text, |el| {
                el.when_some(initial.as_ref(), |el, focus| el.track_focus(focus))
            })
            .role(Role::RadioButton)
            .aria_label(messages.text(key))
            .aria_selected(selected)
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .justify_center()
            .h(px(28.))
            .px(px(8.))
            .gap(px(6.))
            .rounded(px(4.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(muted)
            .when(!draft.busy, |e| e.hover(move |s| s.text_color(fg)))
            .when(selected, |e| {
                e.bg(tokens.background).text_color(fg).shadow_sm()
            })
            .child(Icon::new(icon).size(px(13.)))
            .child(div().min_w_0().truncate().child(messages.text(key)));
        modes = modes.child(button(
            el,
            draft.busy,
            tokens.ring,
            SidePanelAction::BrowserBookmarkIconMode(mode),
            &dispatch,
        ));
    }
    let mut panel = div()
        .id(SharedString::from(editor.selector("hb-icon-panel")))
        .w_full()
        .flex()
        .flex_col()
        .gap(px(12.))
        .text_size(px(12.))
        .line_height(px(16.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .when(editor == Editor::Bookmark, |el| {
                    el.child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(muted)
                            .child(label),
                    )
                })
                .child(modes),
        );
    panel = panel.child(match draft.mode {
        Website => div()
            .text_color(muted)
            .line_height(px(19.5))
            .child(messages.text("terminal.browser.websiteIconHint"))
            .into_any_element(),
        Text => text_controls(editor, draft, tokens, dispatch, window, cx),
        Image => image_controls(editor, draft, tokens, dispatch, messages),
    });
    if let Some(error) = &draft.error {
        panel = panel.child(
            div()
                .id("hb-icon-error")
                .debug_selector(move || editor.selector("hb-icon-error"))
                .role(Role::Alert)
                .line_height(px(19.5))
                .text_color(tokens.destructive)
                .child(error.clone()),
        );
    }
    panel.into_any_element()
}

fn text_controls(
    editor: Editor,
    draft: &BookmarkIconDraft,
    tokens: &NetcattyTokens,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let messages = Messages::current(cx);
    let ui = to_ui_tokens(tokens);
    let field = UiInputRegistry::ensure(
        if editor == Editor::Site {
            BROWSER_SITE_GLYPH_KEY
        } else {
            BROWSER_BM_GLYPH_KEY
        },
        "",
        "A",
        window,
        cx,
    );
    let input = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(
            div()
                .debug_selector(move || editor.selector("hb-icon-glyph"))
                .w(px(80.))
                .flex_shrink_0()
                .h(px(36.))
                .px(px(10.))
                .border_1()
                .border_color(tokens.input)
                .bg(tokens.background)
                .rounded(px(RADIUS_MD))
                .flex()
                .items_center()
                .text_size(px(16.))
                .child(
                    Input::new(&field)
                        .appearance(false)
                        .h_full()
                        .p_0()
                        .text_center()
                        .text_size(px(16.))
                        .aria_label(messages.text("terminal.browser.iconText")),
                ),
        )
        .child(
            div()
                .id("hb-icon-glyph-hint")
                .min_w_0()
                .flex_1()
                .line_height(px(19.5))
                .text_color(tokens.muted_foreground)
                .child(messages.text("terminal.browser.iconTextHint"))
                .on_click(move |_, w, cx| field.read(cx).focus_handle(cx).focus(w, cx)),
        );
    let mut colors = div()
        .id("hb-icon-colors")
        .role(Role::Group)
        .aria_label(messages.text("terminal.browser.color"))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.));
    for hex in COLORS {
        let selected = draft.color.eq_ignore_ascii_case(hex);
        let el = div()
            .id(SharedString::from(format!("hb-color-{hex}")))
            .debug_selector(move || editor.selector(&format!("hb-color-{hex}")))
            .size(px(24.))
            .rounded_full()
            .bg(tokens.background)
            .role(Role::RadioButton)
            .aria_selected(selected)
            .aria_label(messages.format("terminal.browser.selectColor", &[("color", hex)]))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .rounded_full()
                    .size(px(20.))
                    .bg(rgb(u32::from_str_radix(&hex[1..], 16).unwrap()))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(selected, |swatch| {
                        swatch.child(Icon::new(IconName::Check).size(px(12.)).text_color(white()))
                    }),
            )
            .when(selected, |e| {
                e.shadow(vec![BoxShadow::new(
                    px(0.),
                    px(0.),
                    tokens.foreground.alpha(0.4),
                )
                .spread_radius(px(1.))])
            });
        colors = colors.child(button(
            el,
            draft.busy,
            tokens.ring,
            SidePanelAction::BrowserBookmarkColor(hex.into()),
            &dispatch,
        ));
    }
    let change = dispatch.clone();
    let (custom_color, _) = crate::theme::custom_theme_modal::editable_color(
        format!("{}-{}", editor.selector("hb-custom-color"), draft.revision),
        editor.selector("hb-custom-color"),
        editor.selector("hb-custom-hex"),
        messages.text("terminal.browser.customColor"),
        draft.color.clone(),
        false,
        NcInputSize::Compact,
        |raw| crate::chrome::vault::host_icon::parse_hex_color(raw).map(|_| raw.into()),
        std::rc::Rc::new(move |hex, w, cx| {
            change(SidePanelAction::BrowserBookmarkColor(hex), w, cx)
        }),
        &ui,
        window,
        cx,
    );
    let tip = messages.text("terminal.browser.customColor");
    let picker = div()
        .id("hb-color-trigger")
        .size(px(24.))
        .rounded_full()
        .in_focus(|s| {
            s.shadow(vec![
                BoxShadow::new(px(0.), px(0.), tokens.ring).spread_radius(px(1.))
            ])
        })
        .relative()
        .cursor_pointer()
        .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(tip).build(w, cx))
        .child(custom_color)
        .child(
            div()
                .absolute()
                .inset_0()
                .bg(tokens.background)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .size(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .border_1()
                        .border_color(tokens.border)
                        .text_color(tokens.muted_foreground)
                        .child(Icon::new(IconName::Pipette).size(px(12.))),
                ),
        );
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(input)
        .child(colors.child(picker))
        .into_any_element()
}

fn image_controls(
    editor: Editor,
    draft: &BookmarkIconDraft,
    tokens: &NetcattyTokens,
    dispatch: SidePanelDispatcher,
    messages: Messages,
) -> AnyElement {
    let busy = draft.busy;
    let muted = tokens.muted_foreground;
    let primary = tokens.primary;
    let accent = tokens.muted;
    let choose = SidePanelAction::BrowserChooseBookmarkImage;
    let label = messages.text(if busy {
        "terminal.browser.processingImage"
    } else if draft.image.is_some() {
        "terminal.browser.replaceImage"
    } else {
        "terminal.browser.uploadImage"
    });
    let chooser = div()
        .id("hb-icon-choose")
        .debug_selector(move || editor.selector("hb-icon-choose"))
        .role(Role::Button)
        .aria_label(label);
    let body = if let Some(image) = draft.image.as_deref().and_then(browser_bookmark_image) {
        let filename = draft
            .filename
            .clone()
            .unwrap_or_else(|| messages.text("terminal.browser.savedImage").to_owned());
        let remove = messages.text("terminal.browser.removeImage");
        div()
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(12.))
            .rounded(px(8.))
            .border_1()
            .border_color(tokens.border.alpha(0.6))
            .bg(accent.alpha(0.2))
            .p(px(12.))
            .drag_over::<ExternalPaths>(move |s, _, _, _| {
                s.border_color(primary).bg(primary.alpha(0.05))
            })
            .child(
                div()
                    .size(px(48.))
                    .flex_shrink_0()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(tokens.border.alpha(0.4))
                    .bg(tokens.background)
                    .p(px(6.))
                    .child(rounded_image(image, 34.)),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_start()
                    .child(
                        div()
                            .id("hb-icon-filename")
                            .debug_selector(move || editor.selector("hb-icon-filename"))
                            .w_full()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(filename.clone())
                            .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(filename.clone()).build(w, cx)),
                    )
                    .child(button(
                        chooser
                            .py(px(4.))
                            .text_color(primary)
                            .hover(|s| s.underline())
                            .child(label),
                        busy,
                        tokens.ring,
                        choose,
                        &dispatch,
                    )),
            )
            .child(button(
                div()
                    .id("hb-icon-remove")
                    .debug_selector(move || editor.selector("hb-icon-remove"))
                    .role(Role::Button)
                    .aria_label(remove)
                    .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(remove).build(w, cx))
                    .size(px(28.))
                    .flex_shrink_0()
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(muted)
                    .hover(move |s| s.bg(accent))
                    .child(Icon::new(IconName::X).size(px(14.))),
                busy,
                tokens.ring,
                SidePanelAction::BrowserRemoveBookmarkImage,
                &dispatch,
            ))
            .into_any_element()
    } else {
        let icon = if busy {
            netcatty_ui::controls::NcSpinner::new()
                .size(16.)
                .color(muted)
                .into_any_element()
        } else {
            Icon::new(IconName::Upload).size(px(16.)).into_any_element()
        };
        button(
            chooser
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .rounded(px(8.))
                .border_1()
                .border_dashed()
                .border_color(tokens.border)
                .bg(accent.alpha(0.15))
                .px(px(16.))
                .py(px(20.))
                .text_center()
                .hover(move |s| s.border_color(primary.alpha(0.5)).bg(accent.alpha(0.4)))
                .drag_over::<ExternalPaths>(move |s, _, _, _| {
                    s.border_color(primary).bg(primary.alpha(0.05))
                })
                .child(
                    div()
                        .size(px(32.))
                        .rounded_full()
                        .bg(tokens.secondary.alpha(0.7))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(muted)
                        .child(icon),
                )
                .child(div().font_weight(FontWeight::MEDIUM).child(label))
                .child(
                    div()
                        .text_color(muted)
                        .text_size(px(11.))
                        .line_height(px(18.))
                        .child(messages.text("terminal.browser.dropImage")),
                ),
            busy,
            tokens.ring,
            choose,
            &dispatch,
        )
    };
    div()
        .id("hb-icon-drop")
        .debug_selector(move || editor.selector("hb-icon-drop"))
        .flex()
        .flex_col()
        .gap(px(8.))
        .on_drop(move |files: &ExternalPaths, w, cx| {
            cx.stop_propagation();
            if let Some(path) = files.0.first().filter(|_| !busy) {
                dispatch(
                    SidePanelAction::BrowserDropBookmarkImage(path.clone()),
                    w,
                    cx,
                );
            }
        })
        .child(body)
        .child(
            div()
                .text_color(muted)
                .text_size(px(11.))
                .line_height(px(18.))
                .child(messages.text("terminal.browser.imageHint")),
        )
        .into_any_element()
}
/// The bookmark editor uses a 48 px preview with a 26 px content area.
pub(super) fn bookmark_icon_preview(
    image: Option<&str>,
    glyph: Option<&str>,
    color: Option<&str>,
    tokens: &NetcattyTokens,
) -> AnyElement {
    preview(Editor::Bookmark, image, glyph, color, tokens)
}

pub(super) fn preview(
    editor: Editor,
    image: Option<&str>,
    glyph: Option<&str>,
    color: Option<&str>,
    tokens: &NetcattyTokens,
) -> AnyElement {
    let icon = if let Some(image) = image.and_then(browser_bookmark_image) {
        rounded_image(image, 26.)
    } else if let Some(glyph) = glyph.filter(|s| !s.is_empty()) {
        let color = color
            .and_then(crate::chrome::vault::host_icon::parse_hex_color)
            .map(|v| Hsla::from(rgb(v)))
            .unwrap_or(tokens.foreground);
        div()
            .min_w_0()
            .truncate()
            .text_size(px(18.))
            .text_color(color)
            .child(glyph.to_owned())
            .into_any_element()
    } else {
        Icon::new(IconName::Globe)
            .size(px(if editor == Editor::Site { 14. } else { 20. }))
            .text_color(tokens.muted_foreground)
            .into_any_element()
    };
    div()
        .debug_selector(move || editor.selector("hb-icon-preview"))
        .size(px(48.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .rounded(px(12.))
        .border_1()
        .border_color(tokens.border.alpha(0.5))
        .bg(tokens.muted.alpha(0.4))
        .p(px(10.))
        .child(icon)
        .into_any_element()
}

fn rounded_image(image: std::sync::Arc<Image>, side: f32) -> AnyElement {
    div()
        .size(px(side))
        .rounded(px(side * 0.2))
        .overflow_hidden()
        .child(
            netcatty_ui::preview::image_preview(image)
                .size_full()
                .object_fit(ObjectFit::Contain),
        )
        .into_any_element()
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests;
