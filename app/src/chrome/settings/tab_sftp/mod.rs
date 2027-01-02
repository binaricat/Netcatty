//! Settings -> SFTP, External Editor & File Associations tab
//! (`SettingsFileAssociationsTab.tsx` + `ExternalEditorSettingsSection.tsx`).

use crate::chrome::settings::sidebar_search::SearchTarget as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_forms::{NcInput, NcInputSize};
use netcatty_ui::prelude::*;

use crate::chrome::settings::sections::{
    render_select_dropdown, render_stepper,
    render_toggle, setting_card, setting_row,
};
use crate::chrome::settings::{
    LocalSftpAssociation, SettingsTab, SettingsWindowView, Topic, detect_installed_editor, normalize_extension,
};
use crate::ui_bridge::{UiInputRegistry, to_ui_tokens};

// The first column is also the key in existing GPUI settings profiles.
const SSH_IDLE_PRESETS: [(&str, &str, u64); 5] = [
    ("1 minute", "settings.ssh.transportIdleTtl.1m", 60_000),
    ("5 minutes", "settings.ssh.transportIdleTtl.5m", 300_000),
    ("15 minutes", "settings.ssh.transportIdleTtl.15m", 900_000),
    ("30 minutes", "settings.ssh.transportIdleTtl.30m", 1_800_000),
    ("Never", "settings.ssh.transportIdleTtl.never", 0),
];

pub(super) fn saved_ssh_idle_preset(
    settings: &netcatty_domain::models::AppSettings,
) -> (&'static str, &'static str, u64) {
    let saved = settings.extras.get("sftpExtras")
        .and_then(|prefs| prefs.get("idleTtl"))
        .and_then(serde_json::Value::as_str);
    SSH_IDLE_PRESETS.iter().copied()
        .find(|(key, _, _)| Some(*key) == saved)
        .unwrap_or(SSH_IDLE_PRESETS[1])
}

pub(crate) fn apply_ssh_idle_ttl(settings: &netcatty_domain::models::AppSettings, cx: &App) {
    use crate::tokio_bridge::TokioRuntime;

    if cx.has_global::<TokioRuntime>() {
        let runtime = TokioRuntime::handle(cx);
        // Positive TTLs on already parked transports need a new Tokio timer.
        let _guard = runtime.enter();
        let (_, _, millis) = saved_ssh_idle_preset(settings);
        netcatty_transport::ssh::pool::global_ssh_pool().set_default_idle_ttl_ms(millis);
    }
}

#[derive(Default)]
struct EditorDetectCache {
    results: std::collections::HashMap<String, Option<String>>,
    in_flight: std::collections::HashSet<String>,
    generation: u64,
}

fn section_block(
    tokens: &crate::theme::NetcattyTokens,
    title: impl Into<SharedString>,
    body: impl IntoElement,
) -> Div {
    div().w_full().flex().flex_col().gap(px(12.))
        .child(div().text_size(px(14.)).line_height(px(20.))
            .font_weight(FontWeight::SEMIBOLD).text_color(tokens.foreground)
            .child(title.into()))
        .child(body)
}

// The section heading already names the select, so only show its help text in the card.
fn preference_row(
    tokens: &crate::theme::NetcattyTokens,
    label: Option<&str>,
    description: &str,
    control: impl IntoElement,
) -> Div {
    div().w_full().flex().items_center().justify_between().gap(px(16.)).py(px(12.))
        .child(div().min_w_0().flex_1().flex().flex_col().gap(px(2.))
            .when_some(label, |row, label| row.child(div().text_size(px(14.)).line_height(px(20.))
                .font_weight(FontWeight::MEDIUM).text_color(tokens.foreground).child(label.to_owned())))
            .child(div().text_size(px(12.)).line_height(px(16.))
                .text_color(tokens.muted_foreground).child(description.to_owned())))
        .child(div().flex_shrink_0().child(control))
}

pub(super) fn render_sftp_tab(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let topic = view.topic(SettingsTab::Sftp);
    let messages = crate::chrome::i18n::Messages::current(cx);
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);

    let editor_bin_state = UiInputRegistry::ensure(
        "settings.sftp.external_editor.bin",
        &view.state.sftp_external_editor.binary_path,
        messages.text("settings.externalEditor.executablePath.placeholder"),
        window,
        &mut *cx,
    );
    let editor_args_state = UiInputRegistry::ensure(
        "settings.sftp.external_editor.args",
        &view.state.sftp_external_editor.args,
        "{sshUri}",
        window,
        &mut *cx,
    );
    let assoc_ext_state = UiInputRegistry::ensure(
        "settings.sftp.assoc.ext",
        "",
        ".yaml",
        window,
        &mut *cx,
    );
    let assoc_opener_state = UiInputRegistry::ensure(
        "settings.sftp.assoc.opener",
        "",
        messages.text("sftp.opener.builtInEditor"),
        window,
        &mut *cx,
    );

    let editor_cache = window.use_keyed_state("settings.sftp.editor_detect_cache", cx, |_, _| {
        EditorDetectCache::default()
    });
    let editor_preset = view.state.sftp_external_editor.preset.clone();
    let custom_bin_trimmed = view.state.sftp_external_editor.binary_path.trim();
    let (detected_editor_path, editor_probing) =
        if cfg!(test) || !crate::chrome::settings::is_probeable_editor_preset(&editor_preset) {
            (None, false)
        } else if let Some(cached) = editor_cache.read(cx).results.get(&editor_preset).cloned() {
            (cached, false)
        } else {
            if !editor_cache.read(cx).in_flight.contains(&editor_preset) {
                let preset_for_bg = editor_preset.clone();
                let preset_for_ui = editor_preset.clone();
                let cache_for_ui = editor_cache.clone();
                let generation = editor_cache.update(cx, |cache, _| {
                    cache.in_flight.insert(editor_preset.clone());
                    cache.generation
                });
                let probe = cx
                    .background_executor()
                    .spawn(async move { detect_installed_editor(&preset_for_bg) });
                cx.spawn(async move |this, cx| {
                    let detected = probe.await;
                    let _ = this.update(cx, |_, cx| {
                        cache_for_ui.update(cx, |cache, _| {
                            if cache.generation == generation {
                                cache.in_flight.remove(&preset_for_ui);
                                cache.results.insert(preset_for_ui, detected);
                            }
                        });
                        cx.notify();
                    });
                })
                .detach();
            }
            (None, true)
        };
    let bridge_rule = bridge::state(window, cx);
    let refresh_rule = bridge_rule.clone();
    let refresh_editor_cache = editor_cache.clone();
    let editor_found = !custom_bin_trimmed.is_empty() || detected_editor_path.is_some();
    let editor_status_badge = if !custom_bin_trimmed.is_empty() {
        messages.text("settings.externalEditor.status.configured")
    } else if detected_editor_path.is_some() {
        messages.text("settings.externalEditor.status.detected")
    } else {
        messages.text("settings.externalEditor.status.notFound")
    };
    let hint = detected_editor_path.as_deref().unwrap_or_else(|| messages.text("settings.externalEditor.executablePath.placeholder"));
    if editor_bin_state.read(cx).presentation().placeholder().as_ref() != hint {
        editor_bin_state.update(cx, |field, cx| field.set_placeholder(hint.to_owned(), window, cx));
    }
    let terminal_requests_enabled = view.state.sftp_external_editor.terminal_requests_enabled;
    let bridge_mode = view.state.sftp_external_editor.connection_mode == "bridge";


    let root = div()
        .capture_key_down(cx.listener(|v, e: &KeyDownEvent, w, cx| {
            if matches!(e.keystroke.key.as_str(), "enter" | "space") && !e.is_held
                && e.keystroke.modifiers == Default::default() {
                let editor = v.select_trigger("sftp-editor-edit", cx).is_focused(w);
                if editor || v.select_trigger("sftp-assoc-toggle", cx).is_focused(w) {
                    v.open_sftp_dialog(editor, w, cx);
                    w.prevent_default();
                    cx.stop_propagation();
                }
            }
        }))
        .w_full()
        .flex()
        .flex_col()
        .gap(px(24.0))
        // Double-click behavior
        .children(topic.shows(Topic::Browsing).then(|| section_block(
            &tokens,
            messages.text("settings.sftp.doubleClickBehavior"),
            setting_card(
                &tokens,
                vec![super::keyboard::settings_anchor(
                    div().id("sftp-double-click-row").child(preference_row(
                    &tokens,
                    None,
                    messages.text("settings.sftp.doubleClickBehavior.desc"),
                    render_select_dropdown(
                        "sftp-double-click",
                        view,
                        &tokens,
                        view.state.sftp_double_click,
                        &[
                            ("Open file", messages.text("settings.sftp.doubleClickBehavior.open")),
                            (
                                "Transfer file",
                                messages.text("settings.sftp.doubleClickBehavior.transfer"),
                            ),
                        ],
                        192.0,
                        |this, chosen, _, cx| {
                            this.state.sftp_double_click = if chosen.as_ref() == "Transfer file" {
                                "Transfer file"
                            } else {
                                "Open file"
                            };
                            this.persist_settings(&*cx);
                        },
                        cx,
                    ),
                )),
                    "sftp-double-click", view.select_trigger("sftp-double-click", cx), view, &tokens, cx,
                )],
            ),
        )))
        // Default View Mode
        .children(topic.shows(Topic::Browsing).then(|| section_block(
            &tokens,
            messages.text("settings.sftp.defaultViewMode"),
            setting_card(
                &tokens,
                vec![super::keyboard::settings_anchor(
                    div().id("sftp-default-view-mode-row").child(preference_row(
                    &tokens,
                    None,
                    messages.text("settings.sftp.defaultViewMode.desc"),
                    render_select_dropdown(
                        "sftp-view-mode",
                        view,
                        &tokens,
                        view.state.sftp_default_view,
                        &[
                            ("List View", messages.text("settings.sftp.defaultViewMode.list")),
                            ("Tree View", messages.text("settings.sftp.defaultViewMode.tree")),
                        ],
                        192.0,
                        |this, chosen, _, cx| {
                            this.state.sftp_default_view = if chosen.as_ref() == "Tree View" {
                                "Tree View"
                            } else {
                                "List View"
                            };
                            this.persist_settings(&*cx);
                        },
                        cx,
                    ),
                )),
                    "sftp-default-view-mode", view.select_trigger("sftp-view-mode", cx), view, &tokens, cx,
                )],
            ),
        )))
        // Tree view folder double-click
        .children(topic.shows(Topic::Browsing).then(|| section_block(
            &tokens,
            messages.text("settings.sftp.treeFolderDoubleClick"),
            setting_card(
                &tokens,
                vec![super::keyboard::settings_anchor(
                    div().id("sftp-tree-folder-double-click-row").child(preference_row(
                    &tokens,
                    None,
                    messages.text("settings.sftp.treeFolderDoubleClick.desc"),
                    render_select_dropdown(
                        "sftp-tree-folder",
                        view,
                        &tokens,
                        view.state.sftp_tree_folder_double_click,
                        &[
                            (
                                "Enter directory",
                                messages.text("settings.sftp.treeFolderDoubleClick.navigate"),
                            ),
                            (
                                "Expand / collapse",
                                messages.text("settings.sftp.treeFolderDoubleClick.expand"),
                            ),
                        ],
                        224.0,
                        |this, chosen, _, cx| {
                            this.state.sftp_tree_folder_double_click =
                                if chosen.as_ref() == "Expand / collapse" {
                                    "Expand / collapse"
                                } else {
                                    "Enter directory"
                                };
                            this.persist_settings(&*cx);
                        },
                        cx,
                    ),
                )),
                    "sftp-tree-folder-double-click", view.select_trigger("sftp-tree-folder", cx), view, &tokens, cx,
                )],
            ),
        )))
        // Show hidden files
        .children(topic.shows(Topic::Browsing).then(|| section_block(
            &tokens,
            messages.text("settings.sftp.showHiddenFiles"),
            setting_card(
                &tokens,
                vec![preference_row(
                    &tokens,
                    Some(messages.text("settings.sftp.showHiddenFiles.enable")),
                    messages.text("settings.sftp.showHiddenFiles.enableDesc"),
                    render_toggle(
                        "sftp-show-hidden",
                        &tokens,
                        view.state.sftp_show_hidden,
                        |this, _, cx| {
                            this.state.sftp_show_hidden = !this.state.sftp_show_hidden;
                            this.persist_settings(&*cx);
                        },
                        cx,
                    ),
                ).into_any_element()],
            ),
        ).at_setting("sftp-show-hidden-files", view, cx)))
        // Auto-sync to remote
        .children(topic.shows(Topic::Transfers).then(|| section_block(
            &tokens,
            messages.text("settings.sftp.autoSync"),
            setting_card(
                &tokens,
                vec![preference_row(
                    &tokens,
                    Some(messages.text("settings.sftp.autoSync.enable")),
                    messages.text("settings.sftp.autoSync.enableDesc"),
                    render_toggle(
                        "sftp-auto-sync",
                        &tokens,
                        view.state.sftp_auto_sync,
                        |this, _, cx| {
                            this.state.sftp_auto_sync = !this.state.sftp_auto_sync;
                            this.persist_settings(&*cx);
                        },
                        cx,
                    ),
                ).into_any_element()],
            ),
        ).at_setting("sftp-auto-sync", view, cx)))
        // Folder Compression Transfer
        .children(topic.shows(Topic::Transfers).then(|| section_block(
            &tokens,
            messages.text("settings.sftp.compressedUpload"),
            setting_card(
                &tokens,
                vec![preference_row(
                    &tokens,
                    Some(messages.text("settings.sftp.compressedUpload.enable")),
                    messages.text("settings.sftp.compressedUpload.enableDesc"),
                    render_toggle(
                        "sftp-compressed-upload",
                        &tokens,
                        view.state.sftp_compressed_upload,
                        |this, _, cx| {
                            this.state.sftp_compressed_upload =
                                !this.state.sftp_compressed_upload;
                            this.persist_settings(&*cx);
                        },
                        cx,
                    ),
                ).into_any_element()],
            ),
        ).at_setting("sftp-compressed-upload", view, cx)))
        .children(topic.shows(Topic::Transfers).then(|| download_location::section(view, messages, cx)))
        // Packed downloads
        .children(topic.shows(Topic::Transfers).then(|| section_block(
            &tokens,
            messages.text("settings.sftp.packedDownload"),
            setting_card(
                &tokens,
                vec![setting_row(
                    &tokens,
                    messages.text("settings.sftp.packedDownload.enable"),
                    Some(messages.text("settings.sftp.packedDownload.enableDesc")),
                    render_toggle(
                        "sftp-packed-download",
                        &tokens,
                        view.state.sftp_packed_download,
                        |this, _, cx| {
                            this.state.sftp_packed_download = !this.state.sftp_packed_download;
                            this.persist_settings(&*cx);
                        },
                        cx,
                    ),
                ).at_setting("sftp-packed-download", view, cx)],
            ),
        )))
        // Follow terminal directory
        .children(topic.shows(Topic::Browsing).then(|| section_block(
            &tokens,
            messages.text("settings.sftp.followTerminalCwd"),
            setting_card(
                &tokens,
                vec![setting_row(
                    &tokens,
                    messages.text("settings.sftp.followTerminalCwd.enable"),
                    Some(messages.text("settings.sftp.followTerminalCwd.enableDesc")),
                    render_toggle(
                        "sftp-follow-cwd",
                        &tokens,
                        view.state.sftp_follow_cwd,
                        |this, _, cx| {
                            this.state.sftp_follow_cwd = !this.state.sftp_follow_cwd;
                            this.persist_settings(&*cx);
                        },
                        cx,
                    ),
                ).at_setting("sftp-follow-terminal-cwd", view, cx)],
            ),
        )))
        // Auto-open sidebar on connect
        .children(topic.shows(Topic::Browsing).then(|| section_block(
            &tokens,
            messages.text("settings.sftp.autoOpenSidebar"),
            setting_card(
                &tokens,
                vec![setting_row(
                    &tokens,
                    messages.text("settings.sftp.autoOpenSidebar.enable"),
                    Some(messages.text("settings.sftp.autoOpenSidebar.enableDesc")),
                    render_toggle(
                        "sftp-auto-open",
                        &tokens,
                        view.state.sftp_auto_open_sidebar,
                        |this, _, cx| {
                            this.state.sftp_auto_open_sidebar =
                                !this.state.sftp_auto_open_sidebar;
                            this.persist_settings(&*cx);
                        },
                        cx,
                    ),
                ).at_setting("sftp-auto-open-sidebar", view, cx)],
            ),
        )))
        // Transfer Concurrency
        .children(topic.shows(Topic::Transfers).then(|| section_block(
            &tokens,
            messages.text("settings.sftp.transferConcurrency"),
            setting_card(
                &tokens,
                vec![
                    setting_row(
                        &tokens,
                        messages.text("settings.sftp.transferConcurrency"),
                        Some(messages.text("settings.sftp.transferConcurrency.desc")),
                        render_stepper(
                            "sftp-concurrency",
                            &tokens,
                            format!("{}", view.state.sftp_transfer_concurrency),
                            |this, _, cx| {
                                this.state.sftp_transfer_concurrency =
                                    this.state.sftp_transfer_concurrency.saturating_sub(1).max(1);
                                this.persist_settings(&*cx);
                            },
                            |this, _, cx| {
                                this.state.sftp_transfer_concurrency =
                                    (this.state.sftp_transfer_concurrency + 1).min(16);
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("sftp-transfer-concurrency", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.sftp.skipUnchanged.enable"),
                        Some(messages.text("settings.sftp.skipUnchanged.enableDesc")),
                        render_toggle(
                            "sftp-skip-unchanged",
                            &tokens,
                            view.state.sftp_skip_unchanged,
                            |this, _, cx| {
                                this.state.sftp_skip_unchanged = !this.state.sftp_skip_unchanged;
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("sftp-skip-unchanged", view, cx),
                    super::keyboard::settings_anchor(
                        div().id("ssh-connection-keep-alive").child(
                            setting_row(
                                &tokens,
                                messages.text("settings.ssh.transportIdleTtl"),
                                Some(messages.text("settings.ssh.transportIdleTtl.desc")),
                                render_select_dropdown(
                                    "sftp-idle-ttl",
                                    view,
                                    &tokens,
                                    view.state.sftp_idle_ttl,
                                    &SSH_IDLE_PRESETS.map(|(key, message, _)| (key, messages.text(message))),
                                    150.0,
                                    |this, chosen, _, cx| {
                                        if let Some((key, _, _)) = SSH_IDLE_PRESETS.iter()
                                            .find(|(key, _, _)| *key == chosen.as_ref())
                                        {
                                            this.state.sftp_idle_ttl = *key;
                                            this.persist_settings(cx);
                                        }
                                    },
                                    cx,
                                ),
                            ),
                        ),
                        "sftp-transport-idle-ttl",
                        view.select_trigger("sftp-idle-ttl", cx),
                        view,
                        &tokens,
                        cx,
                    ),
                ],
            ),
        )))
        // External Editor (`ExternalEditorSettingsSection.tsx`)
        .children(topic.shows(Topic::Editor).then(|| section_block(
            &tokens,
            messages.text("settings.externalEditor.title"),
            div().w_full().flex().flex_col().gap(px(6.)).child(
                div().text_size(px(12.)).line_height(px(16.)).text_color(tokens.muted_foreground)
                    .child(messages.text("settings.externalEditor.desc"))
            ).child(div().w_full().px(px(16.)).rounded(px(RADIUS_LG)).border_1()
                .border_color(tokens.border).bg(tokens.card).flex().flex_col().children(
                vec![
                    setting_row(
                        &tokens,
                        messages.text("settings.externalEditor.preferredEditor"),
                        Some(messages.text("settings.externalEditor.preferredEditor.desc")),
                        render_select_dropdown(
                            "sftp-external-editor-preset",
                            view,
                            &tokens,
                            editor_preset.clone(),
                            &[
                                ("Zed", "Zed"),
                                ("VS Code", "VS Code"),
                                ("Cursor", "Cursor"),
                                ("Windsurf", "Windsurf"),
                                ("Custom", "Custom Editor"),
                            ],
                            192.0,
                            |this, val, w, cx| {
                                this.state.sftp_external_editor.switch_preset(val.as_ref());
                                UiInputRegistry::set_value("settings.sftp.external_editor.bin", &this.state.sftp_external_editor.binary_path, w, cx);
                                UiInputRegistry::set_value("settings.sftp.external_editor.args", &this.state.sftp_external_editor.args, w, cx);
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("external-editor-default", view, cx),
                    div().w_full().border_t_1().border_color(tokens.border.alpha(0.6))
                        .py(px(12.)).flex().flex_col().gap(px(8.))
                        .child(div().flex().items_center().justify_between().gap(px(12.))
                            .child(div().flex_1().flex().flex_col().gap(px(2.))
                                .child(div().text_size(px(14.)).line_height(px(20.)).font_weight(FontWeight::MEDIUM)
                                    .child(messages.text("settings.externalEditor.executablePath")))
                                .child(div().text_size(px(12.)).line_height(px(16.)).text_color(tokens.muted_foreground)
                                    .child(messages.text("settings.externalEditor.executablePath.desc"))))
                            .when(editor_preset != "Custom", |row| row.child(
                                div().debug_selector(|| "sftp-editor-status".into())
                                    .flex().items_center().gap(px(4.)).text_size(px(12.)).text_color(tokens.muted_foreground)
                                    .when(editor_found, |status| status
                                        .text_color(rgb(if tokens.card.l < 0.5 {0x34d399} else {0x059669}))
                                        .child(Icon::new(IconName::CircleCheck).size(px(13.))))
                                    .child(editor_status_badge)))
                            .child(NcButton::new("sftp-editor-edit", &ui)
                                .track_focus(&view.select_trigger("sftp-editor-edit", cx))
                                .variant(NcButtonVariant::Outline).size(NcButtonSize::Sm)
                                .label(messages.text("common.edit"))
                                .on_click(cx.listener(|v, _, w, cx| v.open_sftp_dialog(true, w, cx)))))
                        .when(view.state.sftp_editor_open, |row| {
                            let mut fields = vec![editor_bin_state.focus_handle(cx)];
                            let has_path = !editor_bin_state.read(cx).value().is_empty();
                            let reset = view.select_trigger("sftp-ext-editor-reset", cx);
                            let refresh = view.select_trigger("sftp-ext-editor-refresh", cx);
                            if !view.state.sftp_assoc_picking { fields.push(view.select_trigger("sftp-ext-editor-browse", cx)); }
                            if has_path { fields.push(reset.clone()); }
                            if !editor_probing { fields.push(refresh.clone()); }
                            if editor_preset == "Custom" { fields.push(editor_args_state.focus_handle(cx)); }
                            row.child(view.sftp_dialog(fields, &ui, cx)
                                .child(div().flex().flex_col().gap(px(8.))
                                .child(messages.text("settings.externalEditor.executablePath"))
                                .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div().flex_1().min_w_0().child(
                                        NcInput::new(&editor_bin_state, &ui)
                                            .size(NcInputSize::Sm).height(px(32.)).font_size(px(12.))
                                            .monospace(true),
                                    ),
                                )
                                .child(editor_inputs::browse(view, &ui, cx))
                                .when(has_path, |row| row.child(
                                    div().id("sftp-reset-tip").debug_selector(|| "sftp-editor-reset".into())
                                        .tooltip(netcatty_ui::controls::nc_tooltip_builder(messages.text("settings.externalEditor.resetPath"), ui))
                                        .child(NcButton::new("sftp-ext-editor-reset", &ui)
                                        .track_focus(&reset)
                                        .variant(NcButtonVariant::Ghost).size(NcButtonSize::IconSm)
                                        .icon(IconName::RotateCcw)
                                        .accessibility_label(messages.text("settings.externalEditor.resetPath"))
                                        .on_click(cx.listener(|_, _, window, cx| {
                                            UiInputRegistry::set_value(
                                                "settings.sftp.external_editor.bin",
                                                "",
                                                window,
                                                &mut *cx,
                                            );
                                            UiInputRegistry::focus("settings.sftp.external_editor.bin", window, cx);
                                            cx.notify();
                                        }))),
                                ))
                                        .child(
                                            div().id("sftp-refresh-tip")
                                                .tooltip(netcatty_ui::controls::nc_tooltip_builder(messages.text("settings.externalEditor.redetect"), ui))
                                                .child(NcButton::new("sftp-ext-editor-refresh", &ui)
                                                .track_focus(&refresh)
                                                .variant(NcButtonVariant::Ghost)
                                                .size(NcButtonSize::IconSm)
                                                .icon(IconName::RefreshCw)
                                                .disabled(editor_probing)
                                                .accessibility_label(messages.text("settings.externalEditor.redetect"))
                                                .on_click(cx.listener(move |view, _, window, cx| {
                                                    UiInputRegistry::focus("settings.sftp.external_editor.bin", window, cx);
                                                    bridge::refresh(refresh_rule.clone(), view, cx);
                                                    refresh_editor_cache.update(cx, |cache, _| {
                                                        cache.results.clear();
                                                        cache.in_flight.clear();
                                                        cache.generation =
                                                            cache.generation.wrapping_add(1);
                                                    });
                                                    cx.notify();
                                                }))),
                                        ),
                        )
                        .when(editor_preset == "Custom", |col| col.child(
                            div().debug_selector(|| "sftp-editor-custom-args".into())
                                .mt(px(4.)).pt(px(12.)).border_t_1().border_color(tokens.border.alpha(0.6))
                                .flex().flex_col().gap(px(8.))
                                .child(div().flex().flex_col().gap(px(2.))
                                    .child(div().text_size(px(14.)).line_height(px(20.)).font_weight(FontWeight::MEDIUM)
                                        .child(messages.text("settings.externalEditor.customArgs")))
                                    .child(div().text_size(px(12.)).line_height(px(16.)).text_color(tokens.muted_foreground)
                                        .child(messages.text("settings.externalEditor.customArgs.desc"))))
                                .child(NcInput::new(&editor_args_state, &ui)
                                    .size(NcInputSize::Sm).height(px(32.)).font_size(px(12.)).monospace(true))
                                .at_setting("external-editor-custom-args", view, cx),
                        ))))
                        })
                        .at_setting("external-editor-executable", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.externalEditor.connectionMode"),
                        Some(messages.text("settings.externalEditor.connectionMode.desc")),
                        render_select_dropdown(
                            "sftp-ext-editor-conn-mode",
                            view,
                            &tokens,
                            view.state.sftp_external_editor.connection_mode,
                            &[
                                ("bridge", messages.text("settings.externalEditor.connectionMode.bridge")),
                                ("direct", messages.text("settings.externalEditor.connectionMode.direct")),
                            ],
                            224.0,
                            |this, chosen, _, cx| {
                                this.state.sftp_external_editor.connection_mode =
                                    if chosen.as_ref() == "direct" {
                                        "direct"
                                    } else {
                                        "bridge"
                                    };
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("external-editor-mode", view, cx),
                    if bridge_mode {
                        bridge::render(view, bridge_rule, cx)
                    } else {
                        div().into_any_element()
                    },
                    setting_row(
                        &tokens,
                        messages.text("settings.externalEditor.terminalRequests"),
                        Some(messages.text("settings.externalEditor.terminalRequests.desc")),
                        render_toggle(
                            "sftp-ext-editor-osc",
                            &tokens,
                            terminal_requests_enabled,
                            |this, _, cx| {
                                this.state.sftp_external_editor.terminal_requests_enabled =
                                    !this.state.sftp_external_editor.terminal_requests_enabled;
                                this.persist_settings(&*cx);
                            },
                            cx,
                        ),
                    ).at_setting("external-editor-terminal-requests", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.externalEditor.autoSetup"),
                        Some(messages.text("settings.externalEditor.autoSetup.desc")),
                        NcSwitch::new(
                            "sftp-ext-editor-shell",
                            view.state.sftp_external_editor.auto_shell_integration,
                            &ui,
                        )
                        .size(NcSwitchSize::Compact)
                        .disabled(!terminal_requests_enabled)
                        .on_change(cx.processor(|this, checked, _, cx| {
                            if !this.state.sftp_external_editor.terminal_requests_enabled {
                                return;
                            }
                            this.state.sftp_external_editor.auto_shell_integration = checked;
                            this.persist_settings(&*cx);
                            cx.notify();
                        })),
                    ).at_setting("external-editor-auto-setup", view, cx),
                    setting_row(
                        &tokens,
                        messages.text("settings.externalEditor.defaultTrust"),
                        Some(messages.text("settings.externalEditor.defaultTrust.desc")),
                        if terminal_requests_enabled {
                            render_select_dropdown(
                                "sftp-ext-editor-trust-policy",
                                view,
                                &tokens,
                                view.state.sftp_external_editor.default_trust_policy,
                                &[
                                    ("ask", messages.text("settings.externalEditor.trust.ask")),
                                    ("allow", messages.text("settings.externalEditor.trust.allow")),
                                    ("deny", messages.text("settings.externalEditor.trust.deny")),
                                ],
                                192.0,
                                |this, chosen, _, cx| {
                                    this.state.sftp_external_editor.default_trust_policy =
                                        match chosen.as_ref() {
                                            "allow" => "allow",
                                            "deny" => "deny",
                                            _ => "ask",
                                        };
                                    this.persist_settings(&*cx);
                                },
                                cx,
                            )
                            .into_any_element()
                        } else {
                            div().w(px(192.)).child(NcSelectTrigger::new("sftp-ext-editor-trust-policy",
                                match view.state.sftp_external_editor.default_trust_policy {
                                    "allow" => messages.text("settings.externalEditor.trust.allow"),
                                    "deny" => messages.text("settings.externalEditor.trust.deny"),
                                    _ => messages.text("settings.externalEditor.trust.ask"),
                                },
                                &ui,
                            )
                            .settings_style().h(36.).disabled(true))
                            .into_any_element()
                        },
                    ).at_setting("external-editor-default-trust", view, cx),
                ],
            )),
        ).at_setting("external-editor-settings", view, cx)))
        .when(topic.shows(Topic::Editor), |root| root.children(trust::table(view, cx)));

    // Default opener and per-extension file associations.
    root.when(topic.shows(Topic::Associations), |root| {
        lower_section::attach_sftp_lower_section(
            root, view, &tokens, &ui, messages, assoc_ext_state, assoc_opener_state, cx,
        )
    })
}

mod bridge;
mod trust;
mod editor_inputs;
mod download_location;
mod lower_section;
