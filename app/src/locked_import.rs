//! Use the normal password screen before any shell services can start.
use crate::chrome::i18n::Messages;
use crate::chrome::overlays::{
    AppLockFocusHandles, AppLockOverlayState, AppLockUnlockError, OverlayAction,
    render_app_lock_overlay,
};
use crate::migration_recovery::Boot;
use crate::theme::NetcattyTokens;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use netcatty_domain::FileVaultStore;
use zeroize::Zeroizing;

struct Import {
    field: Entity<InputState>,
    focus: AppLockFocusHandles,
    state: AppLockOverlayState,
    failures: u32,
    boot: Option<Boot>,
    fallback: Option<crate::MainWindow>,
}

pub(super) fn show(boot: Boot, fallback: Option<crate::MainWindow>, cx: &mut App) {
    let options = WindowOptions {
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
            Import {
                field,
                focus: AppLockFocusHandles::new(cx),
                state: AppLockOverlayState::new(true, 0),
                failures: 0,
                boot: None,
                fallback: None,
            }
        })
    });
    match result {
        Ok((_, view)) => view.update(cx, |view, _| {
            view.boot = Some(boot);
            view.fallback = fallback;
        }),
        Err(_) => {
            // Keep the protected profile detached if the display cannot open the lock.
            cx.spawn(async move |cx| {
                cx.background_executor().timer(std::time::Duration::from_secs(5)).await;
                cx.update(|cx| crate::migration_recovery::retry(boot, None, None, fallback, cx));
            }).detach();
        }
    }
}

impl Import {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.is_submitting {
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
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            netcatty_domain::profile_directory::probe_profile(|| FileVaultStore::default_isolated()?
                .import_locked_desktop(&pass, crate::runtime::vault_runtime::initial_snapshot)
                .map(|accepted| accepted.then_some(pass)))
        });
        let backoff = std::time::Duration::from_millis(250 << self.failures.min(3));
        let previous = window.window_handle();
        cx.spawn(async move |this, cx| {
            let result = match task.await {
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
                Ok(Some(pass)) => Ok(pass),
                Err(error) => Err(error),
            };
            let _ = this.update(cx, |view, cx| {
                if let Some(boot) = view.boot.take() {
                    let fallback = view.fallback.take();
                    cx.defer(move |cx| {
                        crate::migration_recovery::retry(boot, result.ok(), Some(previous), fallback, cx);
                    });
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
        div().size_full().relative().child(render_app_lock_overlay(
            &tokens,
            &self.field,
            &self.focus,
            &self.state,
            |view, action, window, cx| {
                if matches!(action, OverlayAction::UnlockApp) {
                    view.submit(window, cx);
                }
            },
            cx,
        ))
    }
}
