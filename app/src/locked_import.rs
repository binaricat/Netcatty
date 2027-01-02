//! Use the normal password screen before any shell services can start.
use crate::chrome::i18n::Messages;
use crate::chrome::overlays::{
    AppLockFocusHandles, AppLockOverlayState, AppLockUnlockError, OverlayAction,
    render_app_lock_overlay,
};
use crate::migration_recovery::Boot;
use crate::shell::app_lock_system_auth::{
    default_system_auth_provider, SystemAuthError, SystemAuthProvider,
};
use crate::theme::NetcattyTokens;
use crate::StartupUnlock;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use netcatty_domain::FileVaultStore;
use std::sync::Arc;
use zeroize::Zeroizing;

struct Import {
    field: Entity<InputState>,
    focus: AppLockFocusHandles,
    state: AppLockOverlayState,
    failures: u32,
    boot: Option<Boot>,
    fallback: Option<crate::MainWindow>,
    system_auth_provider: Arc<dyn SystemAuthProvider>,
    auto_prompt_scheduled: bool,
    window: AnyWindowHandle,
}

fn startup_lock_state() -> (AppLockOverlayState, Arc<dyn SystemAuthProvider>) {
    let mut state = AppLockOverlayState::new(true, 0);
    let provider = default_system_auth_provider();
    let status = provider.get_status();
    state.system_unlock_available = status.supported && status.available;
    state.system_unlock_label = status.label;
    if let Ok(policy) = netcatty_domain::profile_directory::probe_profile(
        FileVaultStore::desktop_system_unlock_policy,
    ) {
        state.system_unlock_enabled = policy.enabled;
        state.system_unlock_auto_prompt_enabled = policy.auto_prompt_enabled;
    }
    (state, provider)
}

pub(super) fn show(boot: Boot, fallback: Option<crate::MainWindow>, cx: &mut App) {
    let options = WindowOptions {
        #[cfg(target_os = "linux")]
        app_id: Some("netcatty".into()),
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(920.), px(640.)),
            cx,
        ))),
        titlebar: Some(TitlebarOptions {
            title: Some("Netcatty".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    cx.set_global(Messages::for_locale(
        netcatty_domain::locale::preferred_system_language(),
    ));
    let result = gpui_kit::open_window(options, cx, move |window, cx| {
        window.on_window_should_close(cx, |_, cx| { cx.quit(); true });
        let placeholder = Messages::current(cx).text("appLock.passwordPlaceholder");
        let field = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(placeholder)
        });
        field.read(cx).focus_handle(cx).focus(window, cx);
        let handle = window.window_handle();
        cx.new(|cx: &mut Context<Import>| {
            cx.subscribe_in(
                &field,
                window,
                |view, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => view.submit(window, cx),
                    InputEvent::Change if view.state.error.take().is_some() => cx.notify(),
                    _ => (),
                },
            )
            .detach();
            let (state, system_auth_provider) = startup_lock_state();
            let mut view = Import {
                field,
                focus: AppLockFocusHandles::new(cx),
                state,
                failures: 0,
                boot: None,
                fallback: None,
                system_auth_provider,
                auto_prompt_scheduled: false,
                window: handle,
            };
            view.maybe_schedule_auto_system_unlock(cx);
            view
        })
    });
    match result {
        Ok((_, view)) => view.update(cx, |view, _| {
            view.boot = Some(boot);
            view.fallback = fallback;
        }),
        Err(_) => crate::profile_failed(),
    }
}

impl Import {
    fn busy(&self) -> bool {
        self.state.is_system_unlocking || self.state.is_submitting
    }

    fn continue_boot(
        &mut self,
        unlock: StartupUnlock,
        recheck: impl FnOnce() -> Result<(), netcatty_domain::DomainError> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if let Some(boot) = self.boot.take() {
            let fallback = self.fallback.take();
            let previous = self.window;
            cx.defer(move |cx| {
                crate::migration_recovery::load(
                    boot,
                    Some((unlock, Box::new(recheck))),
                    Some(previous),
                    fallback,
                    false,
                    cx,
                );
            });
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        let pass = Zeroizing::new(self.field.read(cx).value().to_string());
        if pass.is_empty() {
            self.state.error = Some(AppLockUnlockError::Empty);
            cx.notify();
            return;
        }
        self.field
            .update(cx, |field, cx| field.set_value("", window, cx));
        self.state.error = None;
        self.state.is_submitting = true;
        self.state.auto_prompt_pending = false;
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            netcatty_domain::profile_directory::probe_profile(|| FileVaultStore::authorize_desktop(&pass)
                .map(|authorized| authorized.map(|recheck| (pass, recheck))))
        });
        let backoff = std::time::Duration::from_millis(250 << self.failures.min(3));
        cx.spawn(async move |this, cx| {
            let (pass, recheck) = match task.await {
                Ok(None) => {
                    cx.background_executor().timer(backoff).await;
                    let _ = this.update(cx, |view, cx| {
                        view.failures += 1;
                        view.state.is_submitting = false;
                        view.state.error = Some(AppLockUnlockError::Incorrect);
                        cx.notify();
                    });
                    return;
                }
                Ok(Some(authorized)) => authorized,
                Err(_) => crate::profile_failed(),
            };
            let _ = this.update(cx, |view, cx| {
                view.continue_boot(StartupUnlock::Password(pass), recheck, cx);
            });
        })
        .detach();
    }

    fn use_password(&mut self, cx: &mut Context<Self>) {
        self.state.password_fallback = true;
        self.state.auto_prompt_pending = false;
        self.state.system_unlock_error = None;
        cx.notify();
    }

    fn maybe_schedule_auto_system_unlock(&mut self, cx: &mut Context<Self>) {
        if self.auto_prompt_scheduled
            || !self.state.system_unlock_enabled
            || !self.state.system_unlock_auto_prompt_enabled
            || !self.state.system_unlock_available
            || self.state.shows_password()
            || self.state.is_system_unlocking
        {
            return;
        }
        self.auto_prompt_scheduled = true;
        self.state.auto_prompt_pending = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(1200))
                .await;
            let _ = this.update(cx, |view, cx| {
                if !view.state.auto_prompt_pending {
                    return;
                }
                view.state.auto_prompt_pending = false;
                cx.notify();
                if view.state.system_unlock_enabled
                    && view.state.system_unlock_auto_prompt_enabled
                    && view.state.system_unlock_available
                    && !view.state.shows_password()
                    && !view.busy()
                {
                    view.request_system_unlock(cx);
                }
            });
        })
        .detach();
    }

    fn request_system_unlock(&mut self, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        if !self.state.system_unlock_enabled
            || !self.state.system_unlock_available
            || self.state.system_unlock_label.is_none()
        {
            return;
        }
        self.state.is_system_unlocking = true;
        self.state.auto_prompt_pending = false;
        self.state.system_unlock_error = None;
        cx.notify();
        let provider = Arc::clone(&self.system_auth_provider);
        let task = cx.background_executor().spawn(async move {
            netcatty_domain::profile_directory::probe_profile(|| {
                let Some(recheck) = FileVaultStore::authorize_desktop_system_unlock()? else {
                    return Ok::<_, netcatty_domain::DomainError>(Err(SystemAuthError::Disabled));
                };
                let result = provider.request_unlock("Unlock Netcatty");
                if !result.ok {
                    return Ok(Err(result.error.unwrap_or(SystemAuthError::Failed)));
                }
                Ok(Ok(recheck))
            })
        });
        cx.spawn(async move |this, cx| {
            let outcome = task.await;
            let _ = this.update(cx, |view, cx| {
                view.state.is_system_unlocking = false;
                match outcome {
                    Ok(Ok(recheck)) => {
                        view.state.is_submitting = true;
                        view.continue_boot(StartupUnlock::SystemAuth, recheck, cx);
                    }
                    Ok(Err(error)) => {
                        view.state.password_fallback = true;
                        view.state.system_unlock_error = Some(error.as_str().to_owned());
                        cx.notify();
                    }
                    Err(_) => crate::profile_failed(),
                }
            });
        })
        .detach();
    }
}

impl Render for Import {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = match window.appearance() {
            WindowAppearance::Light | WindowAppearance::VibrantLight => NetcattyTokens::snow(),
            _ => NetcattyTokens::midnight(),
        };
        self.focus.sync_password_focus(self.field.focus_handle(cx), &self.state, window, cx);
        self.maybe_schedule_auto_system_unlock(cx);
        div().size_full().relative().child(render_app_lock_overlay(
            &tokens,
            &self.field,
            &self.focus,
            &self.state,
            |view, action, window, cx| match action {
                OverlayAction::UnlockApp => view.submit(window, cx),
                OverlayAction::SystemUnlockApp => view.request_system_unlock(cx),
                OverlayAction::AppLockUsePassword => view.use_password(cx),
                _ => {}
            },
            cx,
        ))
    }
}
