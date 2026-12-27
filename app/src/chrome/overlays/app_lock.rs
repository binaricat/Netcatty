use super::*;

/// Official App Lock logo easter-egg constants (`components/AppLockOverlay.tsx:16-17`).
pub const RESET_REVEAL_CLICK_COUNT: u8 = 5;
pub const RESET_REVEAL_WINDOW_MS: u64 = 1500;

/// Official App Lock idle timeout choices in minutes (`domain/appLock.ts:1-18`).
pub const APP_LOCK_IDLE_TIMEOUT_OPTIONS_MIN: &[u32] = &[0, 1, 5, 15, 30, 60];
pub const DEFAULT_APP_LOCK_IDLE_TIMEOUT_MIN: u32 = 15;

/// Official `normalizeAppLockTimeoutMinutes` (`domain/appLock.ts:55-60`).
pub fn normalize_app_lock_timeout_minutes(raw: u32) -> u32 {
    if APP_LOCK_IDLE_TIMEOUT_OPTIONS_MIN.contains(&raw) {
        raw
    } else {
        DEFAULT_APP_LOCK_IDLE_TIMEOUT_MIN
    }
}

/// Focus handles for interactive controls inside `AppLockOverlay` (`components/AppLockOverlay.tsx:152-174`)
/// so `Tab` / `Shift+Tab` cycles strictly within the lock screen.
#[derive(Clone)]
pub struct AppLockFocusHandles {
    pub(super) container: FocusHandle,
    pub logo: FocusHandle,
    pub unlock_btn: FocusHandle,
    pub system_unlock_btn: FocusHandle,
    pub use_password_btn: FocusHandle,
    password_hidden: std::cell::Cell<bool>,
    pub reset_cancel: FocusHandle,
    pub reset_confirm: FocusHandle,
}

impl AppLockFocusHandles {
    pub fn new(cx: &mut App) -> Self {
        Self {
            container: cx.focus_handle(),
            logo: cx.focus_handle().tab_stop(true),
            unlock_btn: cx.focus_handle(),
            system_unlock_btn: cx.focus_handle(),
            use_password_btn: cx.focus_handle().tab_stop(true),
            password_hidden: Default::default(),
            reset_cancel: cx.focus_handle(),
            reset_confirm: cx.focus_handle(),
        }
    }

    /// Each window owns its focus, including when a shared prompt fails.
    pub fn sync_password_focus(&self, password: FocusHandle, state: &AppLockOverlayState, window: &mut Window, cx: &mut App) {
        let hidden = !state.shows_password();
        if self.password_hidden.replace(hidden) != hidden || (hidden && password.is_focused(window)) {
            if hidden && state.system_button_loading() {
                self.use_password_btn.focus(window, cx);
            } else if hidden {
                self.system_unlock_btn.focus(window, cx);
            } else {
                password.focus(window, cx);
            }
        }
    }

    /// Ordered visible, non-disabled focus ring matching official `AppLockOverlay.tsx:155-157`.
    pub fn visible_ring(
        &self,
        password_focus: FocusHandle,
        state: &AppLockOverlayState,
    ) -> Vec<FocusHandle> {
        let mut ring = Vec::with_capacity(6);
        ring.push(self.logo.clone());
        if state.shows_password() && !state.is_submitting {
            ring.push(password_focus);
            ring.push(self.unlock_btn.clone());
        }
        if state.system_unlock_enabled
            && state.system_unlock_available
            && !state.system_button_loading()
        {
            ring.push(self.system_unlock_btn.clone());
        }
        if !state.shows_password() {
            ring.push(self.use_password_btn.clone());
        }
        if state.reset_prompt.visible.get() && !state.is_resetting {
            ring.push(self.reset_cancel.clone());
            ring.push(self.reset_confirm.clone());
        }
        ring
    }

    pub fn contains_focus(&self, password_focus: &FocusHandle, window: &Window) -> bool {
        self.logo.is_focused(window)
            || password_focus.is_focused(window)
            || self.unlock_btn.is_focused(window)
            || self.system_unlock_btn.is_focused(window)
            || self.use_password_btn.is_focused(window)
            || self.reset_cancel.is_focused(window)
            || self.reset_confirm.is_focused(window)
    }
}

/// Official `AppLockOverlay.tsx:152-174` circular Tab / Shift+Tab index calculation.
pub fn next_app_lock_focus_index(
    current: Option<usize>,
    count: usize,
    shift: bool,
) -> Option<usize> {
    if count == 0 {
        return None;
    }
    match current {
        None => Some(0),
        Some(idx) if idx >= count => Some(0),
        Some(0) if shift => Some(count - 1),
        Some(idx) if shift => Some(idx - 1),
        Some(idx) if idx + 1 >= count => Some(0),
        Some(idx) => Some(idx + 1),
    }
}

/// Only allow basic text-editing shortcuts (select-all/copy/cut/paste/undo/redo)
/// to pass through while the app lock screen is up; suppress all app-level shortcuts.
pub fn is_app_lock_text_edit_shortcut(key: &str, platform: bool, control: bool) -> bool {
    let primary = if cfg!(target_os = "macos") {
        platform && !control
    } else {
        control && !platform
    };
    primary && matches!(key, "a" | "c" | "v" | "x" | "z")
}

/// Official `AppLockReason` (`application/state/useAppLockState.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppLockReason {
    Startup,
    Idle,
    Manual,
    Background,
}

/// Official `AppLockUnlockResult['error']` (`components/AppLockOverlay.tsx:39-48`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppLockUnlockError {
    Empty,
    Incorrect,
}

/// Official `getAppLockErrorMessageKey` (`components/AppLockOverlay.tsx:39-48`).
pub fn get_app_lock_error_message_key(error: Option<AppLockUnlockError>) -> Option<&'static str> {
    match error {
        Some(AppLockUnlockError::Empty) => Some("appLock.error.emptyPassword"),
        Some(AppLockUnlockError::Incorrect) => Some("appLock.error.incorrectPassword"),
        None => None,
    }
}

/// English display copy corresponding to `get_app_lock_error_message_key`.
pub fn get_app_lock_error_message(error: Option<AppLockUnlockError>) -> Option<&'static str> {
    match error {
        Some(AppLockUnlockError::Empty) => Some("Please enter your password."),
        Some(AppLockUnlockError::Incorrect) => Some("Incorrect password. Please try again."),
        None => None,
    }
}

/// Input for `should_render_app_lock_gate_children` (`components/AppLockGate.tsx:45-56`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppLockGateInput {
    pub initialized: bool,
    pub locked: bool,
    pub lock_reason: Option<AppLockReason>,
    pub has_rendered_children: bool,
    pub force_render_children: bool,
}

/// Official `shouldRenderAppLockGateChildren` (`components/AppLockGate.tsx:45-56`):
/// withholds first content mount while `!initialized` or while `locked` for any reason
/// (`startup`/`idle`/`background`/`manual`), unless `force_render_children` is true;
/// once children have mounted, keeps them mounted under the overlay on re-lock.
pub fn should_render_app_lock_gate_children(input: AppLockGateInput) -> bool {
    if input.force_render_children {
        return true;
    }
    if !input.initialized && !input.has_rendered_children {
        return false;
    }
    if input.locked && !input.has_rendered_children {
        return false;
    }
    true
}

/// Official `shouldNotifyAppLockGateRendererReady` (`components/AppLockGate.tsx:63-68`).
pub fn should_notify_app_lock_gate_renderer_ready(
    notify_renderer_ready: bool,
    render_children: bool,
) -> bool {
    notify_renderer_ready && render_children
}

/// Official `shouldReportAppLockGateRendererReady` (`components/AppLockGate.tsx:75-81`).
pub fn should_report_app_lock_gate_renderer_ready(
    notify_renderer_ready: bool,
    render_children: bool,
    content_mounted: bool,
) -> bool {
    should_notify_app_lock_gate_renderer_ready(notify_renderer_ready, render_children)
        && content_mounted
}

/// Official `shouldDeferExternalActionWhileAppLocked` (`components/AppLockGate.tsx:98-102`).
pub fn should_defer_external_action_while_app_locked(locked: bool) -> bool {
    locked
}

/// Pure idle-timeout predicate (`application/state/useAppLockState.ts`):
/// returns `true` when App Lock is enabled, currently unlocked, timeout > 0 minutes,
/// and elapsed idle seconds have reached `timeout_minutes * 60`.
pub fn should_auto_lock_for_idle(
    elapsed_secs: u64,
    timeout_minutes: u32,
    app_lock_enabled: bool,
    currently_locked: bool,
) -> bool {
    if !app_lock_enabled || currently_locked || timeout_minutes == 0 {
        return false;
    }
    elapsed_secs >= u64::from(timeout_minutes).saturating_mul(60)
}

/// A single mounted lock screen owns its reveal gesture and reset feedback.
/// The shared runtime still serializes verification across the entire profile.
#[derive(Debug, Default)]
pub struct AppLockResetPrompt {
    clicks: std::cell::Cell<u8>,
    last_ms: std::cell::Cell<Option<u64>>,
    pub visible: std::cell::Cell<bool>,
    pub error: std::cell::Cell<bool>,
}

impl AppLockResetPrompt {
    pub fn record_logo_click_at(&self, now_ms: u64) -> bool {
        let quick = self.last_ms.replace(Some(now_ms))
            .is_some_and(|prev| now_ms.saturating_sub(prev) <= RESET_REVEAL_WINDOW_MS);
        let count = if quick { self.clicks.get().saturating_add(1) } else { 1 };
        self.clicks.set(count);
        if count < RESET_REVEAL_CLICK_COUNT {
            return false;
        }
        self.visible.set(true);
        true
    }

    pub fn cancel(&self) {
        self.clicks.set(0);
        self.last_ms.set(None);
        self.visible.set(false);
        self.error.set(false);
    }
}

/// Runtime state for `AppLockGate` + `AppLockOverlay`.
#[derive(Debug, Clone)]
pub struct AppLockOverlayState {
    pub initialized: bool,
    pub reason: Option<AppLockReason>,
    pub error: Option<AppLockUnlockError>,
    pub is_submitting: bool,
    pub reset_prompt: std::rc::Rc<AppLockResetPrompt>,
    pub is_resetting: bool,
    pub has_rendered_children: bool,
    pub last_activity_at: Instant,
    pub idle_timeout_minutes: u32,
    pub system_unlock_available: bool,
    pub system_unlock_enabled: bool,
    pub system_unlock_auto_prompt_enabled: bool,
    pub system_unlock_label: Option<String>,
    pub is_system_unlocking: bool,
    pub system_unlock_error: Option<String>,
    pub password_fallback: bool,
    pub auto_prompt_pending: bool,
}

impl AppLockOverlayState {
    pub fn new(locked_on_startup: bool, idle_timeout_minutes: u32) -> Self {
        Self {
            initialized: true,
            reason: locked_on_startup.then_some(AppLockReason::Startup),
            error: None,
            is_submitting: false,
            reset_prompt: Default::default(),
            is_resetting: false,
            has_rendered_children: !locked_on_startup,
            last_activity_at: Instant::now(),
            idle_timeout_minutes,
            system_unlock_available: false,
            system_unlock_enabled: false,
            system_unlock_auto_prompt_enabled: false,
            system_unlock_label: None,
            is_system_unlocking: false,
            system_unlock_error: None,
            password_fallback: false,
            auto_prompt_pending: false,
        }
    }

    pub fn system_button_loading(&self) -> bool {
        self.is_system_unlocking || self.auto_prompt_pending
    }

    pub fn shows_password(&self) -> bool {
        !self.system_unlock_enabled || !self.system_unlock_available
            || self.system_unlock_label.is_none() || self.password_fallback
            || self.system_unlock_error.is_some() || self.reset_prompt.visible.get()
    }

    /// Clear all transient overlay state on unlock (`AppLockOverlay.tsx:108-126`).
    pub fn reset_transient_on_unlock(&mut self) {
        self.reason = None;
        self.error = None;
        self.is_submitting = false;
        self.reset_prompt = Default::default();
        self.is_resetting = false;
        self.is_system_unlocking = false;
        self.system_unlock_error = None;
        self.password_fallback = false;
        self.auto_prompt_pending = false;
        self.last_activity_at = Instant::now();
    }

    /// Throttled (1000ms) user activity touch (`useAppLockState.ts`).
    pub fn record_activity(&mut self, now: Instant) {
        if now.duration_since(self.last_activity_at).as_millis() >= 1000 {
            self.last_activity_at = now;
        }
    }
}


/// Official `AppLockOverlay` (`components/AppLockOverlay.tsx:341-521`):
/// - Full-viewport opaque `bg-background` covering TopTabs (`inset-0`), where the
///   backdrop owns the window drag region (`WindowControlArea::Drag`).
/// - Frameless centered `max-w-[360px]` column (`gap-5` = 20px), NO bordered card.
/// - Interactive `96x96` `AppLogo` button (5 rapid clicks within 1500ms reveals Reset panel).
/// - Centered `20px` semibold title (`Netcatty is Locked`), no extra subtitle.
/// - Password input with `w-10 bg-muted/30` right `LockKeyhole` adornment + Unlock button.
/// - Focus/keydown containment so background app shortcuts never fire while locked.
pub fn render_app_lock_overlay<V: 'static>(
    tokens: &NetcattyTokens,
    passphrase_input: &Entity<InputState>,
    focus_handles: &AppLockFocusHandles,
    state: &AppLockOverlayState,
    on_action: impl Fn(&mut V, OverlayAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    use gpui_kit::base::FocusTrapElement as _;
    let labels=crate::chrome::i18n::Messages::current(cx);
    let tokens=&tokens.security_surface();
    let on_unlock = on_action.clone();
    let on_unlock_key = on_action.clone();
    let on_sys_unlock = on_action.clone();
    let on_sys_unlock_key = on_action.clone();
    let on_logo = on_action.clone();
    let on_logo_key = on_action.clone();
    let on_cancel_reset = on_action.clone();
    let on_cancel_reset_key = on_action.clone();
    let on_confirm_reset = on_action.clone();
    let on_confirm_reset_key = on_action.clone();
    let on_pointer_down = on_action.clone();
    let error_text=get_app_lock_error_message_key(state.error).map(|key|labels.text(key));
    let is_submitting = state.is_submitting;
    let is_resetting = state.is_resetting;
    let show_reset = state.reset_prompt.visible.get();
    let reset_error = state.reset_prompt.error.get();
    let show_password = state.shows_password();
    let on_password = on_action.clone();
    let on_password_key = on_action.clone();
    let show_system_unlock = state.system_unlock_enabled && state.system_unlock_available && state.system_unlock_label.is_some();
    let is_system_unlocking = state.system_button_loading();
    let system_unlock_label = state
        .system_unlock_label
        .clone()
        .unwrap_or_else(|| "Touch ID".into());
    let system_unlock_error = state.system_unlock_error.as_ref().map(|_| labels.text("appLock.systemUnlock.error"));
    let password_focus = passphrase_input.focus_handle(cx);
    let focus_ring = focus_handles.visible_ring(password_focus, state);

    deferred(
        div()
            .id("app-lock-overlay").debug_selector(||"app-lock-overlay".into())
            .track_focus(&focus_handles.container)
            .role(Role::Dialog).aria_label(labels.text("appLock.title"))
            .absolute()
            .inset_0()
            .occlude()
            .bg(tokens.background)
            .px(px(24.0))
            .text_color(tokens.foreground)
            .flex()
            .items_center()
            .justify_center()
            .window_control_area(WindowControlArea::Drag)
            .capture_any_mouse_down(cx.listener(move |view, event: &MouseDownEvent, window, cx| {
                if event.button == MouseButton::Left {
                    on_pointer_down(view, OverlayAction::AppLockPointerDown, window, cx);
                }
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .capture_key_down(move |ev: &KeyDownEvent, window, cx| {
                // Soft focus trap + stop all app-level shortcuts while locked (`AppLockOverlay.tsx:139-188`).
                let k = ev.keystroke.key.as_str();
                if k == "tab" {
                    window.prevent_default();
                    cx.stop_propagation();
                    let current = focus_ring.iter().position(|h| h.is_focused(window));
                    if let Some(next_idx) =
                        next_app_lock_focus_index(current, focus_ring.len(), ev.keystroke.modifiers.shift)
                    {
                        focus_ring[next_idx].focus(window, cx);
                    }
                    return;
                }
                if k == "escape"
                    || ((ev.keystroke.modifiers.platform || ev.keystroke.modifiers.control)
                        && !is_app_lock_text_edit_shortcut(
                            k,
                            ev.keystroke.modifiers.platform,
                            ev.keystroke.modifiers.control,
                        ))
                {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            })
            .child(
                div()
                    .id("app-lock-form").debug_selector(||"app-lock-form".into())
                    .w_full()
                    .max_w(px(360.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(20.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    // 96x96 interactive AppLogo easter egg button (`AppLockOverlay.tsx:358-366`)
                    .child(
                        crate::chrome::app_logo(96., 18., tokens.primary)
                            .id("app-lock-logo-easter-egg")
                            .debug_selector(|| "app-lock-logo-easter-egg".into())
                            .track_focus(&focus_handles.logo)
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.90))
                            .on_key_down(cx.listener(move |v, ev: &KeyDownEvent, w, cx| {
                                if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                                    cx.stop_propagation();
                                    on_logo_key(v, OverlayAction::AppLockLogoClick, w, cx);
                                }
                            }))
                            .on_click(cx.listener(move |v, _, w, cx| {
                                cx.stop_propagation();
                                on_logo(v, OverlayAction::AppLockLogoClick, w, cx);
                            })),
                    )
                    // Centered 20px semibold title (`AppLockOverlay.tsx:368-370`, no subtitle)
                    .child(
                        div()
                            .id("app-lock-title")
                            .text_center()
                            .text_size(px(20.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.foreground)
                            .child(labels.text("appLock.title")),
                    )
                    .when(show_password, |form| form
                    // Password input with right LockKeyhole adornment (`AppLockOverlay.tsx:374-408`)
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .relative()
                                    .w_full()
                                    .h(px(40.0))
                                    .rounded(px(RADIUS_MD))
                                    .border_1()
                                    .border_color(if error_text.is_some() {
                                        tokens.destructive
                                    } else {
                                        tokens.input
                                    })
                                    .bg(tokens.background)
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .id("app-lock-password")
                                            .debug_selector(|| "app-lock-password".into())
                                            .flex_1()
                                            .min_w_0()
                                            .pl(px(12.0))
                                            .pr(px(8.0))
                                            .child(
                                                Input::new(passphrase_input)
                                                    .appearance(false)
                                                    .disabled(is_submitting),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("app-lock-password-lock-icon")
                                            .debug_selector(|| "app-lock-password-lock-icon".into())
                                            .w(px(40.0))
                                            .h_full()
                                            .flex_shrink_0()
                                            .bg(tokens.muted.alpha(0.30))
                                            .text_color(tokens.muted_foreground)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(Icon::new(IconName::LockKeyhole).size(px(16.0))),
                                    ),
                            )
                            .when_some(error_text, |el, msg| {
                                el.child(
                                    div()
                                        .id("app-lock-error").debug_selector(||"app-lock-error".into())
                                        .role(Role::Alert)
                                        .aria_label(msg)
                                        .w_full()
                                        .text_size(px(14.0))
                                        .text_color(tokens.destructive)
                                        .child(msg),
                                )
                            }),
                    )
                    // Primary Unlock button (`AppLockOverlay.tsx:410-412`)
                    .child(
                        div()
                            .id("app-lock-unlock-btn").debug_selector(||"app-lock-unlock-btn".into())
                            .track_focus(&focus_handles.unlock_btn.clone().tab_stop(!is_submitting))
                            .w_full()
                            .h(px(40.0))
                            .rounded(px(RADIUS_MD))
                            .bg(tokens.primary)
                            .text_color(tokens.primary_foreground)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::MEDIUM)
                            .when(is_submitting, |el| el.opacity(0.50).cursor_default())
                            .when(!is_submitting, |el| {
                                el.cursor_pointer()
                                    .hover(|s| s.bg(tokens.primary.alpha(0.90)))
                                    .on_key_down(cx.listener(move |v, ev: &KeyDownEvent, w, cx| {
                                        if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                                            cx.stop_propagation();
                                            on_unlock_key(v, OverlayAction::UnlockApp, w, cx);
                                        }
                                    }))
                                    .on_click(cx.listener(move |v, _, w, cx| {
                                        on_unlock(v, OverlayAction::UnlockApp, w, cx);
                                    }))
                            })
                            .child(if is_submitting { labels.text("appLock.unlocking") } else { labels.text("appLock.unlock") }),
                    )
                    )
                    // Biometric / Touch ID unlock button (`AppLockOverlay.tsx:414-445`)
                    .when(show_system_unlock, |el| {
                        let btn_text = labels.text(if state.auto_prompt_pending {
                            "appLock.systemUnlock.preparing"
                        } else if is_system_unlocking {
                            "appLock.systemUnlock.verifying"
                        } else {
                            "appLock.systemUnlock.unlockWith"
                        }).replace("{label}", &system_unlock_label);
                        let icon = if is_system_unlocking {
                            Icon::new(IconName::LoaderCircle).size(px(16.))
                                .with_animation(
                                    "app-lock-system-unlock-spinner",
                                    Animation::new(std::time::Duration::from_secs(1)).repeat(),
                                    |icon, phase| icon.transform(Transformation::rotate(percentage(phase))),
                                ).into_any_element()
                        } else {
                            Icon::new(if system_unlock_label == "Windows Hello" {
                                IconName::KeyRound
                            } else {
                                IconName::FingerprintPattern
                            }).size(px(16.)).into_any_element()
                        };
                        el.child(
                            div()
                                .w_full()
                                .flex()
                                .flex_col()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .id("app-lock-system-unlock-btn")
                                        .role(Role::Button).aria_label(btn_text.clone())
                                        .debug_selector(|| "app-lock-system-unlock-btn".into())
                                        .track_focus(&focus_handles.system_unlock_btn.clone().tab_stop(!is_system_unlocking))
                                        .w_full()
                                        .h(px(40.0))
                                        .rounded(px(RADIUS_MD))
                                        .border_1()
                                        .border_color(tokens.input)
                                        .bg(tokens.background)
                                        .text_color(tokens.foreground)
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_center()
                                        .gap(px(8.0))
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .when(!show_password, |b| b.bg(tokens.primary)
                                            .border_color(tokens.primary).text_color(tokens.primary_foreground))
                                        .when(is_system_unlocking, |b| b.opacity(0.50).cursor_default())
                                        .when(!is_system_unlocking, |b| {
                                            b.cursor_pointer()
                                                .hover(|s| s.bg(if show_password { tokens.accent } else { tokens.primary.alpha(0.90) }))
                                                .on_key_down(cx.listener(move |v, ev: &KeyDownEvent, w, cx| {
                                                    if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                                                        cx.stop_propagation();
                                                        on_sys_unlock_key(v, OverlayAction::SystemUnlockApp, w, cx);
                                                    }
                                                }))
                                                .on_click(cx.listener(move |v, _, w, cx| {
                                                    on_sys_unlock(v, OverlayAction::SystemUnlockApp, w, cx);
                                                }))
                                        })
                                        .child(icon)
                                        .child(btn_text),
                                )
                                .when(!show_password, |col| col.child(
                                    div().id("app-lock-use-password")
                                        .debug_selector(|| "app-lock-use-password".into())
                                        .track_focus(&focus_handles.use_password_btn)
                                        .role(Role::Button).aria_label(labels.text("appLock.usePassword"))
                                        .w_full().py(px(4.)).rounded(px(RADIUS_MD))
                                        .text_center().text_size(px(14.)).text_color(tokens.muted_foreground)
                                        .cursor_pointer().hover(|s| s.bg(tokens.accent))
                                        .on_key_down(cx.listener(move |v, ev: &KeyDownEvent, w, cx| {
                                            if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                                                cx.stop_propagation();
                                                on_password_key(v, OverlayAction::AppLockUsePassword, w, cx);
                                            }
                                        }))
                                        .on_click(cx.listener(move |v, _, w, cx| {
                                            on_password(v, OverlayAction::AppLockUsePassword, w, cx);
                                        }))
                                        .child(labels.text("appLock.usePassword")),
                                ))
                                .when_some(system_unlock_error, |col, msg| {
                                    col.child(
                                        div()
                                            .id("app-lock-system-unlock-error")
                                            .debug_selector(|| "app-lock-system-unlock-error".into())
                                            .role(Role::Alert).aria_label(msg)
                                            .text_size(px(14.0))
                                            .text_color(tokens.destructive)
                                            .text_center()
                                            .child(msg),
                                    )
                                }),
                        )
                    })
                    // Hidden Reset App Lock confirmation card (`AppLockOverlay.tsx:475-518`)
                    .when(show_reset, |el| {
                        el.child(
                            div()
                                .id("app-lock-reset-card").debug_selector(||"app-lock-reset-card".into())
                                .w_full()
                                .rounded(px(RADIUS_MD))
                                .border_1()
                                .border_color(tokens.border.alpha(0.70))
                                .bg(tokens.card)
                                .p(px(12.0))
                                .shadow(crate::ui_bridge::to_ui_tokens(tokens).card_shadow())
                                .flex()
                                .flex_col()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .text_size(px(14.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(tokens.foreground)
                                                .child(labels.text("appLock.reset.title")),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .line_height(px(20.0))
                                                .text_color(tokens.muted_foreground)
                                                .child(labels.text("appLock.reset.description")),
                                        ),
                                )
                                .when(reset_error, |card| {
                                    card.child(
                                        div().debug_selector(|| "app-lock-reset-error".into())
                                            .text_size(px(12.0))
                                            .text_color(tokens.destructive)
                                            .child(labels.text("appLock.reset.error")),
                                    )
                                })
                                .child(
                                    div()
                                        .mt(px(4.0))
                                        .flex()
                                        .flex_row()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .id("app-lock-reset-cancel").debug_selector(||"app-lock-reset-cancel".into())
                                                .track_focus(&focus_handles.reset_cancel.clone().tab_stop(!is_resetting))
                                                .flex_1()
                                                .h(px(36.0))
                                                .rounded(px(RADIUS_MD))
                                                .border_1()
                                                .border_color(tokens.input)
                                                .bg(tokens.background)
                                                .text_color(tokens.foreground)
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .when(is_resetting, |b| b.opacity(0.50).cursor_default())
                                                .when(!is_resetting, |b| {
                                                    b.cursor_pointer()
                                                        .hover(|s| s.bg(tokens.accent))
                                                        .on_key_down(cx.listener(move |v, ev: &KeyDownEvent, w, cx| {
                                                            if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                                                                cx.stop_propagation();
                                                                on_cancel_reset_key(
                                                                    v,
                                                                    OverlayAction::AppLockCancelReset,
                                                                    w,
                                                                    cx,
                                                                );
                                                            }
                                                        }))
                                                        .on_click(cx.listener(move |v, _, w, cx| {
                                                            on_cancel_reset(
                                                                v,
                                                                OverlayAction::AppLockCancelReset,
                                                                w,
                                                                cx,
                                                            );
                                                        }))
                                                })
                                                .child(labels.text("appLock.reset.cancel")),
                                        )
                                        .child(
                                            div()
                                                .id("app-lock-reset-confirm").debug_selector(||"app-lock-reset-confirm".into())
                                                .track_focus(&focus_handles.reset_confirm.clone().tab_stop(!is_resetting))
                                                .flex_1()
                                                .h(px(36.0))
                                                .rounded(px(RADIUS_MD))
                                                .bg(tokens.destructive)
                                                .text_color(tokens.destructive_foreground)
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .when(is_resetting, |b| b.opacity(0.50).cursor_default())
                                                .when(!is_resetting, |b| {
                                                    b.cursor_pointer()
                                                        .hover(|s| s.bg(tokens.destructive.alpha(0.90)))
                                                        .on_key_down(cx.listener(move |v, ev: &KeyDownEvent, w, cx| {
                                                            if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                                                                cx.stop_propagation();
                                                                on_confirm_reset_key(
                                                                    v,
                                                                    OverlayAction::AppLockConfirmReset,
                                                                    w,
                                                                    cx,
                                                                );
                                                            }
                                                        }))
                                                        .on_click(cx.listener(move |v, _, w, cx| {
                                                            on_confirm_reset(
                                                                v,
                                                                OverlayAction::AppLockConfirmReset,
                                                                w,
                                                                cx,
                                                            );
                                                        }))
                                                })
                                                .child(if is_resetting {
                                                    labels.text("appLock.reset.resetting")
                                                } else {
                                                    labels.text("appLock.reset.confirm")
                                                }),
                                        ),
                                ),
                        )
                    }),
            )
            .focus_trap("app-lock-focus-trap", &focus_handles.container),
    )
    .with_priority(Z_TOAST + 10)
}

