//! Settings -> System -> Software Update card (`SettingsSystemTab.tsx:703-837`).

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpdateStatusTone {
    Muted,
    Success,
    Info,
    Destructive,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UpdateStatusPresentation {
    pub text: String,
    pub tone: UpdateStatusTone,
    pub progress_percent: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CheckButtonState {
    Hidden,
    Checking,
    CheckForUpdates,
    ReleaseNotesDevFallback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InstallButtonState {
    Hidden,
    RestartNow { disabled: bool },
    ManualInstall { disabled: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct UpdateActionsPresentation {
    pub check_button: CheckButtonState,
    pub install_button: InstallButtonState,
    pub show_download_now: bool,
    pub show_manual_download: bool,
}

pub(crate) fn resolve_current_version_display(version: &str) -> &str {
    let trimmed = version.trim();
    if trimmed.is_empty() { "..." } else { trimmed }
}

/// Priority matches Electron `SettingsSystemTab.tsx:715-760`:
/// `autoDownloadStatus` (`Downloading` / `Ready` / `Error`) > `manualCheckStatus` (`UpToDate` / `Available` / `Error`).
pub(crate) fn resolve_update_status_presentation(
    update: &release_check::UpdateDownload,
    update_status: Option<&str>,
    messages: &crate::chrome::i18n::Messages,
) -> Option<UpdateStatusPresentation> {
    fn non_empty(value: Option<&str>) -> Option<&str> {
        value.map(str::trim).filter(|s| !s.is_empty())
    }
    let error_text = || {
        non_empty(update.error.as_deref())
            .or_else(|| non_empty(update_status))
            .unwrap_or_else(|| messages.text("settings.update.error"))
            .to_owned()
    };
    let available_text = |version: &str| {
        messages
            .text("settings.update.available")
            .replace("{version}", version)
    };
    match update.phase {
        UpdatePhase::Downloading => {
            let percent = update.percent.min(100);
            Some(UpdateStatusPresentation {
                text: messages
                    .text("settings.update.downloading")
                    .replace("{percent}", &percent.to_string()),
                tone: UpdateStatusTone::Muted,
                progress_percent: Some(percent),
            })
        }
        UpdatePhase::Ready => Some(UpdateStatusPresentation {
            text: messages.text("settings.update.readyToInstall").to_owned(),
            tone: UpdateStatusTone::Success,
            progress_percent: None,
        }),
        UpdatePhase::Error => Some(UpdateStatusPresentation {
            text: error_text(),
            tone: UpdateStatusTone::Destructive,
            progress_percent: None,
        }),
        UpdatePhase::Checking => None,
        UpdatePhase::Available => {
            let text = match non_empty(update.version.as_deref()) {
                Some(version) => available_text(version),
                None => non_empty(update_status)
                    .map(str::to_owned)
                    .unwrap_or_else(|| available_text("")),
            };
            Some(UpdateStatusPresentation {
                text,
                tone: UpdateStatusTone::Info,
                progress_percent: None,
            })
        }
        UpdatePhase::Idle => {
            if update.error.is_some() {
                Some(UpdateStatusPresentation {
                    text: error_text(),
                    tone: UpdateStatusTone::Destructive,
                    progress_percent: None,
                })
            } else if let Some(version) = non_empty(update.version.as_deref()) {
                Some(UpdateStatusPresentation {
                    text: available_text(version),
                    tone: UpdateStatusTone::Info,
                    progress_percent: None,
                })
            } else {
                non_empty(update_status).map(|status| UpdateStatusPresentation {
                    text: status.to_owned(),
                    tone: UpdateStatusTone::Success,
                    progress_percent: None,
                })
            }
        }
    }
}

pub(crate) fn update_status_color(
    tone: UpdateStatusTone,
    tokens: &crate::theme::NetcattyTokens,
) -> Hsla {
    let is_dark = tokens.resolved_mode == crate::theme::ResolvedThemeMode::Dark;
    match tone {
        UpdateStatusTone::Muted => tokens.muted_foreground,
        UpdateStatusTone::Success => {
            if is_dark { rgb(0x4ADE80).into() } else { rgb(0x16A34A).into() }
        }
        UpdateStatusTone::Info => {
            if is_dark { rgb(0x60A5FA).into() } else { rgb(0x2563EB).into() }
        }
        UpdateStatusTone::Destructive => tokens.destructive,
    }
}

pub(crate) fn resolve_update_actions_presentation(
    update: &release_check::UpdateDownload,
    has_asset: bool,
    has_installer: bool,
    current_version: &str,
    force_check_label: bool,
) -> UpdateActionsPresentation {
    let check_button = match update.phase {
        UpdatePhase::Downloading | UpdatePhase::Ready => CheckButtonState::Hidden,
        UpdatePhase::Checking => CheckButtonState::Checking,
        UpdatePhase::Idle | UpdatePhase::Available | UpdatePhase::Error => {
            if !force_check_label && matches!(current_version.trim(), "" | "0.0.0") {
                CheckButtonState::ReleaseNotesDevFallback
            } else {
                CheckButtonState::CheckForUpdates
            }
        }
    };
    let install_button = if update.phase == UpdatePhase::Ready {
        if has_installer {
            InstallButtonState::RestartNow { disabled: update.installing }
        } else {
            InstallButtonState::ManualInstall { disabled: update.installing }
        }
    } else {
        InstallButtonState::Hidden
    };
    let has_version = update.version.as_deref().is_some_and(|v| !v.trim().is_empty());
    UpdateActionsPresentation {
        check_button,
        install_button,
        show_download_now: matches!(update.phase, UpdatePhase::Available | UpdatePhase::Error)
            && has_asset,
        show_manual_download: matches!(update.phase, UpdatePhase::Available | UpdatePhase::Error)
            || update.error.is_some()
            || (update.phase == UpdatePhase::Idle && has_version),
    }
}

pub(super) fn render_software_update_section(
    view: &SettingsWindowView,
    tokens: &crate::theme::NetcattyTokens,
    ui: &netcatty_ui::tokens::UiTokens,
    messages: crate::chrome::i18n::Messages,
    update_hint: String,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let update_status_presentation = resolve_update_status_presentation(
        &view.state.update_download,
        view.state.update_status.as_deref(),
        &messages,
    );
    let has_installer = view
        .state
        .update_asset
        .as_ref()
        .and_then(|asset| crate::runtime::app_update::installer_for(asset, view.state.update_manual_install.as_ref()))
        .is_some();
    #[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
    let probe_active = crate::upgrade_startup::probe::active();
    #[cfg(not(all(target_os = "macos", feature = "ui-tests", not(test))))]
    let probe_active = false;
    let update_actions = resolve_update_actions_presentation(
        &view.state.update_download,
        view.state.update_asset.is_some(),
        has_installer,
        env!("CARGO_PKG_VERSION"),
        probe_active,
    );

    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            div()
                .text_size(px(14.))
                .line_height(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.foreground)
                .child(messages.text("settings.update.title"))
                .at_setting("system-update", view, cx),
        )
        .child(setting_card(
            tokens,
            vec![
                div()
                    .w_full()
                    .py(px(16.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .line_height(px(20.))
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .text_color(tokens.muted_foreground)
                                    .child(messages.text("settings.update.currentVersion")),
                            )
                            .child(
                                div()
                                    .debug_selector(|| "sys-update-version".into())
                                    .font_family(MONO_FONT_FAMILY)
                                    .text_size(px(14.))
                                    .text_color(tokens.foreground)
                                    .child(resolve_current_version_display(env!(
                                        "CARGO_PKG_VERSION"
                                    ))),
                            ),
                    )
                    .when_some(update_status_presentation, |panel, status| {
                        let color = update_status_color(status.tone, tokens);
                        let message_el = div()
                            .debug_selector(|| "sys-update-status".into())
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .text_color(color)
                            .child(status.text);
                        if let Some(percent) = status.progress_percent {
                            let fraction = f32::from(percent) / 100.;
                            panel.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.0))
                                    .child(message_el)
                                    .child(
                                        div()
                                            .debug_selector(|| "sys-update-progress".into())
                                            .w_full()
                                            .h(px(8.))
                                            .rounded_full()
                                            .bg(tokens.muted)
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .h_full()
                                                    .w(relative(fraction))
                                                    .rounded_full()
                                                    .bg(tokens.primary),
                                            ),
                                    ),
                            )
                        } else {
                            panel.child(message_el)
                        }
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .pt(px(4.))
                            .gap(px(8.0))
                            .flex_wrap()
                            .when(update_actions.check_button != CheckButtonState::Hidden, |row| {
                                let checking =
                                    update_actions.check_button == CheckButtonState::Checking;
                                let button = NcButton::new("sys-check-update", ui);
                                #[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
                                let button = if probe_active {
                                    button.accessibility_label(
                                        messages.text("settings.update.checkForUpdates"),
                                    )
                                } else {
                                    button
                                };
                                let label_key = match update_actions.check_button {
                                    CheckButtonState::Checking => "settings.update.checking",
                                    CheckButtonState::ReleaseNotesDevFallback => {
                                        "settings.update.releaseNotes"
                                    }
                                    CheckButtonState::CheckForUpdates
                                    | CheckButtonState::Hidden => {
                                        "settings.update.checkForUpdates"
                                    }
                                };
                                row.child(
                                    button
                                        .variant(NcButtonVariant::Outline)
                                        .size(NcButtonSize::Sm)
                                        .font_size(px(14.))
                                        .gap_px(px(6.))
                                        .icon(IconName::RefreshCw)
                                        .loading(checking)
                                        .label(messages.text(label_key))
                                        .disabled(checking)
                                        .on_click(
                                            cx.listener(|view, _, _, cx| view.check_release(cx)),
                                        ),
                                )
                            })
                            .when(
                                update_actions.install_button != InstallButtonState::Hidden,
                                |row| {
                                    let button = NcButton::new("sys-install-update", ui);
                                    #[cfg(all(
                                        not(test),
                                        feature = "signed-update-probe",
                                        target_os = "macos"
                                    ))]
                                    let button =
                                        if crate::upgrade_startup::probe::signed::enabled() {
                                            button.accessibility_label(
                                                messages.text("settings.update.restartNow"),
                                            )
                                        } else {
                                            button
                                        };
                                    let (icon, label_key, disabled) =
                                        match update_actions.install_button {
                                            InstallButtonState::RestartNow { disabled } => (
                                                IconName::RotateCcw,
                                                "settings.update.restartNow",
                                                disabled,
                                            ),
                                            InstallButtonState::ManualInstall { disabled } => (
                                                IconName::FolderOpen,
                                                "settings.update.manualInstall",
                                                disabled,
                                            ),
                                            InstallButtonState::Hidden => unreachable!(),
                                        };
                                    row.child(
                                        button
                                            .size(NcButtonSize::Sm)
                                            .icon(icon)
                                            .label(messages.text(label_key))
                                            .disabled(disabled)
                                            .on_click(cx.listener(|view, _, window, cx| {
                                                view.handoff_release(window, cx)
                                            })),
                                    )
                                },
                            )
                            .when(update_actions.show_download_now, |row| {
                                let button = NcButton::new("sys-download-update", ui);
                                #[cfg(all(
                                    not(test),
                                    feature = "signed-update-probe",
                                    target_os = "macos"
                                ))]
                                let button = if crate::upgrade_startup::probe::signed::enabled() {
                                    button.accessibility_label(messages.text("update.downloadNow"))
                                } else {
                                    button
                                };
                                row.child(
                                    button
                                        .variant(NcButtonVariant::Outline)
                                        .size(NcButtonSize::Sm)
                                        .icon(IconName::Download)
                                        .label(messages.text("update.downloadNow"))
                                        .on_click(
                                            cx.listener(|view, _, _, cx| view.download_release(cx)),
                                        ),
                                )
                            })
                            .when(update_actions.show_manual_download, |row| {
                                row.child(
                                    NcButton::new("sys-open-releases", ui)
                                        .variant(NcButtonVariant::Ghost)
                                        .size(NcButtonSize::Sm)
                                        .icon(IconName::ExternalLink)
                                        .label(messages.text("settings.update.releaseNotes"))
                                        .on_click(cx.listener(|view, _, _, cx| {
                                            let version =
                                                view.state.update_download.version.as_deref();
                                            let url = cx
                                                .try_global::<crate::shell::AvailableUpdateState>()
                                                .filter(|notice| {
                                                    notice.latest_version.as_deref() == version
                                                })
                                                .and_then(|notice| notice.release_url.clone())
                                                .unwrap_or_else(|| {
                                                    release_check::release_url(version)
                                                });
                                            cx.open_url(&url);
                                        })),
                                )
                            }),
                    )
                    .child(
                        div().line_height(px(18.0)).child(
                            setting_row(
                                tokens,
                                messages.text("settings.update.autoUpdateEnabled"),
                                Some(messages.text("settings.update.autoUpdateEnabledDesc")),
                                render_toggle(
                                    "sys-auto-update",
                                    tokens,
                                    view.state.auto_update_enabled,
                                    |this, _, cx| {
                                        this.state.auto_update_enabled =
                                            !this.state.auto_update_enabled;
                                        this.persist_settings(&*cx);
                                        cx.set_global(crate::shell::AutoUpdatePreferenceChanged);
                                    },
                                    cx,
                                ),
                            )
                            .at_setting("system-auto-update", view, cx),
                        ),
                    )
                    .into_any_element(),
            ],
        ))
        .child(
            div()
                .mt(px(10.))
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(tokens.muted_foreground)
                .child(update_hint),
        )
        .into_any_element()
}

#[cfg(test)]
#[path = "update_card_tests.rs"]
mod update_card_tests;
