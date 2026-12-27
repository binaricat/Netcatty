//! Terminal input rows and settings-search navigation.
use super::sections::{render_select_dropdown, render_toggle, setting_row};
use super::SettingsWindowView;
use crate::theme::NetcattyTokens;
use crate::ui_bridge::to_ui_tokens;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_forms::NcInput;
use netcatty_ui::prelude::*;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Row {
    Meta,
    WordJump,
    Kitty,
    ShiftEnter,
    ShiftText,
    ForceText,
    RightClick,
    LongPress,
    Fullscreen,
    Copy,
    Normalize,
    MiddleClick,
    WordSeparators,
    Bracketed,
    UploadImage,
    ConfirmPaste,
    PasteMinimum,
    ScrollPaste,
    ScrollInput,
    ScrollOutput,
    ScrollKeyPress,
    SmoothScrolling,
    HibernateHiddenTabs,
    HibernateWasm,
    HibernateSkipAltScreen,
    ContextChips,
    ForcePromptNewLine,
    TabDoubleClick,
    DynamicTitle,
    OscNotifications,
    PasswordAssist,
    AutoClose,
    ReconnectEnabled,
    ReconnectSeconds,
    DisconnectNotice,
    PreserveSelection,
}

impl Row {
    fn labels(self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self {
            Self::ReconnectEnabled => ("terminal-ssh-auto-reconnect", "term-auto-reconnect",
                "settings.terminal.connection.sshAutoReconnectEnabled", "settings.terminal.connection.sshAutoReconnectEnabled.desc"),
            Self::ReconnectSeconds => ("terminal-ssh-auto-reconnect-interval", "term-auto-reconnect-interval",
                "settings.terminal.connection.sshAutoReconnectInterval", "settings.terminal.connection.sshAutoReconnectInterval.desc"),
            Self::AutoClose => ("terminal-auto-close-on-exit","term-auto-close-on-exit",
                "settings.terminal.behavior.autoCloseOnExit","settings.terminal.behavior.autoCloseOnExit.desc"),
            Self::DisconnectNotice => ("terminal-disconnected-notice","term-disconnected-notice",
                "settings.terminal.behavior.disconnectedNotice","settings.terminal.behavior.disconnectedNotice.desc"),
            Self::PasswordAssist => ("terminal-password-prompt-assist","term-password-assist",
                "settings.terminal.passwordPromptAssist.mode","settings.terminal.passwordPromptAssist.mode.desc"),
            Self::UploadImage => (
                "terminal-auto-upload-clipboard-image",
                "term-auto-upload-clipboard-image",
                "settings.terminal.behavior.autoUploadClipboardImage",
                "settings.terminal.behavior.autoUploadClipboardImage.desc",
            ),
            Self::Bracketed => (
                "terminal-bracketed-paste",
                "term-bracketed-paste",
                "settings.terminal.behavior.bracketedPaste",
                "settings.terminal.behavior.bracketedPaste.desc",
            ),
            Self::ConfirmPaste => (
                "terminal-confirm-multiline-paste",
                "term-confirm-multiline-paste",
                "settings.terminal.behavior.confirmMultilinePaste",
                "settings.terminal.behavior.confirmMultilinePaste.desc",
            ),
            Self::PasteMinimum => (
                "terminal-confirm-multiline-paste-min-lines",
                "term-confirm-multiline-paste-min-lines",
                "settings.terminal.behavior.confirmMultilinePasteMinLines",
                "settings.terminal.behavior.confirmMultilinePasteMinLines.desc",
            ),
            Self::ScrollInput => (
                "terminal-scroll-on-input",
                "term-scroll-on-input",
                "settings.terminal.behavior.scrollOnInput",
                "settings.terminal.behavior.scrollOnInput.desc",
            ),
            Self::ScrollOutput => (
                "terminal-scroll-on-output",
                "term-scroll-on-output",
                "settings.terminal.behavior.scrollOnOutput",
                "settings.terminal.behavior.scrollOnOutput.desc",
            ),
            Self::ScrollKeyPress => (
                "terminal-scroll-on-key-press",
                "term-scroll-on-key-press",
                "settings.terminal.behavior.scrollOnKeyPress",
                "settings.terminal.behavior.scrollOnKeyPress.desc",
            ),
            Self::HibernateHiddenTabs => (
                "terminal-hibernate-hidden-tabs",
                "term-hibernate-hidden-tabs",
                "settings.terminal.rendering.hibernateHiddenTabs",
                "settings.terminal.rendering.hibernateHiddenTabs.desc",
            ),
            Self::HibernateWasm => (
                "terminal-hibernate-prefer-wasm-serialize",
                "term-hibernate-wasm",
                "settings.terminal.rendering.hibernatePreferWasmSerialize",
                "settings.terminal.rendering.hibernatePreferWasmSerialize.desc",
            ),
            Self::HibernateSkipAltScreen => (
                "terminal-hibernate-skip-alt-screen",
                "term-hibernate-skip-alt-screen",
                "settings.terminal.rendering.hibernateSkipAltScreen",
                "settings.terminal.rendering.hibernateSkipAltScreen.desc",
            ),
            Self::SmoothScrolling => (
                "terminal-smooth-scrolling",
                "term-smooth-scrolling",
                "settings.terminal.behavior.smoothScrolling",
                "settings.terminal.behavior.smoothScrolling.desc",
            ),
            Self::ScrollPaste => (
                "terminal-scroll-on-paste",
                "term-scroll-on-paste",
                "settings.terminal.behavior.scrollOnPaste",
                "settings.terminal.behavior.scrollOnPaste.desc",
            ),
            Self::WordSeparators => (
                "terminal-word-separators",
                "term-word-separators",
                "settings.terminal.behavior.wordSeparators",
                "settings.terminal.behavior.wordSeparators.desc",
            ),
            Self::RightClick => (
                "terminal-right-click",
                "term-right-click",
                "settings.terminal.behavior.rightClick",
                "settings.terminal.behavior.rightClick.desc",
            ),
            Self::LongPress => (
                "terminal-right-click-long-press-menu",
                "term-long-press-menu",
                "settings.terminal.behavior.rightClick.longPressMenu",
                "settings.terminal.behavior.rightClick.longPressMenu.desc",
            ),
            Self::Fullscreen => (
                "terminal-right-click-fullscreen-menu",
                "term-fullscreen-menu",
                "settings.terminal.behavior.rightClick.fullscreenMenu",
                "settings.terminal.behavior.rightClick.fullscreenMenu.desc",
            ),
            Self::Copy => (
                "terminal-copy-on-select",
                "term-copy-on-select",
                "settings.terminal.behavior.copyOnSelect",
                "settings.terminal.behavior.copyOnSelect.desc",
            ),
            Self::PreserveSelection => (
                "terminal-preserve-selection-on-input",
                "term-preserve-selection",
                "settings.terminal.behavior.preserveSelectionOnInput",
                "settings.terminal.behavior.preserveSelectionOnInput.desc",
            ),
            Self::Normalize => (
                "terminal-normalize-text-on-copy",
                "term-normalize-copy",
                "settings.terminal.behavior.normalizeTextOnCopy",
                "settings.terminal.behavior.normalizeTextOnCopy.desc",
            ),
            Self::ContextChips => (
                "terminal-context-chips",
                "term-context-chips",
                "settings.terminal.behavior.contextChips",
                "settings.terminal.behavior.contextChips.desc",
            ),
            Self::ForcePromptNewLine => (
                "terminal-force-prompt-new-line", "term-force-prompt-new-line",
                "settings.terminal.behavior.forcePromptNewLine", "settings.terminal.behavior.forcePromptNewLine.desc",
            ),
            Self::TabDoubleClick => (
                "terminal-tab-double-click", "term-tab-double-click",
                "settings.terminal.behavior.tabDoubleClick", "settings.terminal.behavior.tabDoubleClick.desc",
            ),
            Self::OscNotifications => (
                "terminal-osc-notifications", "term-osc-notifications",
                "settings.terminal.behavior.oscNotifications", "settings.terminal.behavior.oscNotifications.desc",
            ),
            Self::DynamicTitle => (
                "terminal-dynamic-tab-title", "term-dynamic-tab-title",
                "settings.terminal.behavior.dynamicTabTitle", "settings.terminal.behavior.dynamicTabTitle.desc",
            ),
            Self::MiddleClick => (
                "terminal-middle-click",
                "term-middle-click",
                "settings.terminal.behavior.middleClick",
                "settings.terminal.behavior.middleClick.desc",
            ),
            Self::Meta => (
                "terminal-alt-as-meta",
                "term-alt-meta",
                "settings.terminal.keyboard.altAsMeta",
                "settings.terminal.keyboard.altAsMeta.desc",
            ),
            Self::WordJump => (
                "terminal-option-arrow-word-jump",
                "term-option-arrow",
                "settings.terminal.keyboard.optionArrowWordJump",
                "settings.terminal.keyboard.optionArrowWordJump.desc",
            ),
            Self::Kitty => (
                "terminal-kitty-protocol",
                "term-kitty-protocol",
                "settings.terminal.keyboard.kittyProtocol",
                "settings.terminal.keyboard.kittyProtocol.desc",
            ),
            Self::ShiftEnter => (
                "terminal-shift-enter-newline",
                "term-shift-enter",
                "settings.terminal.behavior.shiftEnterNewline",
                "settings.terminal.behavior.shiftEnterNewline.desc",
            ),
            Self::ShiftText => (
                "terminal-shift-enter-newline-text",
                "term-shift-enter-text",
                "settings.terminal.behavior.shiftEnterNewlineText",
                "settings.terminal.behavior.shiftEnterNewlineText.desc",
            ),
            Self::ForceText => (
                "terminal-shift-enter-force-text",
                "term-shift-force",
                "settings.terminal.behavior.shiftEnterForceText",
                "settings.terminal.behavior.shiftEnterForceText.desc",
            ),
        }
    }

    fn value(self, v: &SettingsWindowView) -> bool {
        match self {
            Self::ContextChips => v.state.terminal_panel.context_chips,
            Self::ForcePromptNewLine => v.state.force_prompt_new_line,
            Self::AutoClose => v.state.terminal_auto_close_on_exit,
            Self::Meta => v.state.terminal_alt_is_meta,
            Self::WordJump => v.state.terminal_option_arrow,
            Self::Kitty => v.state.terminal_kitty,
            Self::ShiftEnter => v.state.shift_enter_enabled,
            Self::ForceText => v.state.shift_enter_force,
            Self::Copy => v.state.terminal_copy_on_select,
            Self::Normalize => v.state.terminal_normalize_copy,
            Self::PreserveSelection => v.state.terminal_preserve_selection,
            Self::LongPress => v.state.terminal_long_press_menu,
            Self::Fullscreen => v.state.terminal_fullscreen_menu,
            Self::UploadImage => v.state.terminal_upload_clipboard_image,
            Self::Bracketed => v.state.terminal_bracketed_paste,
            Self::ConfirmPaste => v.state.terminal_confirm_paste,
            Self::PasteMinimum | Self::ReconnectSeconds => false,
            Self::ReconnectEnabled => v.state.terminal_auto_reconnect,
            Self::ScrollPaste => v.state.terminal_scroll_paste,
            Self::ScrollInput => v.state.terminal_scroll_on_input,
            Self::ScrollOutput => v.state.terminal_scroll_on_output,
            Self::ScrollKeyPress => v.state.terminal_scroll_on_key_press,
            Self::SmoothScrolling => v.state.terminal_smooth_scrolling,
            Self::HibernateHiddenTabs => v.state.hibernate_hidden_tabs,
            Self::HibernateWasm => super::terminal_limits::wasm(v),
            Self::HibernateSkipAltScreen => v.state.hibernate_skip_alt_screen,
            Self::RightClick | Self::MiddleClick | Self::TabDoubleClick | Self::DynamicTitle | Self::OscNotifications | Self::DisconnectNotice | Self::PasswordAssist => false,
            Self::ShiftText | Self::WordSeparators => false,
        }
    }

    fn toggle(self, v: &mut SettingsWindowView, cx: &mut Context<SettingsWindowView>) {
        let checked = !self.value(v);
        match self {
            Self::ContextChips => v.state.terminal_panel.context_chips = checked,
            Self::ForcePromptNewLine => v.state.force_prompt_new_line = checked,
            Self::AutoClose => v.state.terminal_auto_close_on_exit = checked,
            Self::Meta => v.state.terminal_alt_is_meta = checked,
            Self::WordJump => v.state.terminal_option_arrow = checked,
            Self::Kitty => v.state.terminal_kitty = checked,
            Self::ShiftEnter => v.state.shift_enter_enabled = checked,
            Self::ForceText => v.state.shift_enter_force = checked,
            Self::Copy => v.state.terminal_copy_on_select = checked,
            Self::Normalize => v.state.terminal_normalize_copy = checked,
            Self::PreserveSelection => v.state.terminal_preserve_selection = checked,
            Self::LongPress => v.state.terminal_long_press_menu = checked,
            Self::Fullscreen => v.state.terminal_fullscreen_menu = checked,
            Self::UploadImage => v.state.terminal_upload_clipboard_image = checked,
            Self::Bracketed => v.state.terminal_bracketed_paste = checked,
            Self::ConfirmPaste => v.state.terminal_confirm_paste = checked,
            Self::ScrollPaste => v.state.terminal_scroll_paste = checked,
            Self::ScrollInput => v.state.terminal_scroll_on_input = checked,
            Self::ScrollOutput => v.state.terminal_scroll_on_output = checked,
            Self::ScrollKeyPress => v.state.terminal_scroll_on_key_press = checked,
            Self::SmoothScrolling => v.state.terminal_smooth_scrolling = checked,
            Self::HibernateHiddenTabs => v.state.hibernate_hidden_tabs = checked,
            Self::HibernateWasm => return super::terminal_limits::set_wasm(v, checked, cx),
            Self::HibernateSkipAltScreen => v.state.hibernate_skip_alt_screen = checked,
            Self::PasteMinimum | Self::ReconnectSeconds => return,
            Self::ReconnectEnabled => v.state.terminal_auto_reconnect = checked,
            Self::RightClick | Self::MiddleClick | Self::TabDoubleClick | Self::DynamicTitle | Self::OscNotifications | Self::DisconnectNotice | Self::PasswordAssist => {
                v.toggle_select_popover(self.labels().1, cx);
                return;
            }
            Self::ShiftText | Self::WordSeparators => return,
        }
        v.save_terminal_input_preferences(cx);
        if self == Self::ReconnectEnabled {
            if let Some(runtime) = v.settings_runtime.as_ref().filter(|s| !s.settings().terminal_settings.ssh_auto_reconnect_enabled) {
                cx.set_global(crate::runtime::settings_runtime::SshRetriesDisabled(runtime.root_dir().into()));
            }
        }
    }

    pub(super) fn render(
        self,
        view: &SettingsWindowView,
        tokens: &NetcattyTokens,
        cx: &mut Context<SettingsWindowView>,
    ) -> AnyElement {
        let (anchor, id, label, description) = self.labels();
        let messages = netcatty_ui::i18n::Messages::current(cx);
        let input = match self {
            Self::ShiftText => view.shift_enter_field.as_ref(),
            Self::PasteMinimum => view.paste_threshold_field.as_ref(),
            Self::ReconnectSeconds => Some(&view.reconnect_interval_field),
            Self::WordSeparators => view.word_separators_field.as_ref(),
            _ => None,
        };
        let content = if let (Self::PasteMinimum, Some(input)) = (self, input) {
            super::terminal_limits::number_input(
                div().id(id).debug_selector(move || id.into()),
                id, input, tokens, messages.text(label), (1, 1000, 1),
            ).w(px(96.)).into_any_element()
        } else if let Some(input) = input {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .when(self == Self::ReconnectSeconds, |field| field
                    .on_mouse_down_out(cx.listener(|v, _, w, cx| v.commit_reconnect_interval(w, cx)))
                    .capture_key_down(cx.listener(
                    |v, event: &KeyDownEvent, w, cx| {
                        if !v.state.terminal_auto_reconnect || !v.reconnect_interval_field.focus_handle(cx).is_focused(w) { return; }
                        match event.keystroke.key.as_str() {
                            "tab" => {
                                v.commit_reconnect_interval(w, cx);
                                if event.keystroke.modifiers.shift { w.focus_prev(cx); } else { w.focus_next(cx); }
                                if v.reconnect_interval_field.focus_handle(cx).is_focused(w) { w.focus(&v.focus_handle, cx); }
                            }
                            "up" | "down" => {
                                super::terminal_limits::change_reconnect(&v.reconnect_interval_field, event.keystroke.key == "up", w, cx);
                            }
                            _ => return,
                        }
                        w.prevent_default();
                        cx.stop_propagation();
                    }
                )))
                .group(id)
                .w(px(if self == Self::ReconnectSeconds {96.} else {224.}))
                .child(if self == Self::ReconnectSeconds {
                    super::terminal_limits::reconnect_input(id, view, tokens, messages.text(label))
                } else {
                    NcInput::new(input, &to_ui_tokens(tokens))
                        .aria_label(messages.text(label))
                        .monospace(true)
                })
                .into_any_element()
        } else if self == Self::DisconnectNotice {
            let options = [
                ("terminal",messages.text("settings.terminal.behavior.disconnectedNotice.terminal")),
                ("dialog",messages.text("settings.terminal.behavior.disconnectedNotice.dialog")),
            ];
            render_select_dropdown(id,view,tokens,view.state.disconnected_notice_mode,&options,160.,
                |view,chosen,_,cx| {
                    view.state.disconnected_notice_mode = if chosen.as_ref()=="dialog" { "dialog" } else { "terminal" };
                    view.persist_settings(cx);
                    netcatty_terminal::view::DisconnectedNoticeMode::publish(view.state.disconnected_notice_mode,cx);
                },cx).into_any_element()
        } else if self == Self::PasswordAssist {
            render_select_dropdown(id, view, tokens, view.state.terminal_password_assist.clone(),
                &[("off",messages.text("settings.terminal.passwordPromptAssist.off")),
                  ("hint",messages.text("settings.terminal.passwordPromptAssist.hint")),
                  ("picker",messages.text("settings.terminal.passwordPromptAssist.picker"))],
                192.0, |this, chosen, _, cx| {
                    this.state.terminal_password_assist=chosen.to_string();
                    this.persist_settings(cx);
                }, cx).into_any_element()
        } else if self == Self::TabDoubleClick {
            let choices = [
                ("duplicate", messages.text("settings.terminal.behavior.tabDoubleClick.duplicate")),
                ("copy", messages.text("settings.terminal.behavior.tabDoubleClick.copy")),
                ("disabled", messages.text("settings.terminal.behavior.tabDoubleClick.disabled")),
            ];
            render_select_dropdown(id, view, tokens, view.state.tab_double_click_behavior.clone(), &choices, 190.,
                |view, chosen, _, cx| {
                    view.state.tab_double_click_behavior = chosen.to_string();
                    view.persist_settings(cx);
                }, cx).into_any_element()
        } else if self == Self::OscNotifications {
            let choices = [
                ("always", messages.text("settings.terminal.behavior.oscNotifications.always")),
                ("unfocused", messages.text("settings.terminal.behavior.oscNotifications.unfocused")),
                ("off", messages.text("settings.terminal.behavior.oscNotifications.off")),
            ];
            render_select_dropdown(id, view, tokens, view.state.osc_notifications.clone(), &choices, 160.,
                |view, chosen, _, cx| {
                    view.state.osc_notifications = chosen.to_string();
                    view.persist_settings(cx);
                }, cx).into_any_element()
        } else if self == Self::DynamicTitle {
            let choices = [
                ("off", messages.text("settings.terminal.behavior.dynamicTabTitle.off")),
                ("agent", messages.text("settings.terminal.behavior.dynamicTabTitle.agent")),
                ("all", messages.text("settings.terminal.behavior.dynamicTabTitle.all")),
            ];
            render_select_dropdown(id, view, tokens, view.state.dynamic_tab_title, &choices, 176.,
                |view, chosen, _, cx| {
                    view.state.dynamic_tab_title = netcatty_terminal::session_title::Mode::parse(chosen.as_ref()).id();
                    view.save_terminal_input_preferences(cx);
                }, cx).into_any_element()
        } else if matches!(self, Self::RightClick | Self::MiddleClick) {
            let right = self == Self::RightClick;
            let (value, choices) = if right {
                (
                    view.state.terminal_right_click_behavior,
                    [
                        (
                            "context-menu",
                            messages.text("settings.terminal.behavior.rightClick.menu"),
                        ),
                        (
                            "paste",
                            messages.text("settings.terminal.behavior.rightClick.paste"),
                        ),
                        (
                            "select-word",
                            messages.text("settings.terminal.behavior.rightClick.selectWord"),
                        ),
                    ],
                )
            } else {
                (
                    view.state.terminal_middle_click_behavior,
                    [
                        (
                            "context-menu",
                            messages.text("settings.terminal.behavior.middleClick.menu"),
                        ),
                        (
                            "paste",
                            messages.text("settings.terminal.behavior.middleClick.paste"),
                        ),
                        (
                            "disabled",
                            messages.text("settings.terminal.behavior.middleClick.disabled"),
                        ),
                    ],
                )
            };
            render_select_dropdown(
                id,
                view,
                tokens,
                value,
                &choices,
                144.,
                move |v, chosen, _, cx| {
                    let Some((value, _)) = choices.iter().find(|(key, _)| *key == chosen.as_ref())
                    else {
                        return;
                    };
                    if right {
                        v.state.terminal_right_click_behavior = value;
                    } else {
                        v.state.terminal_middle_click_behavior = value;
                    }
                    v.save_terminal_input_preferences(cx);
                },
                cx,
            )
            .into_any_element()
        } else {
            render_toggle(
                id,
                tokens,
                self.value(view),
                move |v, _, cx| self.toggle(v, cx),
                cx,
            )
            .labelled_focus(view.settings_focus.controls[self as usize].clone(), messages.text(label))
            .into_any_element()
        };
        let label = messages.text(label);
        let row = setting_row(
            tokens,
            label.to_owned(),
            Some(messages.text(description)),
            content,
        );
        let select = matches!(self, Self::RightClick | Self::MiddleClick | Self::TabDoubleClick
            | Self::DynamicTitle | Self::OscNotifications | Self::DisconnectNotice | Self::PasswordAssist);
        let focus = if let Some(input) = input {
            input.focus_handle(cx)
        } else if select {
            view.select_trigger(id, cx)
        } else {
            view.settings_focus.controls[self as usize].clone()
        };
        let row = div().id(anchor).child(row);
        settings_anchor(row, anchor, focus, view, tokens, cx)
    }
}

pub(super) fn settings_anchor(
    row: Stateful<Div>, anchor: &'static str, focus: FocusHandle,
    view: &SettingsWindowView, tokens: &NetcattyTokens, cx: &App,
) -> AnyElement {
    let state = &view.settings_focus;
    let descend = focus == state.row;
    let row = row.debug_selector(move || anchor.into()).relative().w_full()
        .when(descend, |row| row.track_focus(&focus).tab_index(0).tab_stop(false));
    if view.highlighted_anchor_id != Some(anchor) {
        return row.into_any_element();
    }
    let selected = state.pending.clone();
    let scroll = state.scroll.clone();
    let has_gutter = scroll.max_offset().y > px(0.);
    let generations = state.generation.clone();
    let generation = generations.get();
    // Paint the flash behind the controls, as in settings-search-highlight.
    // An overlay here would tint inputs, text and focus rings.
    let duration = HIGHLIGHT.as_secs_f32();
    let progress = (state.started.elapsed().as_secs_f32() / duration).min(1.);
    let animate = !cx.reduce_motion() && progress < 1.;
    let (fill, stroke) = if cx.reduce_motion() {
        (0.14, 0.28)
    } else {
        let fade = (1. - progress).powi(2);
        (0.22 * fade, 0.35 * fade)
    };
    // GPUI paints a zero-blur shadow under translucent surfaces too.
    // Draw only the outline so it cannot darken the whole highlighted row.
    let outline = div().absolute().inset(px(-1.)).border_1()
        .border_color(tokens.primary.alpha(stroke))
        .when(matches!(anchor, "terminal-scrollback-rows" | "terminal-startup-command-delay"),
            |edge| edge.rounded(px(10.)));
    row.bg(tokens.primary.alpha(fill))
        .child(outline)
        .child(
            canvas(
                move |bounds, w, cx| {
                    if animate {
                        w.request_animation_frame();
                    }
                    if selected.get() != Some(anchor) {
                        return;
                    }
                    // The scrollbar gutter can rewrap all earlier rows.
                    if has_gutter != (scroll.max_offset().y > px(0.)) {
                        return;
                    }
                    let viewport = scroll.bounds();
                    if viewport.size.height <= px(0.) {
                        return;
                    }
                    // The workspace focus group starts the final screenful in Electron.
                    // Keep the heading in view even with native-only controls below it.
                    let inset = if anchor == "terminal-workspace-focus-style" {60.} else {24.};
                    let target = (scroll.offset().y + viewport.top() - bounds.top() + px(inset))
                        .clamp(-scroll.max_offset().y, px(0.));
                    let scroll = scroll.clone();
                    let generation_slot = generations.clone();
                    let focus = focus.clone();
                    selected.set(None);
                    w.defer(cx, move |w, cx| {
                        if generation_slot.get() != generation {
                            return;
                        }
                        scroll.set_offset(point(px(0.), target));
                        w.focus(&focus, cx);
                        if descend {
                            // The anchor is in tab order but is not a tab stop.
                            // Like Electron, prefer its first enabled child, never
                            // a control from the following setting.
                            w.focus_next(cx);
                            if !focus.contains_focused(w, cx) {
                                w.focus(&focus, cx);
                            }
                        }
                        w.refresh();
                    });
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .into_any_element()
}

const HIGHLIGHT: Duration = Duration::from_millis(1600);

pub(super) struct Focus {
    pub(super) scroll: ScrollHandle,
    pub(super) active: Option<&'static str>,
    pub(super) row: FocusHandle,
    started: std::time::Instant,
    pending: Rc<Cell<Option<&'static str>>>,
    generation: Rc<Cell<u64>>,
    controls: [FocusHandle; Row::PreserveSelection as usize + 1],
    timer: Option<Task<()>>,
}

impl Focus {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            scroll: ScrollHandle::new(),
            active: None,
            row: cx.focus_handle(),
            started: std::time::Instant::now(),
            pending: Default::default(),
            generation: Default::default(),
            controls: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            timer: None,
        }
    }

    pub(super) fn cancel(&mut self) {
        self.active = None;
        self.timer = None;
        self.pending.set(None);
        self.generation.set(self.generation.get().wrapping_add(1));
    }

    pub(super) fn request(&mut self, id: &'static str, cx: &mut Context<SettingsWindowView>) {
        self.active = Some(id);
        self.started = std::time::Instant::now();
        self.pending.set(Some(id));
        self.generation.set(self.generation.get().wrapping_add(1));
        self.timer = Some(cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(HIGHLIGHT)
                .await;
            let _ = view.update(cx, |view, cx| {
                view.highlighted_anchor_id = None;
                cx.notify();
            });
        }));
    }
}
