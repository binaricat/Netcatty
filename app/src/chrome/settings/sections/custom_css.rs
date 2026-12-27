//! Electron CSS settings are portable, but only Electron can apply browser styles.
use super::*;
use crate::chrome::i18n::Messages;
use crate::chrome::settings::sidebar_search::SearchTarget as _;

const HELP: &str = "appearance-css-help";
const CLOSE: &str = "appearance-css-guide-close";

pub(super) fn section(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let messages = Messages::current(cx);
    let input_owner = window.window_handle().window_id();
    let custom_css_active =
        window.use_keyed_state("settings.appearance.custom_css_active", cx, |_, _| false);
    let custom_css_placeholder_focus = window.use_keyed_state(
        "settings.appearance.custom_css_placeholder_focus",
        cx,
        |_, cx| cx.focus_handle(),
    );
    let placeholder_focus_handle = custom_css_placeholder_focus.read(cx).clone();
    let placeholder_was_focused = placeholder_focus_handle.is_focused(window);
    let custom_css_state = if *custom_css_active.read(cx)
        || placeholder_was_focused
        || !view.state.custom_css.is_empty()
        || UiInputRegistry::contains(input_owner, "settings.appearance.custom_css", cx)
    {
        if placeholder_was_focused && !*custom_css_active.read(cx) {
            custom_css_active.update(cx, |active, _| *active = true);
        }
        let editor = UiInputRegistry::ensure_code_editor(
            "settings.appearance.custom_css",
            &view.state.custom_css,
            "css",
            true,
            window,
            &mut *cx,
        );
        if placeholder_was_focused {
            editor.update(cx, |state, cx| state.focus(window, cx));
        }
        Some(editor)
    } else {
        None
    };

    let label = messages.text("settings.appearance.customCss.help.ariaLabel");
    let help = div()
        .id("appearance-css-help-tip")
        .capture_key_down(cx.listener(|view, event: &KeyDownEvent, w, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space")
                && event.keystroke.modifiers == Default::default()
            {
                show(view, w, cx);
                w.prevent_default();
                cx.stop_propagation();
            }
        }))
        .tooltip(move |w, cx| Tooltip::new(label).build(w, cx))
        .child(
            NcButton::new(HELP, &ui)
                .accessibility_label(label)
                .track_focus(&view.select_trigger(HELP, cx))
                .variant(NcButtonVariant::Ghost)
                .size(NcButtonSize::IconSm)
                .width(px(20.))
                .height(px(20.))
                .icon(IconName::Info)
                .icon_size(px(13.))
                .on_click(cx.listener(|v, _, w, cx| show(v, w, cx))),
        );
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            section_header(&tokens, messages.text("settings.appearance.customCss"))
                .gap(px(6.))
                .child(help),
        )
        .child(
            div()
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(tokens.muted_foreground)
                .child(messages.text("settings.appearance.customCss.nativeNotice")),
        )
        .child(
            div()
                .w_full()
                .h(px(128.0))
                .rounded(px(RADIUS_MD))
                .border_1()
                .border_color(tokens.border)
                .overflow_hidden()
                .child(if let Some(editor_state) = custom_css_state {
                    NcCodeEditor::new(&editor_state, &ui)
                        .font_size(12.0)
                        .into_any_element()
                } else {
                    let activate_css = custom_css_active.clone();
                    div()
                        .id("appearance-custom-css-placeholder")
                        .debug_selector(|| "appearance-custom-css-placeholder".into())
                        .track_focus(&placeholder_focus_handle)
                        .tab_index(0)
                        .size_full()
                        .px(px(12.0))
                        .py(px(8.0))
                        .bg(tokens.muted.alpha(0.5))
                        .font_family(MONO_FONT_FAMILY)
                        .text_size(px(12.0))
                        .text_color(tokens.muted_foreground.alpha(0.75))
                        .cursor_text()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                activate_css.update(cx, |active, _| *active = true);
                                let editor = UiInputRegistry::ensure_code_editor(
                                    "settings.appearance.custom_css",
                                    &this.state.custom_css,
                                    "css",
                                    true,
                                    window,
                                    &mut *cx,
                                );
                                editor.update(cx, |state, cx| state.focus(window, cx));
                                cx.notify();
                            }),
                        )
                        .child(messages.text("settings.appearance.customCss.placeholder"))
                        .into_any_element()
                }),
        )
        .at_setting("appearance-custom-css", view, cx)
}

fn show(view: &mut SettingsWindowView, w: &mut Window, cx: &mut Context<SettingsWindowView>) {
    view.css_guide = Some(ScrollHandle::new());
    view.select_trigger(CLOSE, cx).focus(w, cx);
    cx.notify();
}

fn dismiss(view: &mut SettingsWindowView, w: &mut Window, cx: &mut Context<SettingsWindowView>) {
    view.css_guide = None;
    view.select_trigger(HELP, cx).focus(w, cx);
    cx.notify();
}

pub(in crate::chrome::settings) fn dialog(
    view: &SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    let scroll = view.css_guide.as_ref()?;
    let messages = Messages::current(cx);
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let entity = cx.entity();
    let close = view.select_trigger(CLOSE, cx);
    Some(
        NcDialog::new(
            "appearance-css-guide",
            messages.text("settings.appearance.customCss.help.title"),
            &ui,
        )
        .shadcn_layout()
        .width(600.)
        .max_height_fraction(0.8)
        .header_padding(24., 48., 0., 24.)
        .title_font_size(18.)
        .content_padding(0., 24., 0., 24.)
        .track_body_scroll(scroll)
        .close_button(16., 16., 24.)
        .dismiss_on_escape(false)
        .confirm_keyboard(
            &close,
            cx.listener(|v, event: &KeyDownEvent, w, cx| {
                match event.keystroke.key.as_str() {
                    "escape" | "enter" | "space" => dismiss(v, w, cx),
                    "tab" => v.select_trigger(CLOSE, cx).focus(w, cx),
                    _ => return,
                }
                w.prevent_default();
                cx.stop_propagation();
            }),
        )
        .on_dismiss(move |w, cx| entity.update(cx, |v, cx| dismiss(v, w, cx)))
        .child(
            div()
                .text_size(px(12.))
                .text_color(tokens.muted_foreground)
                .child(messages.text("settings.appearance.customCss.nativeNotice")),
        )
        .child(
            gpui_kit::base::TextView::markdown(
                "appearance-css-guide-body",
                messages.text("settings.appearance.customCss.help.body"),
            )
            .style(
                gpui_kit::base::TextViewStyle::default()
                    .with_dark(ui.is_dark)
                    .with_foreground(tokens.foreground)
                    .with_border(tokens.border)
                    .with_code_background(tokens.muted)
                    .with_inline_code(HighlightStyle {
                        background_color: Some(tokens.muted),
                        color: Some(tokens.foreground),
                        ..Default::default()
                    })
                    .with_inline_code_style(
                        StyleRefinement::default()
                            .font_family(MONO_FONT_FAMILY)
                            .text_size(px(12.))
                            .px(px(4.))
                            .rounded(px(4.))
                            .bg(tokens.muted),
                    ),
            )
            .selectable(true)
            .text_size(px(13.))
            .line_height(px(21.))
            .text_color(tokens.foreground),
        )
        .into_any_element(),
    )
}
