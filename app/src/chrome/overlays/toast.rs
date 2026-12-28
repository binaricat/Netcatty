use super::*;

/// Official `ToastType` (`components/ui/toast.tsx:6`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Success,
    Error,
    Warning,
    Info,
}

impl ToastKind {
    /// Official default auto-dismiss duration in ms (`components/ui/toast.tsx:40-57`).
    pub const fn default_duration_ms(self) -> u64 {
        match self {
            Self::Success => 3000,
            Self::Error => 5000,
            Self::Warning => 4000,
            Self::Info => 3000,
        }
    }
}

/// Global toast notification entry (`components/ui/toast.tsx:8-16`).
#[derive(Clone)]
pub struct ToastItem {
    pub(super) created: Instant,
    pub id: String,
    pub kind: ToastKind,
    pub title: Option<String>,
    pub message: String,
    /// `0` means persistent (no auto-dismiss); otherwise milliseconds.
    pub duration_ms: u64,
    pub action_label: Option<String>,
    pub on_click: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl std::fmt::Debug for ToastItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToastItem")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("title", &self.title)
            .field("message", &self.message)
            .field("duration_ms", &self.duration_ms)
            .field("action_label", &self.action_label)
            .finish()
    }
}

/// Thread-safe global toast store mirroring `ToastProvider` + `toast.{success,error,warning,info}`.
pub struct ToastHub {
    pub(super) toasts: Mutex<Vec<ToastItem>>,
    pub(super) next_id: AtomicU64,
    pub(super) listeners: Mutex<Vec<async_channel::Sender<()>>>,
}

impl ToastHub {
    pub fn new() -> Self {
        Self {
            toasts: Mutex::new(Vec::new()),
            next_id: AtomicU64::new(1),
            listeners: Mutex::new(Vec::new()),
        }
    }

    #[cfg(not(test))]
    pub fn global() -> Arc<Self> {
        static GLOBAL: OnceLock<Arc<ToastHub>> = OnceLock::new();
        GLOBAL.get_or_init(|| Arc::new(Self::new())).clone()
    }

    #[cfg(test)]
    pub fn global() -> Arc<Self> {
        // Each test UI thread owns an independent application and its notification provider.
        thread_local! { static HUB: Arc<ToastHub> = Arc::new(ToastHub::new()); }
        HUB.with(Arc::clone)
    }

    pub fn push(
        &self,
        kind: ToastKind,
        message: impl Into<String>,
        title: Option<String>,
        duration_ms: Option<u64>,
        action_label: Option<String>,
        on_click: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> ToastItem {
        let seq = self.next_id.fetch_add(1, Ordering::Relaxed);
        let item = ToastItem {
            created: Instant::now(),
            id: format!("toast-{seq}"),
            kind,
            title,
            message: message.into(),
            duration_ms: duration_ms.unwrap_or_else(|| kind.default_duration_ms()),
            action_label,
            on_click,
        };
        self.toasts.lock().push(item.clone());
        self.changed();
        item
    }

    pub fn dismiss(&self, id: &str) -> bool {
        let mut guard = self.toasts.lock();
        let before = guard.len();
        guard.retain(|t| t.id != id);
        let removed = guard.len() != before;
        if removed {
            self.changed();
        }
        removed
    }

    pub fn trigger_click(&self, id: &str) -> bool {
        let cb = {
            let guard = self.toasts.lock();
            guard
                .iter()
                .find(|t| t.id == id)
                .and_then(|t| t.on_click.clone())
        };
        if let Some(cb) = cb {
            cb();
            self.dismiss(id);
            true
        } else {
            false
        }
    }

    pub fn snapshot(&self) -> Vec<ToastItem> {
        self.toasts.lock().clone()
    }

    pub fn subscribe(&self) -> async_channel::Receiver<()> {
        let (send, receive) = async_channel::bounded(1);
        self.listeners.lock().push(send);
        receive
    }

    pub(crate) fn unsubscribe(&self, changes: &async_channel::Receiver<()>) {
        changes.close();
        // A quiet window can open and close many times before the next toast.
        self.listeners.lock().retain(|listener| !listener.is_closed());
    }

    #[cfg(test)]
    pub(crate) fn listener_count(&self) -> usize {
        self.listeners.lock().len()
    }

    pub(super) fn changed(&self) {
        self.listeners.lock().retain(|listener| !matches!(
            listener.try_send(()), Err(async_channel::TrySendError::Closed(_))
        ));
    }

    pub fn next_expiration(&self) -> Option<(String, std::time::Duration)> {
        self.toasts.lock().iter().filter(|t| t.duration_ms > 0).map(|t| {
            let delay = std::time::Duration::from_millis(t.duration_ms).saturating_sub(t.created.elapsed());
            (t.id.clone(), delay)
        }).min_by_key(|(_, delay)| *delay)
    }
}

impl Default for ToastHub {
    fn default() -> Self {
        Self::new()
    }
}

/// Global imperative `toast.success` (`3000ms`, `components/ui/toast.tsx:41-44`).
pub fn toast_success(message: impl Into<String>, title: Option<String>) -> ToastItem {
    ToastHub::global().push(ToastKind::Success, message, title, None, None, None)
}

/// Global imperative `toast.error` (`5000ms`, `components/ui/toast.tsx:45-48`).
pub fn toast_error(message: impl Into<String>, title: Option<String>) -> ToastItem {
    ToastHub::global().push(ToastKind::Error, message, title, None, None, None)
}

/// Global imperative `toast.warning` (`4000ms`, `components/ui/toast.tsx:49-52`).
pub fn toast_warning(message: impl Into<String>, title: Option<String>) -> ToastItem {
    ToastHub::global().push(ToastKind::Warning, message, title, None, None, None)
}

/// Global imperative `toast.info` (`3000ms`, `components/ui/toast.tsx:53-56`).
pub fn toast_info(message: impl Into<String>, title: Option<String>) -> ToastItem {
    ToastHub::global().push(ToastKind::Info, message, title, None, None, None)
}


/// Official global `ToastContainer` (`components/ui/toast.tsx:126-177`):
/// floating bottom-right stack (`bottom-4 right-4 max-w-sm flex-col gap-2`),
/// variant border colors (`emerald-600`/`red-600`/`yellow-600`/`blue-600`),
/// 16px icons, clickable action row (`{actionLabel} ->`), and stop-propagated `X` close.
pub fn render_toast_stack<V: 'static>(
    tokens: &NetcattyTokens,
    toasts: &[ToastItem],
    on_action: impl Fn(&mut V, OverlayAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let close_hover = tokens.secondary.alpha(0.80);

    deferred(
        div()
            .id("netcatty-toast-container")
            .absolute()
            .bottom(px(16.0))
            .right(px(16.0))
            .max_w(px(384.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .children(toasts.iter().map(|toast| {
                // Keep the original errors for non-UI callers. Translate only
                // these complete local diagnostics, never arbitrary substrings.
                let key = match (toast.kind, toast.message.as_str()) {
                    (ToastKind::Error, "Enter a valid host port (1–65535) before connecting.") => Some("profile.invalidPort"),
                    (ToastKind::Error, "The saved proxy type or port is invalid. Correct the proxy before connecting.") => Some("profile.invalidProxy"),
                    (ToastKind::Error, "A proxy or jump host on this route needs a valid configuration before connecting.") => Some("profile.invalidRoute"),
                    (ToastKind::Error, "The vault is unavailable" | "The vault is unavailable.") => Some("profile.unavailable"),
                    _ => None,
                };
                let message = key.map(|key| crate::chrome::i18n::Messages::current(cx).text(key))
                    .unwrap_or(&toast.message).to_owned();
                let (icon_name, icon_color, border_color): (IconName, Hsla, Hsla) = match toast.kind {
                    ToastKind::Success => (
                        IconName::CircleCheck,
                        rgb(0x10b981).into(),
                        rgb(0x059669).into(),
                    ),
                    ToastKind::Error => (
                        IconName::CircleAlert,
                        rgb(0xef4444).into(),
                        rgb(0xdc2626).into(),
                    ),
                    ToastKind::Warning => (
                        IconName::TriangleAlert,
                        rgb(0xeab308).into(),
                        rgb(0xca8a04).into(),
                    ),
                    ToastKind::Info => (
                        IconName::Info,
                        rgb(0x3b82f6).into(),
                        rgb(0x2563eb).into(),
                    ),
                };
                let clickable = toast.on_click.is_some();
                let selector = format!("toast-item-{}", toast.id);
                let close_selector = format!("toast-close-{}", toast.id);
                let animation_id = SharedString::from(format!("toast-enter-{}", toast.id));
                let id_click = toast.id.clone();
                let id_dismiss = toast.id.clone();
                let on_click_cb = on_action.clone();
                let on_dismiss_cb = on_action.clone();

                div()
                    .id(SharedString::from(format!("toast-item-{}", toast.id)))
                    .debug_selector(move || selector)
                    .when(!clickable && cfg!(feature = "ui-tests"), |row| {
                        row.role(Role::Status).aria_label(message.clone())
                    })
                    .occlude()
                    .p(px(12.0))
                    .rounded(px(RADIUS_LG))
                    .border_1()
                    .border_color(border_color)
                    .bg(tokens.card)
                    .shadow(crate::ui_bridge::to_ui_tokens(tokens).popover_shadow())
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(12.0))
                    .when(clickable, |el| {
                        el.role(Role::Button).tab_index(0).cursor_pointer()
                            .hover(|s| s.opacity(0.90))
                            .on_click(cx.listener(move |v, _, w, cx| {
                                on_click_cb(v, OverlayAction::ClickToast(id_click.clone()), w, cx);
                            }))
                    })
                    .child(
                        div()
                            .flex_shrink_0()
                            .mt(px(2.0))
                            .child(Icon::new(icon_name).size(px(16.0)).text_color(icon_color)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            // Match text-sm/5 and text-xs/4. Inherited terminal
                            // line spacing would extend the stack over drop targets.
                            .line_height(px(20.0))
                            .when_some(toast.title.clone(), |el, title| {
                                el.child(
                                    div()
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(fg)
                                        .child(title),
                                )
                            })
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .text_color(muted)
                                    .child(message),
                            )
                            .when_some(
                                clickable
                                    .then(|| toast.action_label.clone())
                                    .flatten(),
                                |el, action_label| {
                                    el.child(
                                        div()
                                            .mt(px(4.0))
                                            .text_size(px(12.0))
                                            .line_height(px(16.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(tokens.primary)
                                            .child(format!("{action_label} →")),
                                    )
                                },
                            ),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("toast-close-{}", toast.id)))
                            .debug_selector(move || close_selector)
                            .role(Role::Button).tab_index(0)
                            .flex_shrink_0()
                            .p(px(4.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .text_color(muted)
                            .hover(move |s| s.bg(close_hover))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |v, _, w, cx| {
                                cx.stop_propagation();
                                on_dismiss_cb(
                                    v,
                                    OverlayAction::DismissToast(id_dismiss.clone()),
                                    w,
                                    cx,
                                );
                            }))
                            .child(Icon::new(IconName::X).size(px(14.0))),
                    )
                    .with_animation(animation_id, Animation::new(std::time::Duration::from_millis(200)), |row, progress| {
                        row.relative().left(px(20.) * (1. - progress)).opacity(progress)
                    })
            })),
    )
    .with_priority(Z_TOAST)
}
