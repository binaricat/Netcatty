use crate::chrome::settings::sidebar_search::SearchTarget as _;
use super::*;
use crate::theme::NetcattyTokens;

pub(in crate::chrome::settings) fn clear_form(
    view: &mut SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) {
    view.state.sync_setup_open = false;
    view.state.sync_master_key_ack = false;
    view.state.sync_master_key_error = None;
    view.state.sync_master_key_show = false;
    // Drop the underlying input entities too, including their undo histories.
    UiInputRegistry::remove_prefix(view.input_owner, "settings.sync.master_key", cx);
}

const PASSWORD: &str = "settings.sync.master_key";
const CONFIRM: &str = "settings.sync.master_key_confirm";

pub(super) fn fields(
    configured: bool,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> [Entity<gpui_kit::component::input::InputState>; 2] {
    use gpui_kit::component::input::InputEvent;
    let messages = crate::chrome::i18n::Messages::current(cx);
    let placeholder = if configured {
        "cloudSync.unlock.placeholder"
    } else {
        "cloudSync.gate.placeholder"
    };
    [
        (PASSWORD, placeholder),
        (CONFIRM, "cloudSync.gate.confirmPlaceholder"),
    ]
    .map(|(key, label)| {
        let owner = window.window_handle().window_id();
        if let Some(field) = UiInputRegistry::input(owner, key, cx) {
            return field;
        }
        let field = UiInputRegistry::ensure_masked(key, "", messages.text(label), window, cx);
        cx.subscribe_in(&field, window, |view, _, event, w, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                submit(view, w, cx);
            }
        })
        .detach();
        field
    })
}

pub(super) fn can_submit(view: &SettingsWindowView, pass: &str, confirm: &str) -> bool {
    if view.state.sync_master_key_busy || view.state.sync_master_key_unlocked {
        return false;
    }
    if view.state.sync_master_key_configured {
        return !pass.is_empty();
    }
    view.state.sync_setup_open
        && pass.encode_utf16().count() >= 8
        && pass == confirm
        && view.state.sync_master_key_ack
}

pub(super) fn submit(
    view: &mut SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    if view.active_tab != crate::chrome::settings::SettingsTab::SyncCloud
        || view.state.sync_unlock_dialog.is_some()
        || view.state.sync_backup_history_open
    {
        return;
    }
    let setup = !view.state.sync_master_key_configured;
    let pass = UiInputRegistry::value(view.input_owner, PASSWORD, cx);
    let confirm = UiInputRegistry::value(view.input_owner, CONFIRM, cx);
    if !can_submit(view, &pass, &confirm) {
        return;
    }
    view.state.sync_master_key_busy = true;
    view.state.sync_master_key_error = None;
    let runtime = view.sync_runtime.clone();
    let bg = crate::tokio_bridge::TokioRuntime::spawn(cx, async move {
        let mut rt = runtime.lock().await;
        let derived = rt.unlock_master_key(&pass)?;
        let status = rt.replica_status(&derived)?;
        let conflicts = rt.replica_conflicts(&derived)?;
        Ok::<_, netcatty_domain::DomainError>((status, conflicts))
    });
    let task = cx.spawn_in(window, async move |this, cx| {
        let result = bg
            .await
            .map_err(|_| "cloudSync.unlock.failed")
            .and_then(|r| r.map_err(|error| match error {
                netcatty_domain::DomainError::DecryptionFailed => "cloudSync.unlock.incorrect",
                _ => "cloudSync.unlock.failed",
            }));
        let _ = this.update_in(cx, |view, window, cx| {
            view.state.sync_master_key_busy = false;
            match result {
                Ok((status, conflicts)) => {
                    view.migration.initialized = status.0;
                    view.state.sync_convergent_enabled = status.1;
                    view.migration.conflicts = conflicts;
                    view.state.sync_master_key_configured = true;
                    view.state.sync_master_key_unlocked = true;
                    view.state.sync_unlock_prompted = false;
                    view.state.sync_last_status = "Vault unlocked".into();
                    clear_form(view, cx);
                    if view.active_tab == crate::chrome::settings::SettingsTab::SyncCloud {
                        window.focus(&view.focus_handle, cx);
                    }
                    let messages = crate::chrome::i18n::Messages::current(cx);
                    crate::chrome::overlays::toast_success(
                        messages.text(if setup {
                            "cloudSync.gate.enabledToast"
                        } else {
                            "cloudSync.unlock.readyToast"
                        }),
                        None,
                    );
                }
                Err(key) => view.state.sync_master_key_error = Some(crate::chrome::i18n::Messages::current(cx).text(key).into()),
            }
            cx.notify();
        });
    });
    view.bg_tasks.push(task);
    cx.notify();
}

// Before unlock, the dashboard is unavailable. Guide a search to the
// setup/unlock control without changing the master key or provider state.
pub(super) fn gate_target(
    control: impl IntoElement,
    view: &SettingsWindowView,
    cx: &App,
) -> AnyElement {
    match view.highlighted_anchor_id {
        Some(id @ ("sync-providers" | "sync-auto-sync" | "sync-strategy" | "sync-ai-sessions" | "sync-clear-local"))
            if !view.state.sync_master_key_unlocked => control.at_setting(id, view, cx),
        _ => control.into_any_element(),
    }
}

pub(super) fn intro(
    view: &SettingsWindowView,
    tokens: &NetcattyTokens,
    ui: &UiTokens,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let messages = crate::chrome::i18n::Messages::current(cx);
    div()
        .id("sync-gatekeeper-screen")
        .debug_selector(|| "sync-gatekeeper-screen".into())
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .py(px(44.))
        .px(px(16.))
        .child(
            div()
                .relative()
                .size(px(80.))
                .rounded_full()
                .bg(tokens.primary.alpha(0.10))
                .flex()
                .items_center()
                .justify_center()
                .mb(px(20.))
                .child(
                    Icon::new(IconName::Cloud)
                        .size(px(44.))
                        .text_color(tokens.primary),
                )
                .child(
                    div()
                        .absolute()
                        .bottom(px(0.))
                        .right(px(0.))
                        .size(px(32.))
                        .rounded(px(12.))
                        .border_2()
                        .border_color(tokens.background)
                        .bg(tokens.primary)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Icon::new(IconName::Lock)
                                .size(px(16.))
                                .text_color(tokens.primary_foreground),
                        ),
                ),
        )
        .child(
            div()
                .text_size(px(20.))
                .line_height(px(28.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_center()
                .child(messages.text("cloudSync.gate.title")),
        )
        .child(
            div()
                .mt(px(8.))
                .mb(px(24.))
                .max_w(px(448.))
                .text_center()
                .text_size(px(14.))
                .line_height(px(20.))
                .text_color(tokens.muted_foreground)
                .child(messages.text("cloudSync.gate.intro")),
        )
        .child(gate_target(
            div().w_full().flex().justify_center().child(NcButton::new("sync-setup-start", ui)
                .variant(NcButtonVariant::Default)
                .icon(IconName::KeyRound)
                .icon_size(px(16.))
                .gap_px(px(8.))
                .label(messages.text("cloudSync.gate.start"))
                .on_click(cx.listener(|view, _, window, cx| {
                    view.state.sync_setup_open = true;
                    fields(false, window, cx);
                    UiInputRegistry::focus(PASSWORD, window, cx);
                    cx.notify();
                }))),
            view, cx,
        ))
        .child(backups(view, ui, cx).at_setting("sync-local-backups", view, cx))
}

pub(super) fn backups(view: &SettingsWindowView, ui: &UiTokens, cx: &mut Context<SettingsWindowView>) -> impl IntoElement {
    let messages = crate::chrome::i18n::Messages::current(cx);
    div().mt(px(8.)).w_full().flex().justify_center().child(
        NcButton::new("sync-backups-toggle", ui)
            .track_focus(&view.backup_controls.opener)
            .variant(NcButtonVariant::Ghost)
            .size(NcButtonSize::Sm)
            .text_colors(ui.muted_foreground, ui.foreground)
            .icon(IconName::FolderLock)
            .icon_size(px(16.))
            .gap_px(px(8.))
            .label(messages.text("cloudSync.localBackups.title"))
            .on_click(cx.listener(|view, _, window, cx| {
                view.backup_controls.scroll.set_offset(Point::default());
                window.focus(&view.backup_controls.title, cx);
                view.state.sync_backup_history_open = true;
                view.reload_local_backups();
                cx.notify();
            })),
    )
}
