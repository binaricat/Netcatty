use super::*;

impl SettingsWindowView {
    pub(in crate::chrome::settings) fn apply_global_hotkey(
        &mut self,
        enabled: bool,
        chord: String,
        cx: &mut Context<Self>,
    ) {
        use crate::shell::global_hotkey::sync_from_settings;
        self.cancel_shortcut_recording();
        let result = sync_from_settings(enabled, Some(&chord), cx);
        self.state.global_hotkey_error = result.error;
        if result.success {
            self.state.global_hotkey_enabled = enabled;
            self.state.global_hotkey = chord;
            self.persist_settings(cx);
        } else if self.state.global_hotkey_enabled && chord != self.state.global_hotkey {
            // Registration releases the old combination before trying the new one.
            let restored = sync_from_settings(true, Some(&self.state.global_hotkey), cx);
            let messages = crate::chrome::i18n::Messages::current(cx);
            let outcome = messages.text(if restored.success {
                "settings.globalHotkey.restored"
            } else {
                "settings.globalHotkey.restoreFailed"
            });
            self.state.global_hotkey_error = Some(format!(
                "{chord}: {} · {outcome} {}",
                self.state.global_hotkey_error.take().unwrap_or_default(),
                restored.error.unwrap_or_default()
            ));
        }
        cx.notify();
    }

    pub(in crate::chrome::settings) fn sync_release_notice(&mut self, cx: &mut Context<Self>) {
        use crate::shell::AvailableUpdateState;
        if !matches!(
            self.state.update_download.phase,
            UpdatePhase::Idle | UpdatePhase::Available
        ) || self.state.update_asset.is_some()
        {
            return;
        }
        let Some(notice) = cx.try_global::<AvailableUpdateState>() else {
            return;
        };
        let version = notice.latest_version.clone().filter(|_| !notice.dismissed);
        if version == self.state.update_download.version {
            return;
        }
        self.update_badge_timer = None;
        self.state.update_download = Default::default();
        self.state.update_status = version.map(|v| {
            self.state.update_download.auto_download = false;
            self.state.update_download.update_available(v.clone());
            crate::chrome::i18n::Messages::current(cx)
                .text("settings.update.available")
                .replace("{version}", &v)
        });
        cx.notify();
    }

    pub(in crate::chrome::settings) fn check_release(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.state.update_download.phase,
            UpdatePhase::Checking | UpdatePhase::Downloading | UpdatePhase::Ready
        ) {
            return;
        }
        self.state.update_download = Default::default();
        self.state.update_status = None;
        self.state.update_asset = None;
        self.state.update_manual_install = None;
        self.state.update_package = None;
        cx.notify();
        let current = env!("CARGO_PKG_VERSION");
        #[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
        let current = if crate::upgrade_startup::probe::event("manual") { "1.0.0" } else { current };
        #[cfg(all(test, feature = "ui-tests", target_os = "macos"))]
        let fixture = cx.try_global::<crate::runtime::app_update::Loopback>().cloned();
        #[cfg(all(test, feature = "ui-tests", target_os = "macos"))]
        let current = if fixture.is_some() { "1.0.0" } else { current };
        if current.is_empty() || current == "0.0.0" {
            cx.open_url(&release_check::release_url(None));
            return;
        }
        self.update_badge_timer = None;
        let epoch = crate::shell::ReleaseCheckEpoch::begin(cx);
        self.state.update_download.phase = UpdatePhase::Checking;
        let job = crate::tokio_bridge::TokioRuntime::spawn(cx, async move {
            #[cfg(all(target_os = "macos", feature = "native-successor-lab"))]
            if crate::runtime::app_update::native_lab::active() {
                return crate::runtime::app_update::native_lab::announcement(current).await;
            }
            #[cfg(all(test, feature = "ui-tests", target_os = "macos"))]
            if let Some(source) = fixture { return Some(source.2); }
            let response = super::super::tab_ai::http_get_with_headers(
                release_check::ELECTRON_RELEASE_API.into(),
                [
                    (
                        "Accept".to_owned(),
                        "application/vnd.github.v3+json".to_owned(),
                    ),
                    ("User-Agent".to_owned(), "netcatty".to_owned()),
                ]
                .into_iter()
                .collect(),
                false,
            )
            .await;
            if !response.ok { return None; }
            crate::runtime::app_update::announcement(&response.data, current).await
        });
        self.bg_tasks.push(cx.spawn(async move |view, cx| {
            let response = job.await.ok();
            let _ = view.update(cx, |view, cx| {
                if !epoch.current(cx) {
                    view.state.update_download = Default::default();
                    view.sync_release_notice(cx);
                    cx.notify();
                    return;
                }
                view.apply_announcement(current, response.flatten(), cx);
            });
        }));
    }

    #[cfg(test)]
    pub(crate) fn apply_release_check(
        &mut self,
        current: &str,
        data: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.apply_announcement(current, data.as_deref().and_then(|s| release_check::parse_github_release(s).ok()), cx);
    }

    fn apply_announcement(&mut self, current: &str, release: Option<release_check::ReleaseInfo>, cx: &mut Context<Self>) {
        if matches!(
            self.state.update_download.phase,
            UpdatePhase::Downloading | UpdatePhase::Ready
        ) {
            return;
        }
        self.update_badge_timer = None;
        let messages = crate::chrome::i18n::Messages::current(cx);
        self.state.update_download = Default::default();
        self.state.update_asset = None;
        self.state.update_manual_install = None;
        cx.notify();
        self.state.update_package = None;
        let Some(release) = release else {
            let error = messages.text("settings.update.error").to_owned();
            self.state.update_download.error = Some(error.clone());
            self.state.update_status = Some(error);
            return;
        };
        let checked = crate::runtime::settings_runtime::release_cache::now_ms();
        cx.set_global(crate::shell::LastReleaseCheck(checked));
        if let Some(sr) = self.settings_runtime.as_mut() {
            if let Err(error) = sr.record_release(&release, checked) {
                eprintln!("Could not cache update information: {error}");
            }
        }
        if !release_check::has_newer_release(current, &release)
            || self
                .settings_runtime
                .as_ref()
                .is_some_and(|s| s.dismissed_release(&release.version))
        {
            cx.set_global(crate::shell::AvailableUpdateState::default());
            self.state.update_status = Some(messages.text("settings.update.upToDate").to_owned());
            self.update_badge_timer = Some(cx.spawn(async move |view, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(5))
                    .await;
                let _ = view.update(cx, |view, cx| {
                    if view.state.update_download.phase == UpdatePhase::Idle
                        && view.state.update_download.error.is_none()
                    {
                        view.state.update_status = None;
                        cx.notify();
                    }
                });
            }));
            return;
        }
        self.state.update_manual_install =
            crate::runtime::app_update::select_manual_install(&release);
        self.state.update_asset = if let Some(manual) = &self.state.update_manual_install {
            Some(manual.asset().clone())
        } else {
            release_check::select_update_asset(
                &release,
                std::env::consts::OS,
                std::env::consts::ARCH,
            )
        };
        // V2 is a verified manual-download/reveal route only. Preserve
        // the existing automatic-download preference for macOS v1.
        self.state.update_download.auto_download = self.state.auto_update_enabled
            && self.state.update_asset.is_some()
            && self.state.update_manual_install.is_none();
        self.state.update_status =
            Some(messages.text("settings.update.available").replace("{version}", &release.version));
        self.state
            .update_download
            .update_available(release.version.clone());
        cx.set_global(crate::shell::AvailableUpdateState {
            latest_version: Some(release.version),
            release_url: Some(release.html_url),
            dismissed: false,
        });
        if self.state.update_download.auto_download {
            self.download_release(cx);
        }
    }

    pub(super) fn toggle_login_start(&mut self, cx: &mut Context<Self>) {
        if !self.state.auto_launch_supported {
            return;
        }
        use crate::shell::auto_launch::{os_auto_launch_enabled, sync_os_auto_launch};
        let requested = !self.state.auto_launch_enabled;
        let result = sync_os_auto_launch(requested);
        let current = os_auto_launch_enabled();
        self.state.auto_launch_supported = matches!(current, Ok(Some(_)));
        if let Ok(Some(enabled)) = &current {
            self.state.auto_launch_enabled = *enabled;
            self.persist_settings(cx);
        }
        if let Err(error) = result.and(current) {
            crate::chrome::overlays::toast_error(
                error,
                Some(
                    crate::chrome::i18n::Messages::current(cx)
                        .text("settings.autoLaunch.title")
                        .into(),
                ),
            );
        }
        cx.notify();
    }

    pub(crate) fn toggle_system_unlock(&mut self, cx: &mut Context<Self>) {
        use crate::shell::app_lock_runtime::{AppLockRuntime, SetSystemUnlockAction};
        if self.state.system_unlock_busy {
            return;
        }
        self.refresh_system_unlock_status();
        let can_lock = self.state.app_lock_enabled;
        let currently_enabled = self.state.system_unlock_enabled;
        let desired_enabled = !currently_enabled;
        let desired_auto_prompt = if desired_enabled {
            self.state.system_unlock_auto_prompt_enabled
        } else {
            false
        };
        let rt = AppLockRuntime::new();
        match rt.plan_set_system_unlock_enabled(
            can_lock,
            currently_enabled,
            desired_enabled,
            desired_auto_prompt,
            false,
            false,
        ) {
            Ok(SetSystemUnlockAction::Disable) => {
                self.state.system_unlock_enabled = false;
                self.state.system_unlock_auto_prompt_enabled = false;
                self.state.system_unlock_error = None;
                self.persist_settings(&*cx);
                if let Some(sr) = self.settings_runtime.as_ref() {
                    cx.set_global(crate::runtime::settings_runtime::LockSettingsChanged(
                        sr.root_dir().into(),
                    ));
                }
                cx.notify();
            }
            Ok(SetSystemUnlockAction::UpdateAutoPromptOnly {
                auto_prompt_enabled,
            }) => {
                self.state.system_unlock_auto_prompt_enabled = auto_prompt_enabled;
                self.state.system_unlock_error = None;
                self.persist_settings(&*cx);
                if let Some(sr) = self.settings_runtime.as_ref() {
                    cx.set_global(crate::runtime::settings_runtime::LockSettingsChanged(
                        sr.root_dir().into(),
                    ));
                }
                cx.notify();
            }
            Ok(SetSystemUnlockAction::RequireLivePrompt {
                auto_prompt_enabled,
            }) => {
                let provider = std::sync::Arc::clone(&self.system_auth_provider);
                self.state.system_unlock_busy = true;
                self.state.system_unlock_error = None;
                cx.notify();
                let work =
                    crate::tokio_bridge::TokioRuntime::handle(cx).spawn_blocking(move || {
                        AppLockRuntime::confirm_enable_system_unlock(provider.as_ref())
                    });
                self.bg_tasks.push(cx.spawn(async move |view, cx| {
                    let outcome = work.await.unwrap_or_else(|_| {
                        Err(crate::shell::app_lock_system_auth::SystemAuthError::Failed)
                    });
                    let _ = view.update(cx, |this, cx| {
                        this.state.system_unlock_busy = false;
                        match outcome {
                            Ok(status) => {
                                this.state.system_unlock_supported = status.supported;
                                this.state.system_unlock_available = status.supported && status.available;
                                this.state.system_unlock_label = status.label;
                                this.state.system_unlock_enabled = true;
                                this.state.system_unlock_auto_prompt_enabled = auto_prompt_enabled;
                                this.state.system_unlock_error = None;
                                this.persist_settings(&*cx);
                                if let Some(sr) = this.settings_runtime.as_ref() {
                                    cx.set_global(
                                        crate::runtime::settings_runtime::LockSettingsChanged(
                                            sr.root_dir().into(),
                                        ),
                                    );
                                }
                            }
                            Err(err) => {
                                this.state.system_unlock_error = match err {
                                    #[cfg(any(test, target_os = "macos"))]
                                    crate::shell::app_lock_system_auth::SystemAuthError::Cancelled => None,
                                    other => Some(other.as_str().to_owned()),
                                };
                            }
                        }
                        cx.notify();
                    });
                }));
            }
            Err(err) => {
                self.state.system_unlock_error = Some(err.as_str().to_owned());
                cx.notify();
            }
        }
    }

    pub(crate) fn toggle_system_unlock_auto_prompt(&mut self, cx: &mut Context<Self>) {
        if !self.state.app_lock_enabled || !self.state.system_unlock_enabled {
            return;
        }
        self.state.system_unlock_auto_prompt_enabled =
            !self.state.system_unlock_auto_prompt_enabled;
        self.state.system_unlock_error = None;
        self.persist_settings(&*cx);
        if let Some(sr) = self.settings_runtime.as_ref() {
            cx.set_global(crate::runtime::settings_runtime::LockSettingsChanged(
                sr.root_dir().into(),
            ));
        }
        cx.notify();
    }

    pub(super) fn download_release(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.state.update_download.phase, UpdatePhase::Available | UpdatePhase::Downloading | UpdatePhase::Error) {
            return;
        }
        if let Some(asset) = self.state.update_asset.clone() {
            if !crate::runtime::app_update::selection_current(&asset, self.state.update_manual_install.as_ref()) {
                self.invalidate_update_selection(cx);
                return;
            }
            let update = &mut self.state.update_download;
            update.error = None;
            update.phase = UpdatePhase::Downloading;
            update.progress(0.0, 0, 0, asset.size);
            self.state.update_package = None;
            self.begin_package_download(
                asset.url,
                Some(asset.sha256),
                asset.size,
                asset.name,
                false,
                cx,
            );
        }
    }

    pub(super) fn handoff_release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::runtime::app_update;
        if self.state.update_download.phase != UpdatePhase::Ready || self.state.update_download.installing {
            return;
        }
        if self.warn_unsaved_update(cx) {
            return;
        }
        let (Some(path), Some(asset)) = (self.state.update_package.clone(), self.state.update_asset.clone()) else {
            self.fail_handoff(cx);
            return;
        };
        let manual = self.state.update_manual_install.clone();
        if !app_update::selection_current(&asset, manual.as_ref()) {
            self.invalidate_update_selection(cx);
            return;
        }
        let version = self.state.update_download.version.clone();
        let handle = window.window_handle();
        let prepare = app_update::installer_for(&asset, manual.as_ref());
        let answer = if prepare.is_some() {
            if !self.update_exit_ready(handle, cx) { return; }
            let Some(version) = version.as_deref() else { self.fail_handoff(cx); return; };
            let messages = crate::chrome::i18n::Messages::current(cx);
            Some(window.prompt(PromptLevel::Warning,
                &messages.text("update.readyToInstall.message").replace("{version}", version), None,
                &[PromptButton::ok(messages.text("settings.update.restartNow")),
                  PromptButton::cancel(messages.text("common.cancel"))], cx))
        } else { None };
        self.state.update_download.installing = true;
        cx.notify();
        self.update_download_task = Some(cx.spawn(async move |view, cx| {
            let current = |view: &Self| {
                view.state.update_download.phase == UpdatePhase::Ready
                    && view.state.update_package.as_ref() == Some(&path)
                    && view.state.update_asset.as_ref() == Some(&asset)
                    && view.state.update_manual_install == manual
                    && view.state.update_download.version == version
            };
            if let Some(answer) = answer {
                let confirmed = matches!(answer.await, Ok(0));
                if !view.update(cx, |view, cx| {
                    if confirmed && current(view) && view.update_exit_ready(handle, cx) { return true; }
                    view.state.update_download.installing = false;
                    cx.notify();
                    false
                }).unwrap_or(false) { return; }
            }
            let candidate = (path.clone(), asset.clone(), version.clone());
            let verified = cx.background_executor().spawn(async move {
                let (path, asset, version) = candidate;
                if !app_update::verify_package(&path, &asset) {
                    app_update::discard_invalid_download(&path, &asset);
                    return Err(());
                }
                prepare.map(|start| start(&path, version.as_deref().ok_or(())?, &asset.sha256).map_err(|_| ())).transpose()
            }).await;
            let _ = view.update(cx, |view, cx| {
                view.state.update_download.installing = false;
                cx.notify();
                if !current(view) { return; }
                if !app_update::selection_current(&asset, manual.as_ref()) {
                    view.invalidate_update_selection(cx);
                    return;
                }
                match verified {
                    Ok(Some(authorize)) => view.authorize_update(handle, authorize, cx),
                    Ok(None) if !view.warn_unsaved_update(cx) => {
                        #[cfg(not(test))]
                        cx.reveal_path(&path);
                        #[cfg(test)]
                        cx.set_global(crate::runtime::app_update::RevealedPackage(path.clone()));
                    }
                    Ok(None) => (),
                    Err(()) => view.fail_handoff(cx),
                }
            });
        }));
    }

    pub(crate) fn authorize_update(
        &mut self,
        handle: AnyWindowHandle,
        authorize: crate::runtime::app_update::Authorize,
        cx: &mut Context<Self>,
    ) {
        if !self.update_exit_ready(handle, cx) { return; }
        if authorize().is_ok() {
            cx.quit();
        } else {
            self.fail_handoff(cx);
        }
    }

    fn update_exit_ready(&self, handle: AnyWindowHandle, cx: &mut Context<Self>) -> bool {
        if self.warn_unsaved_update(cx) { return false; }
        if crate::shell::tray::update_exit_ready(handle, cx) { return true; }
        let messages = crate::chrome::i18n::Messages::current(cx);
        crate::chrome::overlays::toast_warning(messages.text("update.exitBlocked"), None);
        false
    }

    fn warn_unsaved_update(&self, cx: &mut Context<Self>) -> bool {
        if self.lock_screen.main_has_unsaved_editors(cx)
            || crate::shell::tray::any_window_has_unsaved_editors(cx)
        {
            let messages = crate::chrome::i18n::Messages::current(cx);
            crate::chrome::overlays::toast_warning(
                messages.text("update.needsSave.message"),
                Some(messages.text("update.needsSave.title").into()),
            );
            return true;
        }
        false
    }

    pub(in crate::chrome::settings) fn invalidate_update_selection(&mut self, cx: &mut Context<Self>) {
        self.state.update_asset = None;
        self.state.update_manual_install = None;
        self.fail_handoff(cx);
    }

    fn fail_handoff(&mut self, cx: &mut Context<Self>) {
        let messages = crate::chrome::i18n::Messages::current(cx);
        let error = messages.text("update.downloadFailed.message").to_owned();
        self.state.update_package = None;
        self.state.update_download.installing = true;
        if self.state.update_download.fail(error.clone()) {
            self.state.update_status = Some(error.clone());
            crate::chrome::overlays::toast_error(
                error,
                Some(messages.text("update.downloadFailed.title").into()),
            );
            cx.refresh_windows();
            cx.notify();
        }
    }
}
