use crate::chrome::settings::sidebar_search::SearchTarget as _;
use super::*;

pub(super) fn gate_field(label: impl Into<SharedString>, ui: &UiTokens, control: impl IntoElement) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .text_size(px(14.0))
                .line_height(px(20.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ui.foreground)
                .child(label.into()),
        )
        .child(control)
}

pub(super) fn read_provider_creds_from_inputs(input_owner: gpui_kit::WindowId,
    provider_id: &str,
    existing: &SyncProviderCredentials,
    draft: &StorageDraft,
    cx: &App,
) -> SyncProviderCredentials {
    let mut creds = existing.clone();
    draft.apply(provider_id, &mut creds);
    match provider_id {
        "github" => {
            if UiInputRegistry::contains(input_owner, "settings.sync.github.token", cx) {
                creds.github_token = UiInputRegistry::value(input_owner, "settings.sync.github.token", cx);
            }
            if UiInputRegistry::contains(input_owner, "settings.sync.github.gist_id", cx) {
                creds.github_gist_id = UiInputRegistry::value(input_owner, "settings.sync.github.gist_id", cx);
            }
            if UiInputRegistry::contains(input_owner, "settings.sync.github.filename", cx) {
                creds.github_filename = UiInputRegistry::value(input_owner, "settings.sync.github.filename", cx);
            }
            if UiInputRegistry::contains(input_owner, "settings.sync.github.api_base", cx) {
                creds.github_api_base = UiInputRegistry::value(input_owner, "settings.sync.github.api_base", cx);
            }
            // A masked token authorized for GitHub must not follow an API
            // base edit to a different server.
            let api = |s: &str| match s.trim().trim_end_matches('/') {
                "" => "https://api.github.com".to_owned(),
                value => value.to_owned(),
            };
            if api(&creds.github_api_base) != api(&existing.github_api_base)
                && creds.github_token == existing.github_token
            {
                creds.github_token.clear();
            }
        }
        "webdav" => {
            if UiInputRegistry::contains(input_owner, "settings.sync.webdav.url", cx) {
                creds.webdav_url = UiInputRegistry::value(input_owner, "settings.sync.webdav.url", cx);
            }
            if UiInputRegistry::contains(input_owner, "settings.sync.webdav.username", cx) {
                creds.webdav_username = UiInputRegistry::value(input_owner, "settings.sync.webdav.username", cx);
            }
            if UiInputRegistry::contains(input_owner, "settings.sync.webdav.path", cx) {
                creds.webdav_path = UiInputRegistry::value(input_owner, "settings.sync.webdav.path", cx);
            }
            let retargeted = creds.webdav_url != existing.webdav_url
                || creds.webdav_auth != existing.webdav_auth
                || creds.webdav_allow_insecure != existing.webdav_allow_insecure
                || creds.webdav_resource_id() != existing.webdav_resource_id();
            if creds.webdav_auth == netcatty_domain::models::WebDavAuthType::Token {
                creds.webdav_username.clear();
                creds.webdav_password.clear();
                let entered = UiInputRegistry::value(input_owner, "settings.sync.webdav.token", cx);
                if retargeted {
                    creds.webdav_bearer_scope = None;
                    creds.webdav_token = entered.trim().to_owned();
                } else if !entered.trim().is_empty() {
                    creds.edit_webdav_token(entered.trim().to_owned());
                }
            } else {
                creds.webdav_username = creds.webdav_username.trim().to_owned();
                creds.webdav_token.clear();
                creds.webdav_bearer_scope = None;
                // The field starts empty. Only reuse the saved password for the
                // same account and destination; explicit re-entry may be identical.
                let entered = UiInputRegistry::value(input_owner, "settings.sync.webdav.password", cx);
                if !entered.is_empty()
                    || retargeted
                    || creds.webdav_username != existing.webdav_username
                {
                    creds.webdav_password = entered;
                }
            }
        }
        "s3" => {
            if UiInputRegistry::contains(input_owner, "settings.sync.s3.endpoint", cx) {
                creds.s3_endpoint = UiInputRegistry::value(input_owner, "settings.sync.s3.endpoint", cx);
            }
            if UiInputRegistry::contains(input_owner, "settings.sync.s3.bucket", cx) {
                creds.s3_bucket = UiInputRegistry::value(input_owner, "settings.sync.s3.bucket", cx);
            }
            if UiInputRegistry::contains(input_owner, "settings.sync.s3.region", cx) {
                creds.s3_region = UiInputRegistry::value(input_owner, "settings.sync.s3.region", cx);
            }
            if UiInputRegistry::contains(input_owner, "settings.sync.s3.access_key", cx) {
                creds.s3_access_key = UiInputRegistry::value(input_owner, "settings.sync.s3.access_key", cx);
            }
            if UiInputRegistry::contains(input_owner, "settings.sync.s3.secret_key", cx) {
                creds.s3_secret_key = UiInputRegistry::value(input_owner, "settings.sync.s3.secret_key", cx);
            }
            if UiInputRegistry::contains(input_owner, "settings.sync.s3.session_token", cx) {
                creds.s3_session_token = UiInputRegistry::value(input_owner, "settings.sync.s3.session_token", cx).trim().to_owned();
            }
            if UiInputRegistry::contains(input_owner, "settings.sync.s3.prefix", cx) {
                let prefix = UiInputRegistry::value(input_owner, "settings.sync.s3.prefix", cx);
                creds.s3_prefix = (!prefix.trim().is_empty()).then(|| prefix.trim().to_owned());
            }
        }
        "google" => {
            if UiInputRegistry::contains(input_owner, "settings.sync.google.token", cx) {
                creds.google_access_token =
                    UiInputRegistry::value(input_owner, "settings.sync.google.token", cx);
            }
            if UiInputRegistry::contains(input_owner, "settings.sync.google.file_id", cx) {
                creds.google_file_id = UiInputRegistry::value(input_owner, "settings.sync.google.file_id", cx);
            }
            if UiInputRegistry::contains(input_owner, "settings.sync.google.filename", cx) {
                creds.google_folder_or_file =
                    UiInputRegistry::value(input_owner, "settings.sync.google.filename", cx);
            }
        }
        "onedrive" => {
            if UiInputRegistry::contains(input_owner, "settings.sync.onedrive.token", cx) {
                creds.onedrive_access_token =
                    UiInputRegistry::value(input_owner, "settings.sync.onedrive.token", cx);
            }
            if UiInputRegistry::contains(input_owner, "settings.sync.onedrive.filename", cx) {
                creds.onedrive_folder_or_file =
                    UiInputRegistry::value(input_owner, "settings.sync.onedrive.filename", cx);
            }
        }
        _ => {}
    }
    creds
}

pub(in crate::chrome::settings) fn render_sync_tab(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
        let input_owner = window.window_handle().window_id();
    let messages = crate::chrome::i18n::Messages::current(cx);
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let active_sub = view.state.sync_sub_tab;
    let unlocked = view.state.sync_master_key_unlocked;

    if !unlocked && !view.state.sync_master_key_configured {
        match view.sync_runtime.try_lock() {
            Err(_) => return div().child(messages.text("systemManager.common.loading")),
            // A window opened before profile attachment has no checkpoint store.
            Ok(rt) if rt.state().checkpoints_dir.as_os_str().is_empty() => {
                return div().child(messages.text("profile.unavailable"));
            }
            Ok(rt) if rt.desktop_pending => return div().child(messages.text("cloudSync.unlock.failed")),
            _ => (),
        }
    }

    // `CloudSyncSettings.tsx:453-464`: a locked vault prompts once with the Unlock Master Key dialog
    // when a provider is connected or auto-sync is enabled. Electron has no button that opens it.
    if view.state.sync_master_key_configured
        && !unlocked
        && !view.state.sync_unlock_prompted
        && (view.state.sync_providers.iter().any(|p| p.connected) || view.state.sync_auto_enabled)
    {
        let entity = cx.entity().downgrade();
        window.defer(cx, move |window, cx| {
            let _ = entity.update(cx, |view, cx| {
                if view.state.sync_master_key_configured
                    && !view.state.sync_master_key_unlocked
                    && !view.state.sync_unlock_prompted
                    && view.state.sync_unlock_dialog.is_none()
                {
                    view.state.sync_unlock_prompted = true;
                    view.open_unlock_dialog(window, cx);
                }
            });
        });
    }

    if !unlocked && !view.state.sync_master_key_configured && !view.state.sync_setup_open {
        return div().w_full().flex().flex_col().gap(px(24.))
            .child(welcome::intro(view, &tokens, &ui, cx));
    }

    let [master_pw_state, master_confirm_state] = welcome::fields(
        view.state.sync_master_key_configured, window, cx,
    );
    let current_pass = UiInputRegistry::value(input_owner, "settings.sync.master_key", &*cx);
    let current_confirm = UiInputRegistry::value(input_owner, "settings.sync.master_key_confirm", &*cx);
    let pass_len = current_pass.encode_utf16().count();
    let strength = if pass_len < 8 {
        (0u8, messages.text("cloudSync.passwordStrength.tooShort"))
    } else {
        let mut score = 0u8;
        if pass_len >= 12 {
            score += 1;
        }
        if current_pass.chars().any(|c| c.is_ascii_uppercase()) {
            score += 1;
        }
        if current_pass.chars().any(|c| c.is_ascii_lowercase()) {
            score += 1;
        }
        if current_pass.chars().any(|c| c.is_ascii_digit()) {
            score += 1;
        }
        if current_pass.chars().any(|c| !c.is_ascii_alphanumeric()) {
            score += 1;
        }
        if score <= 2 {
            (1, messages.text("cloudSync.passwordStrength.weak"))
        } else if score <= 3 {
            (2, messages.text("cloudSync.passwordStrength.moderate"))
        } else if score <= 4 {
            (3, messages.text("cloudSync.passwordStrength.strong"))
        } else {
            (4, messages.text("cloudSync.passwordStrength.veryStrong"))
        }
    };
    let live_mismatch = !view.state.sync_master_key_configured
        && !current_confirm.is_empty()
        && current_pass != current_confirm;
    let can_submit_setup = welcome::can_submit(view, &current_pass, &current_confirm);
    let show_pw_entity = cx.entity().downgrade();

    let master_card: AnyElement = if !unlocked {
        // Only show password controls when setting up or unlocking a key.
        div()
            .id("sync-gatekeeper-screen")
            .debug_selector(|| "sync-gatekeeper-screen".into())
            .w_full()
            .px(px(16.0))
            .py(px(16.0))
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .mb(px(8.0))
                    .text_size(px(20.0))
                    .line_height(px(28.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.foreground)
                    .child(messages.text(if view.state.sync_master_key_configured { "cloudSync.unlock.title" } else { "cloudSync.gate.start" })),
            )
            .child(
                div()
                    .max_w(px(448.0))
                    .mb(px(20.0))
                    .text_center()
                    .text_size(px(14.0))
                    .line_height(px(20.0))
                    .text_color(tokens.muted_foreground)
                    .child(messages.text(if view.state.sync_master_key_configured {
                        "cloudSync.unlock.desc"
                    } else {
                        "cloudSync.gate.desc"
                    })),
            )
            .child(
                div()
                    .w_full()
                    .max_w(px(384.0))
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(
                                // Electron's `px-3` is 12px in total; gpui-component's Input adds 10px of its own.
                                gate_field(messages.text("cloudSync.gate.masterKey"), &ui, div().relative().w_full().child(NcInput::new(&master_pw_state, &ui).size(NcInputSize::Default).font_size(px(14.0)).padding_x(px(2.0))).when(!view.state.sync_master_key_configured, |el| el.child(div().id("sync-master-eye").debug_selector(|| "sync-master-eye".into()).absolute().right(px(8.0)).top(px(12.0)).cursor_pointer().child(Icon::new(if view.state.sync_master_key_show { IconName::EyeOff } else { IconName::Eye }).size(px(16.0)).text_color(tokens.muted_foreground)).on_click(cx.listener(|this, _, w, cx| { this.state.sync_master_key_show = !this.state.sync_master_key_show; let show = this.state.sync_master_key_show; UiInputRegistry::set_masked("settings.sync.master_key", !show, w, cx); UiInputRegistry::set_masked("settings.sync.master_key_confirm", !show, w, cx); cx.notify(); }))))),
                            )
                            .when(!view.state.sync_master_key_configured && !current_pass.is_empty(), |el| {
                                let bar_color = match strength.0 {
                                    1 => hsl(0.0, 84.0, 60.0),
                                    2 => hsl(45.0, 93.0, 47.0),
                                    3 => hsl(142.0, 71.0, 45.0),
                                    _ => hsl(142.0, 76.0, 36.0),
                                };
                                let fill_ratio = match strength.0 {
                                    0 => 0.0,
                                    1 => 0.25,
                                    2 => 0.5,
                                    3 => 0.75,
                                    _ => 1.0,
                                };
                                el.child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .flex_1()
                                                .h(px(4.0))
                                                .rounded(px(RADIUS_FULL))
                                                .bg(tokens.muted)
                                                .overflow_hidden()
                                                .child(
                                                    div()
                                                        .h_full()
                                                        .w(relative(fill_ratio))
                                                        .bg(bar_color),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .line_height(px(16.0))
                                                .text_color(tokens.muted_foreground)
                                                .child(strength.1),
                                        ),
                                )
                            }),
                    )
                    .when(!view.state.sync_master_key_configured, |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(8.0))
                                .child(
                                    gate_field(messages.text("cloudSync.gate.confirmMasterKey"), &ui, NcInput::new(&master_confirm_state, &ui).size(NcInputSize::Default).font_size(px(14.0)).padding_x(px(2.0))),
                                )
                                .when(live_mismatch, |m| {
                                    m.child(
                                        div()
                                            .id("sync-master-mismatch-error")
                                            .debug_selector(|| "sync-master-mismatch-error".into())
                                            .text_size(px(12.0))
                                            .line_height(px(16.0))
                                            .text_color(rgb(0xEF4444))
                                            .child(messages.text("cloudSync.gate.mismatch")),
                                    )
                                }),
                        )
                    })
                    .when(view.state.sync_master_key_configured, |el| el.child(NcCheckbox::new("sync-master-show-pw",
                            view.state.sync_master_key_show,
                            &ui,
                        )
                        .label(messages.text("cloudSync.unlock.showKey"))
                        .on_change(move |show, w, cx| {
                            let _ = show_pw_entity.update(cx, |v, cx| {
                                v.state.sync_master_key_show = show;
                                UiInputRegistry::set_masked("settings.sync.master_key", !show, w, cx);
                                UiInputRegistry::set_masked(
                                    "settings.sync.master_key_confirm",
                                    !show,
                                    w,
                                    cx,
                                );
                                cx.notify();
                            });
                        })),
                    )
                    .when(!view.state.sync_master_key_configured, |el| el.child(
                        div()
                            .id("sync-master-ack-box")
                            .debug_selector(||"sync-master-ack-box".into())
                            .w_full()
                            .px(px(12.0))
                            .py(px(12.0))
                            .rounded(px(RADIUS_LG))
                            .border_1()
                            .border_color(if ui.is_dark { rgb(0x7F1D1D) } else { rgb(0xFECACA) })
                            .bg(if ui.is_dark { rgb(0x450A0A).alpha(0.5) } else { rgb(0xFEF2F2) })
                            .cursor_pointer()
                            .flex()
                            .flex_row()
                            .items_start()
                            .gap(px(12.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.state.sync_master_key_ack = !this.state.sync_master_key_ack;
                                this.state.sync_master_key_error = None;
                                cx.notify();
                            }))
                            .child(
                                div().pt(px(2.0)).flex_shrink_0().child(
                                    NcCheckbox::new(
                                        "sync-master-ack",
                                        view.state.sync_master_key_ack,
                                        &ui,
                                    )
                                    .native_checkbox(13.0, rgb(0xEF4444).into()),
                                ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(12.0))
                                    .line_height(px(16.0))
                                    .text_color(if ui.is_dark { rgb(0xF87171) } else { rgb(0xB91C1C) })
                                    .child(messages.text("cloudSync.gate.warning")),
                            ),
                    ))
                    .when_some(view.state.sync_master_key_error.clone(), |el, err| {
                        el.child(
                            div()
                                .text_size(px(12.0))
                                .text_color(tokens.destructive)
                                .child(err),
                        )
                    })
                    .child(
                        NcButton::new("sync-toggle-master-key", &ui)
                            .variant(NcButtonVariant::Default)
                            .size(NcButtonSize::Default)
                            .full_width()
                            .icon(IconName::ShieldCheck)
                            .icon_size(px(16.0))
                            .font_size(px(14.0))
                            .gap_px(px(8.0))
                            .disabled(!can_submit_setup)
                            .loading(view.state.sync_master_key_busy)
                            .label(messages.text(if view.state.sync_master_key_configured {
                                "cloudSync.unlock.unlockButton"
                            } else {
                                "cloudSync.gate.enableVault"
                            }))
                            .on_click(cx.listener(|this, _, window, cx| welcome::submit(this, window, cx))),
                    )
                    .when(!view.state.sync_master_key_configured, |form| form.child(
                        NcButton::new("sync-setup-cancel", &ui)
                            .accessibility_label(messages.text("common.cancel"))
                            .variant(NcButtonVariant::Ghost)
                            .full_width()
                            .disabled(view.state.sync_master_key_busy)
                            .label(messages.text("common.cancel"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                welcome::clear_form(this, cx);
                                window.focus(&this.focus_handle, cx);
                                cx.notify();
                            })),
                    ))
            )
            .into_any_element()
    } else {
        // `CloudSyncSettings.tsx:867-903`: bare header row (no card), 40px green shield,
        // `Vault ready` + status dot, `{count} provider(s) connected`, ghost `Change Key` on the right.
        let connected_count = view.state.sync_providers.iter().filter(|p| p.connected).count();
        let connected_text = connected_count.to_string();
        div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .w(px(40.0))
                            .h(px(40.0))
                            .rounded(px(RADIUS_FULL))
                            .bg(rgb(0x00C950).alpha(0.10))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(IconName::ShieldCheck)
                                    .size(px(20.0))
                                    .text_color(rgb(0x00C950)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .text_size(px(16.0))
                                            .line_height(px(24.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(tokens.foreground)
                                            .child(messages.text("cloudSync.header.vaultReady")),
                                    )
                                    .child(
                                        div()
                                            .w(px(8.0))
                                            .h(px(8.0))
                                            .rounded(px(RADIUS_FULL))
                                            .bg(rgb(0x00C950)),
                                    ),
                            )
                            .child(
                                // 12px text on the inherited 24px line box, as in Electron's strut; Electron
                                // baseline-aligns that line, GPUI centres it, so the glyphs sit 1px higher.
                                div()
                                    .relative()
                                    .top(px(1.0))
                                    .text_size(px(12.0))
                                    .line_height(px(24.0))
                                    .text_color(tokens.muted_foreground)
                                    .child(messages.format(
                                        "cloudSync.header.providersConnected",
                                        &[("count", connected_text.as_str())],
                                    )),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        NcButton::new("sync-change-master-key", &ui)
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::Sm)
                            .font_size(px(14.0))
                            .icon(IconName::Key)
                            .icon_size(px(14.0))
                            .gap_px(px(4.0))
                            .label(messages.text("cloudSync.changeKey"))
                            .on_click(cx.listener(move |v, _, w, cx| {
                                UiInputRegistry::ensure_masked("settings.sync.rotate.current", "", messages.text("cloudSync.changeKey.currentPlaceholder"), w, cx);
                                UiInputRegistry::focus("settings.sync.rotate.current", w, cx);
                                v.state.sync_rotation = Some(super::super::sync_key_rotation::RotationForm::default());
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    };

    // `space-y-6` between the header, the blocked banner and the tab switcher.
    let mut root = div()
        .w_full()
        .flex_shrink_0()
        // Keep the dashboard width stable when switching to the taller Status tab.
        // The shared settings pane already reserves this gutter while scrolling.
        .when(unlocked && view.settings_focus.scroll.max_offset().y <= px(0.), |el| el.pr(px(10.)))
        .flex()
        .flex_col()
        .gap(px(24.0))
        .child(welcome::gate_target(master_card, view, cx));

    if !unlocked {
        if view.state.sync_master_key_configured {
            return root.child(welcome::backups(view, &ui, cx).at_setting("sync-local-backups", view, cx));
        }
        return root;
    }

    if let Some(rt) = view.sync_runtime.try_lock().ok().filter(|rt| rt.gist_restore_pending) {
        let slot = rt.resolved_restore_slot.clone();
        let ready = slot.as_ref().is_some_and(|slot| view.settings_runtime.as_ref().is_some_and(|s|
            crate::runtime::cloud_connections::list(s).values().any(|row| &row.credential_slot == slot)));
        root = root.child(div().w_full().flex().flex_col().gap(px(10.)).p(px(16.))
            .debug_selector(|| "sync-history-pause".into())
            .rounded(px(10.)).bg(tokens.muted).text_size(px(14.)).line_height(px(20.))
            .child(messages.text("cloudSync.historyPause"))
            .when(ready, |panel| panel.child(NcButton::new("sync-history-resume", &ui)
                .label(messages.text("cloudSync.historyResume"))
                .on_click(cx.listener(move |v, _, _, cx| {
                    let Some(slot) = &slot else { return };
                    let Some(settings) = &v.settings_runtime else { return };
                    let Ok(mut rt) = v.sync_runtime.try_lock() else { return };
                    let current = crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(settings.root_dir().into());
                    if current.is_ok_and(|s| crate::runtime::cloud_connections::list(&s).values().any(|row| &row.credential_slot == slot)) {
                        if let Err(error) = rt.resume_after_restore(slot) { v.state.sync_last_status = error.to_string(); }
                    } else {
                        rt.resolved_restore_slot = None;
                        v.state.sync_last_status = crate::chrome::i18n::Messages::current(cx).text("cloudSync.task.connectionChanged").into();
                    }
                    cx.notify();
                })))));
    }

    if let Some(finding) = view.blocked_sync_finding() {
        root = root.child(super::super::sync_dialogs::render_sync_blocked_banner(
            finding, &tokens, &ui, cx,
        ));
    }

    root.child(
        // `CloudSyncDashboardTabs.tsx:291`: `Tabs className="space-y-4"` around the switcher and its panel.
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(16.0))
            // Official 2-tab switcher (`Cloud Providers` / `Sync Status & Backups`)
            .child(
                NcSegmentedControl::new(
                "sync-subtab-seg",
                vec![
                    NcSegmentItem::new("providers", messages.text("cloudSync.providers.title")),
                    NcSegmentItem::new("status", messages.text("cloudSync.status.title")),
                ],
                    if active_sub == SyncSubTab::Providers {
                        "providers"
                    } else {
                        "status"
                    },
                    &ui,
                )
                .tabs_layout()
                .track(ui.muted)
                .on_select(view_value_cb(cx, |this, id: SharedString, _, cx| {
                    this.state.sync_sub_tab = if id.as_ref() == "status" {
                        SyncSubTab::Status
                    } else {
                        SyncSubTab::Providers
                    };
                    cx.notify();
                })),
            )
            .child(netcatty_ui::controls::tab_panel("sync-active-panel").child(if active_sub == SyncSubTab::Providers {
                let saved = view.settings_runtime.as_ref().map(crate::runtime::cloud_connections::list).unwrap_or_default();
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .children(
                        view.state
                            .sync_providers
                            .iter()
                            .enumerate()
                            .map(|(idx, p)| render_provider_card(view, p, idx, saved.get(&p.id).and_then(|info| info.last_sync_ms), &tokens, &ui, window, cx)),
                    )
                    .at_setting("sync-providers", view, cx)
            } else {
                render_sync_status_and_backups(view, &tokens, &ui, cx).into_any_element()
            })),
    )
}
