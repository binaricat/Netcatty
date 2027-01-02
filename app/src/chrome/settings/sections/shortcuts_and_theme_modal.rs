use crate::chrome::settings::sidebar_search::SearchTarget as _;
use super::*;

pub(super) struct ShortcutRowSpec {
    pub(super) id: &'static str,
    pub(super) label: &'static str,
    pub(super) mac: &'static str,
    pub(super) pc: &'static str,
    pub(super) category: &'static str,
}

pub(super) const OFFICIAL_SHORTCUTS: &[ShortcutRowSpec] = &[
    // Tabs
    ShortcutRowSpec { id: "switch-tab-1-9", label: "Switch to Tab [1...9]", mac: "⌘ + [1...9]", pc: "Ctrl + [1...9]", category: "Tabs" },
    ShortcutRowSpec { id: "next-tab", label: "Next Tab", mac: "⌘ + Shift + ]", pc: "Ctrl + Tab", category: "Tabs" },
    ShortcutRowSpec { id: "prev-tab", label: "Previous Tab", mac: "⌘ + Shift + [", pc: "Ctrl + Shift + Tab", category: "Tabs" },
    ShortcutRowSpec { id: "close-tab", label: "Close Tab", mac: "⌘ + W", pc: "Ctrl + W", category: "Tabs" },
    ShortcutRowSpec { id: "close-session", label: "Close Session Pane", mac: "⌘ + Shift + W", pc: "Ctrl + Shift + W", category: "Tabs" },
    ShortcutRowSpec { id: "new-tab", label: "New Local Tab", mac: "⌘ + T", pc: "Ctrl + T", category: "Tabs" },
    ShortcutRowSpec { id: "reopen-closed-tab", label: "Reopen Closed Tab", mac: "⌘ + Shift + T", pc: "Ctrl + Shift + T", category: "Tabs" },
    // Terminal
    ShortcutRowSpec { id: "copy", label: "Copy from Terminal", mac: "⌘ + C", pc: "Ctrl + Shift + C", category: "Terminal" },
    ShortcutRowSpec { id: "paste", label: "Paste to Terminal", mac: "⌘ + V", pc: "Ctrl + Shift + V", category: "Terminal" },
    ShortcutRowSpec { id: "paste-selection", label: "Paste Selection to Terminal", mac: "⌘ + Shift + X", pc: "Ctrl + Shift + X", category: "Terminal" },
    ShortcutRowSpec { id: "select-all", label: "Select All in Terminal", mac: "⌘ + A", pc: "Ctrl + Shift + A", category: "Terminal" },
    ShortcutRowSpec { id: "clear-buffer", label: "Clear Terminal Buffer", mac: "⌘ + ⌃ + K", pc: "Ctrl + Shift + K", category: "Terminal" },
    ShortcutRowSpec { id: "search-terminal", label: "Open Terminal Search", mac: "⌘ + F", pc: "Ctrl + F", category: "Terminal" },
    ShortcutRowSpec { id: "increase-terminal-font-size", label: "Increase Terminal Font Size", mac: "⌘ + =", pc: "Ctrl + =", category: "Terminal" },
    ShortcutRowSpec { id: "decrease-terminal-font-size", label: "Decrease Terminal Font Size", mac: "⌘ + -", pc: "Ctrl + -", category: "Terminal" },
    ShortcutRowSpec { id: "reset-terminal-font-size", label: "Reset Terminal Font Size", mac: "⌘ + 0", pc: "Ctrl + 0", category: "Terminal" },
    // Navigation
    ShortcutRowSpec { id: "move-focus", label: "Move focus between Split View panes", mac: "⌘ + ⌥ + arrows", pc: "Ctrl + Alt + arrows", category: "Navigation" },
    ShortcutRowSpec { id: "split-horizontal", label: "Split Horizontal", mac: "⌘ + D", pc: "Ctrl + Shift + D", category: "Navigation" },
    ShortcutRowSpec { id: "split-vertical", label: "Split Vertical", mac: "⌘ + Shift + D", pc: "Ctrl + Shift + E", category: "Navigation" },
    ShortcutRowSpec { id: "toggle-pane-zoom", label: "Toggle Pane Zoom", mac: "⌥ + M", pc: "Alt + M", category: "Navigation" },
    // App
    ShortcutRowSpec { id: "open-hosts", label: "Open Hosts Page", mac: "Disabled", pc: "Disabled", category: "App" },
    ShortcutRowSpec { id: "open-local", label: "Open Local Terminal", mac: "⌘ + L", pc: "Disabled", category: "App" },
    ShortcutRowSpec { id: "open-sftp", label: "Open SFTP", mac: "⌘ + Shift + O", pc: "Ctrl + Shift + O", category: "App" },
    ShortcutRowSpec { id: "port-forwarding", label: "Open Port Forwarding", mac: "⌘ + P", pc: "Ctrl + P", category: "App" },
    ShortcutRowSpec { id: "command-palette", label: "Open Command Palette", mac: "⌘ + K", pc: "Ctrl + K", category: "App" },
    ShortcutRowSpec { id: "quick-switch", label: "Quick Switch", mac: "⌘ + J", pc: "Ctrl + J", category: "App" },
    ShortcutRowSpec { id: "new-workspace", label: "New Workspace", mac: "⌘ + Shift + J", pc: "Ctrl + Shift + J", category: "App" },
    ShortcutRowSpec { id: "add-session-to-workspace", label: "Add Session to Workspace", mac: "⌘ + Shift + N", pc: "Ctrl + Shift + N", category: "App" },
    ShortcutRowSpec { id: "snippets", label: "Open Snippets", mac: "⌘ + Shift + S", pc: "Ctrl + Shift + S", category: "App" },
    ShortcutRowSpec { id: "broadcast", label: "Switch the Broadcast Mode", mac: "⌘ + B", pc: "Ctrl + B", category: "App" },
    ShortcutRowSpec { id: "toggle-side-panel", label: "Toggle Side Panel", mac: "⌘ + \\", pc: "Ctrl + \\", category: "App" },
    ShortcutRowSpec { id: "toggle-host-tree", label: "Toggle Host List", mac: "⌘ + Shift + B", pc: "Ctrl + Shift + B", category: "App" },
    ShortcutRowSpec { id: "open-settings", label: "Open Settings", mac: "⌘ + ,", pc: "Ctrl + ,", category: "App" },
    ShortcutRowSpec { id: "toggle-opacity", label: "Toggle Window Transparency", mac: "⌘ + U", pc: "Ctrl + Shift + U", category: "App" },
    // SFTP
    ShortcutRowSpec { id: "sftp-copy", label: "Copy Files", mac: "⌘ + C", pc: "Ctrl + C", category: "SFTP" },
    ShortcutRowSpec { id: "sftp-cut", label: "Cut Files", mac: "⌘ + X", pc: "Ctrl + X", category: "SFTP" },
    ShortcutRowSpec { id: "sftp-paste", label: "Paste Files", mac: "⌘ + V", pc: "Ctrl + V", category: "SFTP" },
    ShortcutRowSpec { id: "sftp-select-all", label: "Select All Files", mac: "⌘ + A", pc: "Ctrl + A", category: "SFTP" },
    ShortcutRowSpec { id: "sftp-rename", label: "Rename File", mac: "F2", pc: "F2", category: "SFTP" },
    ShortcutRowSpec { id: "sftp-delete", label: "Delete Files", mac: "⌘ + ⌫", pc: "Delete", category: "SFTP" },
    ShortcutRowSpec { id: "sftp-refresh", label: "Refresh", mac: "⌘ + R", pc: "F5", category: "SFTP" },
    ShortcutRowSpec { id: "sftp-new-folder", label: "New Folder", mac: "⌘ + Shift + N", pc: "Ctrl + Shift + N", category: "SFTP" },
    ShortcutRowSpec { id: "sftp-open", label: "Open File / Enter Directory", mac: "Enter", pc: "Enter", category: "SFTP" },
    ShortcutRowSpec { id: "sftp-go-parent", label: "Go to Parent Directory", mac: "⌫", pc: "Backspace", category: "SFTP" },
    ShortcutRowSpec { id: "sftp-navigate-to", label: "Navigate to Selected Directory", mac: "⌘ + Enter", pc: "Ctrl + Enter", category: "SFTP" },
];

pub(in crate::chrome::settings) fn app_shortcut_defaults() -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    OFFICIAL_SHORTCUTS.iter().filter(|row| row.category != "SFTP").map(|row| (row.id, row.mac, row.pc))
}

pub(crate) fn sftp_shortcut_defaults(
) -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    OFFICIAL_SHORTCUTS
        .iter()
        .filter(|row| row.category == "SFTP")
        .map(|row| (row.id, row.mac, row.pc))
}

pub(crate) fn active_shortcut_for_keystroke(
    settings: Option<&netcatty_domain::models::AppSettings>,
    chord: &Keystroke,
) -> Option<(&'static str, &'static str)> {
    let scheme = HotkeyScheme::from_id(settings
        .and_then(|settings| settings.extras.get("hotkeyScheme"))
        .and_then(|value| value.as_str())
        .unwrap_or_default());
    let binding = resolve_shortcuts(settings, scheme, app_shortcut_defaults()).into_iter()
        .chain(resolve_shortcuts(settings, scheme, sftp_shortcut_defaults()))
        .find(|binding| binding.matches(chord))?;
    OFFICIAL_SHORTCUTS.iter().find(|row| row.id == binding.id).map(|row| (row.id, row.label))
}

pub(in crate::chrome::settings) fn lookup_shortcut_id(id: &str) -> Option<&'static str> {
    OFFICIAL_SHORTCUTS
        .iter()
        .find(|spec| spec.id == id)
        .map(|spec| spec.id)
}

pub(super) fn visible_extra_chord(chord: Option<&str>) -> Option<&str> {
    chord.filter(|chord| *chord != "Disabled")
}

fn shortcut_action(id: String, label: &'static str, button: NcButton) -> impl IntoElement {
    div()
        .id(SharedString::from(id))
        .flex_shrink_0()
        .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(label).build(w, cx))
        .child(button)
}

pub(super) fn render_shortcuts_tab(
    view: &SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let messages = crate::chrome::i18n::Messages::current(cx);
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let scheme = view.state.hotkey_scheme;
    let key_font = if cfg!(target_os = "macos") { "Menlo" } else { MONO_FONT_FAMILY };
    let topic = view.topic(SettingsTab::Shortcuts);
    let categories = [
        ("Tabs", Topic::TabsAndPanes),
        ("Terminal", Topic::TerminalBindings),
        ("Navigation", Topic::TabsAndPanes),
        ("App", Topic::AppBindings),
        ("SFTP", Topic::SftpBindings),
    ];

    let mut root = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(24.0))
        .children((topic.shows(Topic::General) || scheme == HotkeyScheme::Disabled).then(|| section_block(
            &tokens,
            messages.text("settings.shortcuts.section.scheme"),
            setting_card(
                &tokens,
                vec![
                    setting_row(
                        &tokens,
                        messages.text("settings.shortcuts.scheme.label"),
                        Some(messages.text("settings.shortcuts.scheme.desc")),
                        render_select_dropdown(
                            "shortcuts-scheme",
                            view,
                            &tokens,
                            scheme.id(),
                            &[
                                ("disabled", messages.text("settings.shortcuts.scheme.disabled")),
                                ("mac", messages.text("settings.shortcuts.scheme.mac")),
                                ("pc", messages.text("settings.shortcuts.scheme.pc")),
                            ],
                            128.0,
                            |this, val, _, cx| {
                                this.cancel_shortcut_recording();
                                this.state.hotkey_scheme = HotkeyScheme::from_id(val.as_ref());
                                this.persist_settings(&*cx);
                                this.publish_shortcut_settings(cx);
                            },
                            cx,
                        ),
                    ).at_setting("shortcuts-scheme", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.shortcuts.disableTerminalFontZoom.label"),
                        Some(messages.text("settings.shortcuts.disableTerminalFontZoom.desc")),
                        render_toggle(
                            "shortcuts-disable-zoom",
                            &tokens,
                            view.state.disable_terminal_font_zoom,
                            |this, _, cx| {
                                this.state.disable_terminal_font_zoom =
                                    !this.state.disable_terminal_font_zoom;
                                this.persist_settings(&*cx);
                                this.publish_shortcut_settings(cx);
                            },
                            cx,
                        ),
                    ).at_setting("shortcuts-disable-terminal-font-zoom", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.shortcuts.shellOnlyTabNumberShortcuts.label"),
                        Some(messages.text("settings.shortcuts.shellOnlyTabNumberShortcuts.desc")),
                        render_toggle(
                            "shortcuts-shell-only-nums",
                            &tokens,
                            view.state.shell_only_tab_numbers,
                            |this, _, cx| {
                                this.state.shell_only_tab_numbers =
                                    !this.state.shell_only_tab_numbers;
                                this.persist_settings(&*cx);
                                crate::chrome::vault::HostListPreferences::set_shell_only_tab_numbers(this.state.shell_only_tab_numbers, cx);
                            },
                            cx,
                        ),
                    ).at_setting("shortcuts-shell-only-tab-numbers", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.shortcuts.showTabNumberBadges.label"),
                        Some(messages.text("settings.shortcuts.showTabNumberBadges.desc")),
                        render_toggle(
                            "shortcuts-show-badges",
                            &tokens,
                            view.state.show_tab_number_badges,
                            |this, _, cx| {
                                this.state.show_tab_number_badges =
                                    !this.state.show_tab_number_badges;
                                this.persist_settings(&*cx);
                                this.publish_shortcut_settings(cx);
                            },
                            cx,
                        ),
                    ).at_setting("shortcuts-show-tab-number-badges", view, cx),
                ],
            ),
        )));

    if scheme != HotkeyScheme::Disabled && topic != Topic::General {
        root = root.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(section_header(&tokens, messages.text("settings.shortcuts.section.custom")).at_setting("shortcuts-section-custom", view, cx))
                .child(
                    NcButton::new("shortcuts-reset-all", &ui)
                        .variant(NcButtonVariant::Ghost)
                        .size(NcButtonSize::Compact)
                        .height(px(36.0))
                        .min_width(px(90.0))
                        .icon(IconName::RotateCcw)
                        .icon_size(px(12.0))
                        .label(messages.text("settings.shortcuts.resetAll"))
                        .accessibility_label(messages.text("settings.shortcuts.resetAll"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(runtime) = this.settings_runtime.as_mut() {
                                if let Err(error) = runtime.reset_custom_shortcuts() {
                                    crate::chrome::overlays::toast_error(error.to_string(), None);
                                    return;
                                }
                            }
                            this.state.disabled_shortcut_ids_mac.clear();
                            this.state.disabled_shortcut_ids_pc.clear();
                            this.state.custom_shortcuts_mac.clear();
                            this.state.custom_shortcuts_pc.clear();
                            this.cancel_shortcut_recording();
                            this.publish_shortcut_settings(cx);
                            cx.notify();
                        })),
                ),
        );

        let settings = view.settings_runtime.as_ref().map(|runtime| runtime.settings());
        let app = resolve_shortcuts(settings, scheme, app_shortcut_defaults());
        let sftp = resolve_shortcuts(settings, scheme, sftp_shortcut_defaults());
        let mut conflicts = HashMap::new();
        let mac_shortcuts = cfg!(target_os = "macos") && scheme == HotkeyScheme::Mac;
        let action_name = |spec: &ShortcutRowSpec| {
            messages.lookup(&format!("settings.shortcuts.binding.{}", spec.id)).unwrap_or(spec.label)
        };
        if mac_shortcuts {
            for scope in [&app, &sftp] {
                for binding in scope.iter().filter(|b| b.customized) {
                    if binding.key.is_none() { continue; }
                    let Some(peer) = scope.iter().find(|b| {
                        b.customized && b.id != binding.id && b.key == binding.key
                    }) else { continue };
                    // Both dispatchers take the first exact key in their own catalog.
                    let winner = scope.iter().find(|b| b.key == binding.key).unwrap();
                    let name = |id| action_name(OFFICIAL_SHORTCUTS.iter().find(|row| row.id == id).unwrap());
                    let hint = messages.format("settings.shortcuts.conflict", &[
                        ("other", name(peer.id)), ("winner", name(winner.id)),
                    ]);
                    conflicts.insert((binding.id, binding.label), hint);
                }
            }
        }
        let primary: HashMap<_, _> = app.iter().chain(&sftp)
            .filter(|shortcut| shortcut.primary)
            .map(|shortcut| (shortcut.id, shortcut))
            .collect();
        for (cat, _) in categories.into_iter().filter(|(_, section)| topic.shows(*section)) {
            let rows: Vec<AnyElement> = OFFICIAL_SHORTCUTS
                .iter()
                .filter(|s| s.category == cat)
                .map(|spec| {
                    let target = view.state.recording_shortcut.as_ref()
                        .filter(|recording| recording.id == spec.id)
                        .map(|recording| recording.target);
                    let is_recording = target == Some(ShortcutRecordingTarget::Primary);
                    let current_key = primary.get(spec.id)
                        .filter(|binding| !binding.shadowed)
                        .map_or("Disabled", |binding| binding.label);
                    let special_suffix = special_suffix_for_binding(current_key);
                    let id = spec.id;
                    let action_label = action_name(spec);
                    let hover_border = tokens.primary.alpha(0.5);

                    // Primary and secondary bindings use the same inline editor.
                    // Keep the row mounted at the same height throughout recording.
                    let chord_button = |slot: ShortcutRecordingTarget, label: SharedString, width: f32| {
                        let editing = target == Some(slot);
                        let (selector, description) = match slot {
                            ShortcutRecordingTarget::Extra(index) => (
                                format!("shortcut-extra-{id}-{index}"),
                                format!("{} {} ({})", messages.text("settings.shortcuts.additional"), index + 1, action_label),
                            ),
                            _ => (format!("shortcut-pill-{id}"), action_label.to_string()),
                        };
                        let button = div()
                            .id(SharedString::from(selector.clone()))
                            .debug_selector(move || selector.clone())
                            .role(gpui_kit::Role::Button)
                            .aria_label(description)
                            .focusable().tab_index(0)
                            .cursor_pointer().min_w(px(width)).px(px(8.)).py(px(4.))
                            .line_height(px(16.)).text_center().font_family(key_font)
                            .font_weight(FontWeight::NORMAL).text_size(px(12.))
                            .text_color(tokens.foreground)
                            .rounded(px(3.)).border_1().border_color(tokens.border)
                            .when(editing, |el| el.border_color(tokens.primary).bg(tokens.primary.alpha(0.10)))
                            .when(!editing, |el| el.hover(move |s| s.border_color(hover_border)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.start_shortcut_recording(id, slot, window, cx);
                            }))
                            .child(label)
                            .test_support();
                        if editing && !cx.reduce_motion() {
                            div().child(button).with_animation(
                                SharedString::from(format!("shortcut-recording-{id}")),
                                Animation::new(std::time::Duration::from_secs(2)).repeat(),
                                |el, phase| el.opacity(0.75 + 0.25 * (phase * std::f32::consts::TAU).cos()),
                            ).into_any_element()
                        } else {
                            button.into_any_element()
                        }
                    };

                    let reset = shortcut_action(
                        format!("shortcut-reset-tip-{id}"),
                        messages.text("settings.shortcuts.resetToDefault"),
                        NcButton::new(
                            SharedString::from(format!("shortcut-reset-{id}")),
                            &ui,
                        )
                        .variant(NcButtonVariant::Ghost)
                        .size(NcButtonSize::IconXs)
                        .height(px(20.0))
                        .icon(IconName::RotateCcw)
                        .icon_size(px(12.0))
                        .accessibility_label(format!(
                            "{} ({})",
                            messages.text("settings.shortcuts.resetToDefault"),
                            action_label,
                        ))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.reset_shortcut_for_active_scheme(id, cx);
                        })),
                    );

                    let control: AnyElement = if let Some(suffix) = special_suffix {
                        // Official split modifier-prefix + non-editable suffix pill (`SettingsShortcutsTab.tsx:283-307`)
                        let prefix = current_key
                            .replacen(suffix, "", 1)
                            .trim()
                            .trim_end_matches('+')
                            .trim()
                            .to_string();
                        let prefix_display = if is_recording {
                            messages.text("settings.shortcuts.recording").to_string()
                        } else if prefix.is_empty() {
                            messages.text("settings.shortcuts.none").to_string()
                        } else {
                            prefix
                        };
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .child(chord_button(ShortcutRecordingTarget::Primary, prefix_display.into(), 60.))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(tokens.muted_foreground)
                                    .child("+"),
                            )
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(4.0)).line_height(px(16.))
                                    .rounded(px(3.))
                                    .border_1()
                                    .border_color(tokens.border)
                                    .bg(tokens.muted.alpha(0.30))
                                    .font_family(key_font)
                                    .text_size(px(12.))
                                    .text_color(tokens.muted_foreground)
                                    .child(suffix),
                            )
                            .child(div().ml(px(4.)).child(reset))
                            .into_any_element()
                    } else {
                        let chord = if is_recording {
                            messages.text("settings.shortcuts.recording").to_string()
                        } else if current_key.is_empty() || current_key == "Disabled" {
                            messages.text("settings.shortcuts.scheme.disabled").to_string()
                        } else {
                            current_key.to_owned()
                        };
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(chord_button(ShortcutRecordingTarget::Primary, chord.into(), 80.))
                            .child(
                                shortcut_action(
                                    format!("shortcut-toggle-tip-{id}"),
                                    messages.text("settings.shortcuts.setDisabled"),
                                    NcButton::new(
                                        SharedString::from(format!("shortcut-toggle-{id}")),
                                        &ui,
                                    )
                                    .variant(NcButtonVariant::Ghost)
                                    .size(NcButtonSize::IconXs)
                                    .height(px(20.0))
                                    .icon(IconName::CircleSlash)
                                    .icon_size(px(12.0))
                                    .accessibility_label(format!("{} ({})", messages.text("settings.shortcuts.setDisabled"), action_label))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let disabled_set =
                                            if this.state.hotkey_scheme == HotkeyScheme::Mac {
                                                &mut this.state.disabled_shortcut_ids_mac
                                            } else {
                                                &mut this.state.disabled_shortcut_ids_pc
                                            };
                                        disabled_set.insert(id);
                                        this.cancel_shortcut_recording();
                                        this.persist_settings(&*cx);
                                        this.publish_shortcut_settings(cx);
                                        cx.notify();
                                    })),
                                ),
                            )
                            .child(
                                shortcut_action(
                                    format!("shortcut-add-tip-{id}"),
                                    messages.text("settings.shortcuts.addExtra"),
                                    NcButton::new(SharedString::from(format!("shortcut-add-{id}")), &ui)
                                        .variant(NcButtonVariant::Ghost)
                                        .size(if target == Some(ShortcutRecordingTarget::NewExtra) {
                                            NcButtonSize::Compact
                                        } else {
                                            NcButtonSize::IconXs
                                        })
                                        .height(px(20.0))
                                        .accessibility_label(format!("{} ({})", messages.text("settings.shortcuts.addExtra"), action_label))
                                        .content(if target == Some(ShortcutRecordingTarget::NewExtra) {
                                            div().px(px(4.0)).font_family(key_font).text_size(px(12.0))
                                                .text_color(tokens.primary).child(messages.text("settings.shortcuts.recording")).into_any_element()
                                        } else {
                                            Icon::new(IconName::Plus).size(px(12.0)).into_any_element()
                                        })
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.start_shortcut_recording(id, ShortcutRecordingTarget::NewExtra, window, cx);
                                        })),
                                ),
                            )
                            .child(reset)
                            .into_any_element()
                    };

                    let warning = |slot: ShortcutRecordingTarget, chord: &str| {
                        if target == Some(slot) { return None; }
                        let hint = conflicts.get(&(id, chord))?;
                        let suffix = match slot {
                            ShortcutRecordingTarget::Extra(index) => format!("-{index}"),
                            _ => String::new(),
                        };
                        Some(div().w_full().flex().items_center().gap(px(12.0)).px(px(16.))
                            .pb(px(8.0))
                            .child(div().flex_1().min_w_0().text_size(px(12.0))
                                .text_color(tokens.destructive).child(hint.clone()))
                            .child(NcButton::new(SharedString::from(format!("shortcut-rerecord-{id}{suffix}")), &ui)
                                .variant(NcButtonVariant::Outline).size(NcButtonSize::Compact)
                                .label(messages.text("settings.shortcuts.rerecord"))
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.start_shortcut_recording(id, slot, window, cx);
                                }))))
                    };
                    let main = div().w_full().flex().items_center().justify_between().px(px(16.))
                        .py(px(8.)).gap(px(8.))
                        .child(div().flex_1().min_w_0().text_size(px(14.)).line_height(px(20.))
                            .font_weight(FontWeight::NORMAL).text_color(tokens.foreground).child(action_label))
                        .child(div().flex_shrink_0().child(control));
                    div().child(main)
                        .children(primary.get(id).and_then(|b| warning(ShortcutRecordingTarget::Primary, b.label)))
                        .children(view.shortcut_extras(id).iter().enumerate().filter_map(|(index, extra)| {
                            if visible_extra_chord(extra.pc.as_deref()).is_none() && visible_extra_chord(extra.mac.as_deref()).is_none() {
                                return None;
                            }
                            let is_recording = target == Some(ShortcutRecordingTarget::Extra(index));
                            let label = if is_recording {
                                SharedString::from(messages.text("settings.shortcuts.recording"))
                            } else {
                                let chord = if scheme == HotkeyScheme::Mac { extra.mac.as_deref() } else { extra.pc.as_deref() };
                                SharedString::from(visible_extra_chord(chord).unwrap_or_else(|| messages.text("settings.shortcuts.none")))
                            };
                            let hint = warning(ShortcutRecordingTarget::Extra(index), &label);
                            Some(div().child(
                                div()
                                    .w_full().flex().items_center().justify_between()
                                    .px(px(16.0)).py(px(8.0)).bg(tokens.muted.alpha(0.20))
                                    .child(div().pl(px(16.0)).text_size(px(12.0))
                                        .text_color(tokens.muted_foreground).child(messages.text("settings.shortcuts.additional")))
                                    .child(
                                        div().flex().items_center().gap(px(8.0))
                                            .child(chord_button(ShortcutRecordingTarget::Extra(index), label, 80.))
                                            .child(
                                                shortcut_action(
                                                    format!("shortcut-remove-tip-{id}-{index}"),
                                                    messages.text("settings.shortcuts.removeExtra"),
                                                    NcButton::new(SharedString::from(format!("shortcut-remove-{id}-{index}")), &ui)
                                                        .variant(NcButtonVariant::Ghost)
                                                        .size(NcButtonSize::IconXs)
                                                        .height(px(20.0)).icon(IconName::X).icon_size(px(12.0))
                                                        .accessibility_label(format!("{} {} ({})", messages.text("settings.shortcuts.removeExtra"), index + 1, action_label))
                                                        .on_click(cx.listener(move |this, _, _, cx| this.remove_shortcut_extra(id, index, cx))),
                                                ),
                                            ),
                                    ),
                            ).children(hint))
                        }))
                        .into_any_element()
                })
                .collect();

            root = root.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.muted_foreground)
                            .line_height(px(16.)).child(messages.lookup(&format!("settings.shortcuts.category.{}", cat.to_ascii_lowercase())).unwrap_or(cat)),
                    )
                    .child(div().w_full().flex().flex_col().rounded(px(10.)).border_1()
                        .border_color(tokens.border).bg(tokens.card)
                        .children(rows.into_iter().enumerate().map(|(i,row)| div().w_full()
                            .when(i > 0, |el| el.border_t_1().border_color(tokens.border)).child(row)))),
            );
        }
    }

    root
}

pub(in crate::chrome::settings) fn render_terminal_theme_modal(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    if view.active_tab != SettingsTab::Terminal
        || view.state.follow_app_terminal_theme
        || !view.state.terminal_theme_picker_open
    {
        return None;
    }
    use netcatty_domain::appearance::TerminalThemeType;
    let (mode, kind) = match view.state.terminal_theme_filter {
        TerminalThemeFilter::Dark => (ResolvedThemeMode::Dark, TerminalThemeType::Dark),
        TerminalThemeFilter::Light => (ResolvedThemeMode::Light, TerminalThemeType::Light),
        TerminalThemeFilter::All => return None,
    };
    let store = view.appearance.read(cx);
    let tokens = view.tokens(cx).security_surface();
    let messages = crate::chrome::i18n::Messages::current(cx);
    let props = crate::theme::ThemeListProps {
        selected_theme_id: store.manual_preview_theme(mode, cx).id,
        filter_type: Some(kind),
        custom_themes: store.custom_themes().to_vec(),
        ..Default::default()
    };
    let select = std::rc::Rc::new(view_value_cb(cx, move |this, id: String, _, cx| {
        this.appearance
            .update(cx, |store, cx| store.select_manual_theme(mode, id, cx));
        this.state.terminal_theme_picker_open = false;
        this.persist_settings(cx);
        cx.notify();
    }));
    let list_state = window.use_keyed_state(
        SharedString::from(format!("settings-terminal-themes-list-{kind:?}")),
        cx,
        |_, _| crate::theme::theme_list::ThemeListVirtualState::new(),
    );
    let theme_list = list_state.update(cx, |scroll_state, _| {
        crate::theme::render_theme_list(
            "settings-terminal-themes",
            &tokens,
            &props,
            scroll_state,
            select,
            None,
            None,
            messages,
        )
    });
    let close =
        |this: &mut SettingsWindowView, _: &mut Window, cx: &mut Context<SettingsWindowView>| {
            this.state.terminal_theme_picker_open = false;
            cx.notify();
        };
    let dialog = div()
        .id("terminal-theme-dialog")
        .debug_selector(|| "terminal-theme-dialog".into())
        .role(Role::Dialog)
        .aria_label(messages.text("settings.terminal.themeModal.title"))
        .w(window.viewport_size().width.min(px(480.0)))
        .h((window.viewport_size().height - px(32.0))
            .max(px(100.0))
            .min(px(600.0)))
        .flex()
        .flex_col()
        .bg(tokens.background)
        .border_1()
        .border_color(tokens.border)
        .rounded(px(16.0))
        .shadow_2xl()
        .overflow_hidden()
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(20.0))
                .py(px(12.0))
                .border_b_1()
                .border_color(tokens.border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .child(
                            div()
                                .size(px(32.))
                                .rounded(px(8.))
                                .bg(tokens.primary.alpha(0.1))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    Icon::new(IconName::Palette)
                                        .size(px(16.0))
                                        .text_color(tokens.primary),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(messages.text("settings.terminal.themeModal.title")),
                        ),
                )
                .child(
                    div()
                        .id("terminal-theme-dismiss")
                        .debug_selector(|| "terminal-theme-dismiss".into())
                        .role(Role::Button)
                        .aria_label(messages.text("common.close"))
                        .focusable()
                        .tab_index(0)
                        .size(px(32.))
                        .rounded(px(8.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_color(tokens.muted_foreground)
                        .hover({
                            let (bg, fg) = (tokens.muted, tokens.foreground);
                            move |style| style.bg(bg).text_color(fg)
                        })
                        .focus_visible({
                            let ring = tokens.ring;
                            move |style| style.border_1().border_color(ring)
                        })
                        .child(Icon::new(IconName::X).size(px(16.)))
                        .on_click(cx.listener(move |this, _, w, cx| close(this, w, cx))),
                ),
        )
        .child(
            div()
                .id("terminal-theme-list-scroll")
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .p(px(16.0))
                .child(theme_list),
        )
        .child(
            div()
                .flex()
                .justify_end()
                .px(px(20.0))
                .py(px(12.0))
                .bg(tokens.muted.alpha(0.2))
                .border_t_1()
                .border_color(tokens.border)
                .child(
                    NcButton::new("terminal-theme-cancel", &to_ui_tokens(&tokens))
                        .accessibility_label(messages.text("common.cancel"))
                        .label(messages.text("common.cancel"))
                        .variant(NcButtonVariant::Ghost)
                        .on_click(cx.listener(move |this, _, w, cx| close(this, w, cx))),
                ),
        );
    Some(
        div()
            .id("terminal-theme-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(black().alpha(0.6))
            .on_click(cx.listener(move |this, _, window, cx| close(this, window, cx)))
            .child(dialog)
            .into_any_element(),
    )
}

impl SettingsWindowView {
    pub(super) fn open_settings_theme_editor(&mut self, new: bool, cx: &mut Context<Self>) {
        let store = self.appearance.read(cx);
        let selected = store.manual_preview_theme(store.resolved_mode(), cx);
        let theme = crate::theme::renderer_to_domain_theme(&selected);
        self.state.custom_theme_editor = Some(if new {
            crate::theme::CustomThemeModalState::open_new_from_base(
                &theme,
                chrono::Utc::now().timestamp_millis(),
            )
        } else {
            crate::theme::CustomThemeModalState::open_edit(&theme)
        });

        self.state.theme_import_error = None;
    }

    pub(super) fn delete_settings_theme(&mut self, id: &str, cx: &mut Context<Self>) {
        let outcome = self.appearance.update(cx, |store, cx| {
            let mode = store.resolved_mode();
            let fallback = netcatty_domain::appearance::get_terminal_theme_for_ui_theme(
                store.active_palette_id(),
                Some(
                    netcatty_domain::appearance::TerminalThemeType::from_is_dark(
                        mode == ResolvedThemeMode::Dark,
                    ),
                ),
            )
            .unwrap_or("netcatty-dark");
            store.delete_custom_theme(id, cx)?;
            store.select_manual_theme(mode, fallback.to_owned(), cx);
            Ok::<(), String>(())
        });
        if let Err(error) = outcome {
            crate::chrome::overlays::toast_error(error.clone(), None);
            self.state.theme_import_error = Some(error);
            cx.notify();
            return;
        }
        self.state.custom_theme_editor = None;
        self.persist_settings(cx);
        cx.notify();
    }

    pub(super) fn import_settings_terminal_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state.theme_import_error = None;
        let m = crate::chrome::i18n::Messages::current(cx);
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(m.text("terminal.customTheme.import").into()),
        });
        let mode = self.appearance.read(cx).resolved_mode();
        let view = cx.entity().downgrade();
        window
            .spawn(cx, async move |cx| {
                let Ok(Ok(Some(files))) = picker.await else {
                    return;
                };
                let Some(path) = files.into_iter().next() else {
                    return;
                };
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let name = crate::theme::terminal_appearance::itermcolors_import_name(&path);
                        let xml = crate::theme::terminal_appearance::read_itermcolors(&path).map_err(|err| err.to_string())?;
                        Ok::<_, String>(netcatty_domain::appearance::parse_itermcolors(&xml, name))
                    })
                    .await;
                let _ = view.update_in(cx, |this, window, cx| {
                    match result {
                        Ok(None) => {
                            let _response = window.prompt(
                                gpui_kit::PromptLevel::Warning,
                                m.text("terminal.customTheme.importError"),
                                None,
                                &["OK"],
                                cx,
                            );
                        }
                        Ok(Some(theme)) => {
                            let id = theme.id.clone();
                            let result = this.appearance.update(cx, |store, cx| {
                                store.add_custom_theme(theme, cx)?;
                                store.select_manual_theme(mode, id, cx);
                                Ok::<(), String>(())
                            });
                            if let Err(error) = result {
                                this.state.theme_import_error = Some(error)
                            } else {
                                this.persist_settings(cx)
                            }
                        }
                        Err(err) => this.state.theme_import_error = Some(err),
                    }
                    cx.notify();
                });
            })
            .detach();
    }


}

pub(in crate::chrome::settings) fn render_settings_custom_theme(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    if view.active_tab != SettingsTab::Terminal || view.state.follow_app_terminal_theme {
        return None;
    }
    let editor = view.state.custom_theme_editor.as_ref()?;
    let tokens = view.tokens(cx);
    let on_action = std::rc::Rc::new(view_value_cb(cx, |this, action, _, cx| {
        use crate::theme::CustomThemeModalAction as Action;
        let Some(editor) = this.state.custom_theme_editor.as_mut() else {
            return;
        };
        match action {
            Action::UpdateName(name) => editor.update_name(name),
            Action::ToggleType => editor.toggle_type(),
            Action::ToggleForegroundIntense(on) => editor.set_foreground_intense_enabled(on),
            Action::PickColor(field, value) => {
                editor.set_color(field, &value);
            }
            Action::Save => {
                let theme = editor.editing_theme.clone();
                let id = theme.id.clone();
                let new = editor.is_new;
                let original = editor.original_theme.clone();
                let result = this.appearance.update(cx, |store, cx| {
                    if new {
                        store.add_custom_theme(theme, cx)
                    } else {
                        store.save_edited_custom_theme(&original, theme, cx)
                    }?;
                    store.select_manual_theme(store.resolved_mode(), id, cx);
                    Ok::<(), String>(())
                });
                if let Err(error) = result {
                    editor.error = Some(error.clone());
                    this.state.theme_import_error = Some(error.clone());
                    crate::chrome::overlays::toast_error(error, None);
                    cx.notify();
                    return;
                }
                this.state.custom_theme_editor = None;
                this.persist_settings(cx);
            }
            Action::Delete(id) => this.delete_settings_theme(&id, cx),
            Action::Cancel => this.state.custom_theme_editor = None,
        }
        cx.notify();
    }));
    Some(crate::theme::render_custom_theme_modal(
        &tokens, editor, on_action, window, cx,
    ))
}
