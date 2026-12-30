use super::*;
use netcatty_domain::release_check::{UpdateDownload, UpdatePhase};

fn en_messages() -> crate::chrome::i18n::Messages {
    crate::chrome::i18n::Messages::for_locale("en")
}

#[::core::prelude::v1::test]
fn settings_257_live_version_uses_pkg_version_and_empty_fallback() {
    assert_eq!(
        resolve_current_version_display(env!("CARGO_PKG_VERSION")),
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(resolve_current_version_display("1.4.2"), "1.4.2");
    assert_eq!(resolve_current_version_display("  2.0.0-rc1  "), "2.0.0-rc1");
    assert_eq!(resolve_current_version_display(""), "...");
    assert_eq!(resolve_current_version_display("   "), "...");
}

#[::core::prelude::v1::test]
fn settings_258_status_priority_and_semantic_tones_cover_all_phases() {
    let messages = en_messages();

    // Idle with no status/error/version renders nothing.
    let idle = UpdateDownload::default();
    assert_eq!(resolve_update_status_presentation(&idle, None, &messages), None);

    // Checking hides status text even if a stale status string lingers.
    let checking = UpdateDownload {
        phase: UpdatePhase::Checking,
        ..Default::default()
    };
    assert_eq!(
        resolve_update_status_presentation(&checking, Some("stale"), &messages),
        None
    );

    // Idle + UpToDate status -> green/success tone.
    let up_to_date = resolve_update_status_presentation(
        &idle,
        Some(messages.text("settings.update.upToDate")),
        &messages,
    )
    .expect("up-to-date status");
    assert_eq!(up_to_date.tone, UpdateStatusTone::Success);
    assert_eq!(up_to_date.text, messages.text("settings.update.upToDate"));
    assert_eq!(up_to_date.progress_percent, None);

    // Idle + check error -> destructive tone, error beats update_status.
    let check_error = UpdateDownload {
        phase: UpdatePhase::Idle,
        error: Some("Network offline".into()),
        ..Default::default()
    };
    let check_err_pres =
        resolve_update_status_presentation(&check_error, Some("stale ok"), &messages)
            .expect("check error");
    assert_eq!(check_err_pres.tone, UpdateStatusTone::Destructive);
    assert_eq!(check_err_pres.text, "Network offline");
    assert_eq!(check_err_pres.progress_percent, None);

    // Idle + hasUpdate (version set) -> blue/info tone.
    let idle_has_update = UpdateDownload {
        phase: UpdatePhase::Idle,
        version: Some("1.9.0".into()),
        ..Default::default()
    };
    let idle_avail = resolve_update_status_presentation(&idle_has_update, None, &messages)
        .expect("idle available");
    assert_eq!(idle_avail.tone, UpdateStatusTone::Info);
    assert!(idle_avail.text.contains("1.9.0"));

    // Available -> blue/info tone even if update_status is None.
    let mut available = UpdateDownload {
        auto_download: false,
        ..Default::default()
    };
    available.update_available("2.3.4");
    let avail_pres =
        resolve_update_status_presentation(&available, None, &messages).expect("available");
    assert_eq!(avail_pres.tone, UpdateStatusTone::Info);
    assert_eq!(
        avail_pres.text,
        messages
            .text("settings.update.available")
            .replace("{version}", "2.3.4")
    );
    assert_eq!(avail_pres.progress_percent, None);

    // Downloading takes priority over stale manualCheckStatus/error and clamps percent.
    let downloading = UpdateDownload {
        phase: UpdatePhase::Downloading,
        percent: 64,
        version: Some("2.3.4".into()),
        error: Some("old error".into()),
        ..Default::default()
    };
    let dl_pres = resolve_update_status_presentation(&downloading, Some("stale"), &messages)
        .expect("downloading");
    assert_eq!(dl_pres.tone, UpdateStatusTone::Muted);
    assert_eq!(
        dl_pres.text,
        messages
            .text("settings.update.downloading")
            .replace("{percent}", "64")
    );
    assert_eq!(dl_pres.progress_percent, Some(64));

    let clamped = UpdateDownload {
        phase: UpdatePhase::Downloading,
        percent: 150,
        ..Default::default()
    };
    assert_eq!(
        resolve_update_status_presentation(&clamped, None, &messages)
            .expect("clamped")
            .progress_percent,
        Some(100)
    );

    // Ready takes priority over stale error/status and renders green/success.
    let ready = UpdateDownload {
        phase: UpdatePhase::Ready,
        percent: 100,
        version: Some("2.3.4".into()),
        error: Some("stale error".into()),
        ..Default::default()
    };
    let ready_pres = resolve_update_status_presentation(&ready, None, &messages).expect("ready");
    assert_eq!(ready_pres.tone, UpdateStatusTone::Success);
    assert_eq!(ready_pres.text, messages.text("settings.update.readyToInstall"));
    assert_eq!(ready_pres.progress_percent, None);

    // Download Error takes priority over Available/UpToDate and falls back to localized error.
    let dl_error = UpdateDownload {
        phase: UpdatePhase::Error,
        error: Some("Checksum mismatch".into()),
        version: Some("2.3.4".into()),
        ..Default::default()
    };
    let dl_err_pres =
        resolve_update_status_presentation(&dl_error, Some("Up to date"), &messages)
            .expect("download error");
    assert_eq!(dl_err_pres.tone, UpdateStatusTone::Destructive);
    assert_eq!(dl_err_pres.text, "Checksum mismatch");

    let empty_err = UpdateDownload {
        phase: UpdatePhase::Error,
        error: None,
        ..Default::default()
    };
    assert_eq!(
        resolve_update_status_presentation(&empty_err, None, &messages)
            .expect("fallback error")
            .text,
        messages.text("settings.update.error")
    );

    // Semantic color tokens match Electron light/dark green, blue, muted, destructive.
    let dark = crate::theme::NetcattyTokens::midnight();
    let light = crate::theme::NetcattyTokens::snow();
    assert_eq!(update_status_color(UpdateStatusTone::Muted, &dark), dark.muted_foreground);
    assert_eq!(update_status_color(UpdateStatusTone::Destructive, &dark), dark.destructive);
    assert_eq!(update_status_color(UpdateStatusTone::Success, &dark), Hsla::from(rgb(0x4ADE80)));
    assert_eq!(update_status_color(UpdateStatusTone::Success, &light), Hsla::from(rgb(0x16A34A)));
    assert_eq!(update_status_color(UpdateStatusTone::Info, &dark), Hsla::from(rgb(0x60A5FA)));
    assert_eq!(update_status_color(UpdateStatusTone::Info, &light), Hsla::from(rgb(0x2563EB)));
}

#[::core::prelude::v1::test]
fn settings_259_action_buttons_cover_every_update_phase_and_installer_variant() {
    // Idle (release version): Check for Updates only.
    let idle = UpdateDownload::default();
    assert_eq!(
        resolve_update_actions_presentation(&idle, false, false, "1.2.3", false),
        UpdateActionsPresentation {
            check_button: CheckButtonState::CheckForUpdates,
            install_button: InstallButtonState::Hidden,
            show_download_now: false,
            show_manual_download: false,
        }
    );

    // Dev build ("0.0.0") uses dev fallback unless forced (probe), Checking always shows Checking.
    assert_eq!(
        resolve_update_actions_presentation(&idle, false, false, "0.0.0", false).check_button,
        CheckButtonState::ReleaseNotesDevFallback
    );
    assert_eq!(
        resolve_update_actions_presentation(&idle, false, false, "0.0.0", true).check_button,
        CheckButtonState::CheckForUpdates
    );

    // Checking: disabled Checking button only.
    let checking = UpdateDownload {
        phase: UpdatePhase::Checking,
        ..Default::default()
    };
    assert_eq!(
        resolve_update_actions_presentation(&checking, false, false, "1.2.3", false),
        UpdateActionsPresentation {
            check_button: CheckButtonState::Checking,
            install_button: InstallButtonState::Hidden,
            show_download_now: false,
            show_manual_download: false,
        }
    );

    // Available without asset: Check + Manual Download/Release Notes, no Download Now.
    let available = UpdateDownload {
        phase: UpdatePhase::Available,
        version: Some("1.3.0".into()),
        ..Default::default()
    };
    assert_eq!(
        resolve_update_actions_presentation(&available, false, false, "1.2.3", false),
        UpdateActionsPresentation {
            check_button: CheckButtonState::CheckForUpdates,
            install_button: InstallButtonState::Hidden,
            show_download_now: false,
            show_manual_download: true,
        }
    );

    // Available with asset: Check + Download Now + Manual Download/Release Notes.
    assert_eq!(
        resolve_update_actions_presentation(&available, true, false, "1.2.3", false),
        UpdateActionsPresentation {
            check_button: CheckButtonState::CheckForUpdates,
            install_button: InstallButtonState::Hidden,
            show_download_now: true,
            show_manual_download: true,
        }
    );

    // Downloading: all action buttons hidden while progress bar runs.
    let downloading = UpdateDownload {
        phase: UpdatePhase::Downloading,
        percent: 45,
        ..Default::default()
    };
    assert_eq!(
        resolve_update_actions_presentation(&downloading, true, true, "1.2.3", false),
        UpdateActionsPresentation {
            check_button: CheckButtonState::Hidden,
            install_button: InstallButtonState::Hidden,
            show_download_now: false,
            show_manual_download: false,
        }
    );

    // Ready: RestartNow when native installer exists, ManualInstall otherwise; disabled when installing.
    let mut ready = UpdateDownload {
        phase: UpdatePhase::Ready,
        percent: 100,
        installing: false,
        ..Default::default()
    };
    assert_eq!(
        resolve_update_actions_presentation(&ready, true, true, "1.2.3", false),
        UpdateActionsPresentation {
            check_button: CheckButtonState::Hidden,
            install_button: InstallButtonState::RestartNow { disabled: false },
            show_download_now: false,
            show_manual_download: false,
        }
    );
    ready.installing = true;
    assert_eq!(
        resolve_update_actions_presentation(&ready, true, false, "1.2.3", false),
        UpdateActionsPresentation {
            check_button: CheckButtonState::Hidden,
            install_button: InstallButtonState::ManualInstall { disabled: true },
            show_download_now: false,
            show_manual_download: false,
        }
    );

    // Download Error: Check + (Download Now if asset) + Manual Download/Release Notes.
    let dl_error = UpdateDownload {
        phase: UpdatePhase::Error,
        error: Some("timeout".into()),
        ..Default::default()
    };
    assert_eq!(
        resolve_update_actions_presentation(&dl_error, true, true, "1.2.3", false),
        UpdateActionsPresentation {
            check_button: CheckButtonState::CheckForUpdates,
            install_button: InstallButtonState::Hidden,
            show_download_now: true,
            show_manual_download: true,
        }
    );
    assert_eq!(
        resolve_update_actions_presentation(&dl_error, false, false, "1.2.3", false),
        UpdateActionsPresentation {
            check_button: CheckButtonState::CheckForUpdates,
            install_button: InstallButtonState::Hidden,
            show_download_now: false,
            show_manual_download: true,
        }
    );

    // Check error (phase == Idle, error == Some): Check + Manual Download/Release Notes.
    let check_error = UpdateDownload {
        phase: UpdatePhase::Idle,
        error: Some("offline".into()),
        ..Default::default()
    };
    assert_eq!(
        resolve_update_actions_presentation(&check_error, false, false, "1.2.3", false),
        UpdateActionsPresentation {
            check_button: CheckButtonState::CheckForUpdates,
            install_button: InstallButtonState::Hidden,
            show_download_now: false,
            show_manual_download: true,
        }
    );
}
