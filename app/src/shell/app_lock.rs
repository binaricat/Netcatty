use super::*;
use crate::chrome::overlays::AppLockResetPrompt;

pub(crate) type LockScreenSnapshot = Option<(crate::theme::NetcattyTokens, AppLockOverlayState)>;
impl NetcattyShell {
    pub(super) fn lock_on_background_hide(&mut self, cx: &mut Context<Self>) {
        self.refresh_lock_preferences(cx);
        if self.app_locked
            || self.app_lock_state.idle_timeout_minutes == 0
            || !self
                .settings_runtime
                .as_ref()
                .is_some_and(|s| s.is_app_lock_configured())
        {
            return;
        }
        self.lock_profile(AppLockReason::Background, cx);
    }

    pub(super) fn idle_lock_remaining_ms(&self, cx: &App) -> Option<u64> {
        self.app_lock_runtime.read(cx).idle_remaining_ms(
            self.app_lock_state.idle_timeout_minutes,
            self.settings_runtime.as_ref().is_some_and(|rt| rt.is_app_lock_configured()),
            app_lock_runtime::now_epoch_ms(),
        )
    }

    pub(super) fn record_lock_activity(&mut self, cx: &mut Context<Self>) {
        if self.app_lock_runtime.read(cx).is_locked() {
            return;
        }
        // The first focus or input after sleep can arrive ahead of the timer.
        // Do not let that event extend a deadline that has already elapsed.
        if self.idle_lock_remaining_ms(cx) == Some(0) {
            self.lock_profile(AppLockReason::Idle, cx);
            cx.stop_propagation();
            return;
        }
        let now = Instant::now();
        let last = self.app_lock_state.last_activity_at;
        self.app_lock_state.record_activity(now);
        if self.app_lock_state.last_activity_at != last {
            self.app_lock_runtime.update(cx, |runtime, _| {
                runtime.record_activity(app_lock_runtime::now_epoch_ms());
            });
        }
    }

    pub(super) fn lock_profile(&mut self, reason: AppLockReason, cx: &mut Context<Self>) {
        let snapshot = self.app_lock_runtime.update(cx, |runtime, cx| {
            let previous = runtime.version();
            let snapshot = runtime.lock(reason, app_lock_runtime::now_epoch_ms());
            if snapshot.version != previous {
                cx.notify();
            }
            snapshot
        });
        self.apply_profile_lock(snapshot, cx);
    }

    pub(super) fn apply_profile_lock(
        &mut self, snapshot: app_lock_runtime::AppLockRuntimeSnapshot, cx: &mut Context<Self>,
    ) {
        if self.app_locked == snapshot.locked && self.app_lock_state.reason == snapshot.reason {
            return;
        }
        self.app_locked = snapshot.locked;
        if snapshot.locked {
            self.dismiss_plugin_prompts_for_lock(cx);
            if self.plugin_import.take().is_some() {
                self.vault_modal = None;
            }
            crate::runtime::plugin_host_views::update_visibility(false, true, cx);
        }
        if snapshot.locked {
            self.app_lock_state.reason = snapshot.reason;
            self.app_lock_presented = false;
            self.app_lock_state.error = None;
            self.app_lock_state.reset_prompt = Default::default();
            self.app_lock_state.is_resetting = false;
            self.workspace_add_dialog = None;
            self.top_bar_popover = None;
            self.quick_controls.on_close();
            self.tab_context_menu = None;
            self.host_context_menu = None;
            self.vault_dropdown = None;
            HostAsideInteractiveState::close_open_menu(self.input_owner, cx);
            self.quick_switcher_open = false;
            self.quick_connect.open = false;
            self.maybe_schedule_auto_system_unlock(cx);
        } else {
            self.start_desktop_history(cx);
            self.restore_sync_session(cx);
            self.last_auto_prompted_lock_epoch = None;
            self.app_lock_state.reset_transient_on_unlock();
            self.mount_restored_terminals(cx);
            self.finish_startup_landing(cx);
            self.start_saved_forwards(cx);
            self.apply_deferred_tray_forwards(cx);
        }
        cx.notify();
    }

    pub(super) fn use_lock_password(&mut self, cx: &mut Context<Self>) {
        self.app_lock_state.password_fallback = true;
        self.app_lock_state.auto_prompt_pending = false;
        self.app_lock_state.system_unlock_error = None;
        cx.notify();
    }

    /// Official `AppLockOverlay.tsx:238-281` auto-prompt: trigger a debounced one-shot
    /// `request_system_unlock` per lock epoch when `system_unlock_auto_prompt_enabled` is true.
    pub(crate) fn maybe_schedule_auto_system_unlock(&mut self, cx: &mut Context<Self>) {
        if !self.app_locked
            || !self.app_lock_state.system_unlock_enabled
            || !self.app_lock_state.system_unlock_auto_prompt_enabled
            || !self.app_lock_state.system_unlock_available
            || self.app_lock_state.shows_password()
            || self.app_lock_state.is_system_unlocking
        {
            return;
        }
        let epoch = self.app_lock_runtime.read(cx).version();
        if self.last_auto_prompted_lock_epoch == Some(epoch) {
            return;
        }
        self.last_auto_prompted_lock_epoch = Some(epoch);
        self.app_lock_state.auto_prompt_pending = true;
        cx.spawn(async move |owner, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(1200))
                .await;
            let _ = owner.update(cx, |shell, cx| {
                if shell.app_lock_runtime.read(cx).version() != epoch || !shell.app_lock_state.auto_prompt_pending {
                    return;
                }
                shell.app_lock_state.auto_prompt_pending = false;
                cx.notify();
                if shell.app_locked
                    && shell.app_lock_state.system_unlock_enabled
                    && shell.app_lock_state.system_unlock_auto_prompt_enabled
                    && shell.app_lock_state.system_unlock_available
                    && !shell.app_lock_state.shows_password()
                    && !shell.app_lock_state.is_system_unlocking
                {
                    shell.request_system_unlock(cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn lock_screen_snapshot(&self, cx: &App) -> LockScreenSnapshot {
        self.app_locked.then(|| {
            (
                self.appearance.read(cx).tokens(),
                self.app_lock_state.clone(),
            )
        })
    }
    pub(super) fn submit_lock_password(
        &mut self,
        reset: Option<std::rc::Rc<AppLockResetPrompt>>,
        input: Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.app_locked || self.app_lock_state.is_submitting || self.app_lock_state.is_resetting
        {
            return;
        }
        // The password form's submit activation dismisses a recorder in the
        // submitting window, independently of whether authentication succeeds.
        self.cancel_snippet_recording_in_window(window, cx);
        let epoch = self.app_lock_runtime.read(cx).version();
        let candidate = input.read(cx).value().to_string();
        if candidate.is_empty() {
            if let Some(prompt) = reset {
                prompt.error.set(true);
            } else {
                self.app_lock_state.error = Some(AppLockUnlockError::Empty);
            }
            cx.notify();
            return;
        }
        let Some(profile) = self
            .settings_runtime
            .as_ref()
            .map(|s| s.root_dir().to_owned())
        else {
            return;
        };
        self.app_lock_state.is_resetting = reset.is_some();
        self.app_lock_state.is_submitting = reset.is_none();
        self.app_lock_state.error = None;
        let runtime = self.app_lock_runtime.clone();
        if let Some(prompt) = reset {
            prompt.error.set(false);
            let dir = profile.clone();
            let work = TokioRuntime::handle(cx).spawn_blocking(move || {
                SettingsRuntime::open_in_dir(profile)?.clear_app_lock(&candidate)
            });
            cx.spawn(async move |owner, cx| {
                let cleared = work.await.is_ok_and(|result| result.is_ok())
                    && SettingsRuntime::open_in_dir(dir.clone()).is_ok_and(|rt| !rt.is_app_lock_configured());
                if cleared {
                    runtime.update(cx, |rt, cx| {
                        rt.unlock(app_lock_runtime::now_epoch_ms());
                        cx.notify();
                    });
                    cx.update(|cx| cx.set_global(crate::runtime::settings_runtime::LockSettingsChanged(dir)));
                }
                let _ = owner.update(cx, |shell, cx| {
                    shell.app_lock_state.is_resetting = false;
                    if cleared {
                        toast_success("App Lock has been reset.", None);
                    } else {
                        prompt.error.set(true);
                    }
                    cx.notify();
                });
            }).detach();
        } else {
            let expected = self.settings_runtime.as_ref().and_then(|rt| rt.app_lock_verifier().cloned());
            let (mut receiver, sender) = runtime.update(cx, |rt, _| rt.password_attempt());
            if let Some(sender) = sender {
                let work = TokioRuntime::handle(cx).spawn_blocking(move || {
                    let mut settings = SettingsRuntime::open_in_dir(profile).ok()?;
                    let accepted = expected.is_some()
                        && settings.app_lock_verifier() == expected.as_ref()
                        && settings.verify_app_lock_password(&candidate);
                    settings.refresh_lock_settings().ok()?;
                    Some(accepted && settings.app_lock_verifier() == expected.as_ref())
                });
                let shared = runtime.clone();
                cx.spawn(async move |_, cx| {
                    let verified = work.await.ok().flatten() == Some(true);
                    let (unlocked, delay_ms) = shared.update(cx, |rt, cx| {
                        if rt.version() != epoch || !rt.is_locked() {
                            return (false, 0);
                        }
                        if verified {
                            rt.unlock(app_lock_runtime::now_epoch_ms());
                            cx.notify();
                            (true, 0)
                        } else {
                            (false, rt.record_password_unlock_failure())
                        }
                    });
                    if delay_ms > 0 {
                        cx.background_executor().timer(std::time::Duration::from_millis(delay_ms)).await;
                    }
                    shared.update(cx, |rt, _| rt.finish_password_attempt(epoch));
                    let _ = sender.send(Some(unlocked));
                }).detach();
            }
            let submitting_window = window.window_handle();
            cx.spawn(async move |owner, cx| {
                let accepted = receiver.wait_for(|result| result.is_some()).await
                    .is_ok_and(|result| *result == Some(true));
                let _ = owner.update(cx, |shell, cx| {
                    shell.app_lock_state.is_submitting = false;
                    if accepted {
                        let _ = submitting_window.update(cx, |_, w, cx| {
                            input.update(cx, |input, cx| input.set_value("", w, cx));
                        });
                    } else if runtime.read(cx).version() == epoch && runtime.read(cx).is_locked() {
                        shell.app_lock_state.error = Some(AppLockUnlockError::Incorrect);
                    }
                    cx.notify();
                });
            }).detach();
        }
        cx.notify();
    }

    /// Official `requestSystemUnlock()` (`appLockRuntimeBridge.cjs:773-829`, `11d1-017`/`11d1-035`):
    /// single in-flight biometric prompt across windows with lock-version epoch & disabled-mid-prompt guards.
    pub(super) fn request_system_unlock(&mut self, cx: &mut Context<Self>) {
        self.refresh_lock_preferences(cx);
        let can_lock = self
            .settings_runtime
            .as_ref()
            .is_some_and(|s| s.is_app_lock_configured());
        let sys_enabled = self.app_lock_state.system_unlock_enabled;
        if self.app_lock_runtime.read(cx).is_system_unlock_in_flight() {
            return;
        }
        let epoch = match self
            .app_lock_runtime
            .update(cx, |runtime, _| runtime.begin_system_unlock_epoch(can_lock, sys_enabled))
        {
            Ok(epoch) => epoch,
            Err(err) => {
                self.app_lock_state.password_fallback = true;
                self.app_lock_state.system_unlock_error = Some(err.as_str().to_owned());
                cx.notify();
                return;
            }
        };
        let provider = Arc::clone(&self.system_auth_provider);
        self.app_lock_state.is_system_unlocking = true;
        self.app_lock_state.system_unlock_error = None;
        let runtime = self.app_lock_runtime.clone();
        let work = TokioRuntime::handle(cx)
            .spawn_blocking(move || provider.request_unlock("Unlock Netcatty"));
        cx.spawn(async move |this, cx| {
            let auth_result = work.await.unwrap_or_else(|_| {
                crate::shell::app_lock_system_auth::SystemAuthUnlockResult::err(
                    crate::shell::app_lock_system_auth::SystemAuthError::Failed,
                )
            });
            let owner_update = this.update(cx, |owner, cx| {
                owner.refresh_lock_preferences(cx);
                let still_can_lock = owner
                    .settings_runtime
                    .as_ref()
                    .is_some_and(|s| s.is_app_lock_configured());
                let still_enabled = owner.app_lock_state.system_unlock_enabled;
                let now_ms = crate::shell::app_lock_runtime::now_epoch_ms();
                let (outcome, snapshot) = owner.app_lock_runtime.update(cx, |runtime, cx| {
                    let outcome = runtime.complete_system_unlock_epoch(epoch, auth_result, still_can_lock, still_enabled, now_ms);
                    if outcome.ok { cx.notify(); }
                    (outcome, runtime.snapshot())
                });
                owner.app_lock_state.is_system_unlocking = false;
                if outcome.ok {
                    owner.apply_profile_lock(snapshot, cx);
                } else if snapshot.locked && snapshot.version == epoch {
                    // Electron shows the password fallback message even on cancellation.
                    // A completed prompt must never annotate a subsequent lock screen.
                    owner.app_lock_state.password_fallback = true;
                    owner.app_lock_state.system_unlock_error = outcome.error.map(|e| e.as_str().to_owned());
                }
                cx.notify();
            });
            if owner_update.is_err() {
                runtime.update(cx, |runtime, _| runtime.release_system_unlock_epoch(epoch));
            }
        })
        .detach();
        cx.notify();
    }
}

/// Secondary windows share the main window's lock state but own their text input and focus.
pub(crate) struct SecondaryWindowLock {
    owner: WeakEntity<NetcattyShell>,
    input: Entity<InputState>,
    focus_handles: AppLockFocusHandles,
    _events: Vec<Subscription>,
    presented: bool,
    snapshot: std::rc::Rc<std::cell::RefCell<LockScreenSnapshot>>,
}
impl SecondaryWindowLock {
    pub(crate) fn main_has_unsaved_editors(&self, cx: &App) -> bool {
        self.owner
            .upgrade()
            .is_some_and(|shell| shell.read(cx).editor_state.has_unsaved_editors())
    }

    pub(crate) fn new<V: 'static>(
        owner: Entity<NetcattyShell>,
        mut initial: LockScreenSnapshot,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let labels = crate::chrome::i18n::Messages::current(cx);
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(labels.text("appLock.passwordPlaceholder"))
                .masked(true)
        });
        let weak = owner.downgrade();
        if let Some((_, state)) = &mut initial {
            state.reset_prompt = Default::default();
        }
        let snapshot = std::rc::Rc::new(std::cell::RefCell::new(initial));
        let cache = snapshot.clone();
        let mut was_locked = cache.borrow().is_some();
        let watching = input.clone();
        let changes = cx.observe_in(&owner, window, move |_, shell, w, cx| {
            let mut next = shell.read(cx).lock_screen_snapshot(cx);
            // Keep this window’s reset panel only while its overlay remains mounted.
            if let Some((_, state)) = &mut next {
                state.reset_prompt = cache.borrow().as_ref()
                    .map(|(_, prior)| prior.reset_prompt.clone())
                    .unwrap_or_default();
            }
            let locked = next.is_some();
            *cache.borrow_mut() = next;
            if was_locked && !locked {
                watching.update(cx, |s, cx| s.set_value("", w, cx));
            }
            if locked || was_locked {
                cx.notify();
            }
            was_locked = locked;
        });
        let activation_owner = weak.clone();
        let activation = cx.observe_window_activation(window, move |_, window, cx| {
            if window.is_window_active() {
                Self::record_activity(&activation_owner, cx);
            }
        });
        let target = weak.clone();
        let input_events = cx.subscribe_in(
            &input,
            window,
            move |_, field, event: &InputEvent, w, cx| {
                let _ = target.update(cx, |shell, cx| match event {
                    InputEvent::PressEnter { .. } => {
                        shell.submit_lock_password(None, field.clone(), w, cx)
                    }
                    InputEvent::Change
                        if shell.app_locked && shell.app_lock_state.error.is_some() =>
                    {
                        shell.app_lock_state.error = None;
                        cx.notify();
                    }
                    _ => {}
                });
            },
        );
        let focus_handles = AppLockFocusHandles::new(cx);
        Self {
            owner: weak,
            input,
            focus_handles,
            _events: vec![changes, input_events, activation],
            presented: false,
            snapshot,
        }
    }

    fn record_activity(owner: &WeakEntity<NetcattyShell>, cx: &mut App) {
        let _ = owner.update(cx, |shell, cx| shell.record_lock_activity(cx));
    }

    pub(crate) fn track_activity<E: InteractiveElement>(&self, element: E) -> E {
        let mouse = self.owner.clone();
        let key = self.owner.clone();
        let scroll = self.owner.clone();
        element
            .capture_any_mouse_down(move |_, _, cx| Self::record_activity(&mouse, cx))
            .capture_key_down(move |_, _, cx| Self::record_activity(&key, cx))
            .on_scroll(move |_, _, cx| Self::record_activity(&scroll, cx))
    }

    pub(crate) fn render_if_locked<V: 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Option<AnyElement> {
        if self.owner.upgrade().is_none() {
            return Some(div().size_full().into_any_element());
        }
        let Some((tokens, state)) = self.snapshot.borrow().clone() else {
            self.presented = false;
            return None;
        };
        let prompt = state.reset_prompt.clone();
        if !self.presented {
            self.input.update(cx, |s, cx| s.focus(window, cx));
            self.presented = true;
        }
        self.focus_handles.sync_password_focus(self.input.focus_handle(cx), &state, window, cx);
        let weak = self.owner.clone();
        let input = self.input.clone();
        let screen = render_app_lock_overlay(
            &tokens,
            &self.input,
            &self.focus_handles,
            &state,
            move |_, action, w, cx| {
                let _ = weak.update(cx, |s, cx| match action {
                    OverlayAction::UnlockApp => s.submit_lock_password(None, input.clone(), w, cx),
                    OverlayAction::AppLockUsePassword => s.use_lock_password(cx),
                    OverlayAction::SystemUnlockApp => s.request_system_unlock(cx),
                    OverlayAction::AppLockConfirmReset => {
                        s.submit_lock_password(Some(prompt.clone()), input.clone(), w, cx)
                    }
                    OverlayAction::AppLockLogoClick => {
                        let now = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map_or(0, |d| d.as_millis() as u64);
                        if prompt.record_logo_click_at(now) {
                            input.update(cx, |f, cx| f.focus(w, cx));
                        }
                        cx.notify();
                    }
                    OverlayAction::AppLockCancelReset => {
                        prompt.cancel();
                        cx.notify();
                    }
                    _ => {}
                });
            },
            cx,
        );
        Some(
            div()
                .id("secondary-lock-screen")
                .debug_selector(|| "secondary-lock-screen".into())
                .relative()
                .size_full()
                .child(screen)
                .into_any_element(),
        )
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[path = "app_lock_tests.rs"]
mod ui_tests;
