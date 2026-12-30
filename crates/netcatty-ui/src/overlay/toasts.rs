use super::*;

/// Official `components/ui/toast.tsx` default durations (ms). `0` means persistent (no auto-dismiss).
pub const TOAST_DURATION_SUCCESS_MS: u64 = 3000;
pub const TOAST_DURATION_ERROR_MS: u64 = 5000;
pub const TOAST_DURATION_WARNING_MS: u64 = 4000;
pub const TOAST_DURATION_INFO_MS: u64 = 3000;
pub const TOAST_DURATION_DEFAULT_MS: u64 = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NcToastVariant {
    #[default]
    Info,
    Success,
    Warning,
    Error,
}

impl NcToastVariant {
    pub const fn default_duration_ms(self) -> u64 {
        match self {
            Self::Success => TOAST_DURATION_SUCCESS_MS,
            Self::Error => TOAST_DURATION_ERROR_MS,
            Self::Warning => TOAST_DURATION_WARNING_MS,
            Self::Info => TOAST_DURATION_INFO_MS,
        }
    }
}

/// Options for imperative `toast::{success,error,warning,info}` (`components/ui/toast.tsx:22-27`).
#[derive(Default)]
pub struct NcToastOptions {
    pub title: Option<SharedString>,
    /// Override auto-dismiss duration in ms. `Some(0)` creates a persistent toast (never auto-dismissed).
    pub duration_ms: Option<u64>,
    pub action_label: Option<SharedString>,
    pub on_click: Option<Rc<dyn Fn(&mut Window, &mut App) + 'static>>,
}

impl NcToastOptions {
    pub fn title(title: impl Into<SharedString>) -> Self {
        Self {
            title: Some(title.into()),
            ..Self::default()
        }
    }

    pub fn persistent() -> Self {
        Self {
            duration_ms: Some(0),
            ..Self::default()
        }
    }

    pub fn with_duration_ms(mut self, duration_ms: u64) -> Self {
        self.duration_ms = Some(duration_ms);
        self
    }

    pub fn with_action(
        mut self,
        label: impl Into<SharedString>,
        handler: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.action_label = Some(label.into());
        self.on_click = Some(Rc::new(handler));
        self
    }
}

#[derive(Clone)]
pub struct NcToastRecord {
    pub id: u64,
    pub variant: NcToastVariant,
    pub title: Option<SharedString>,
    pub message: SharedString,
    pub duration_ms: u64,
    pub action_label: Option<SharedString>,
    pub on_click: Option<Rc<dyn Fn(&mut Window, &mut App) + 'static>>,
}

/// Global toast queue (`components/ui/toast.tsx:77-124` `ToastProvider` parity).
#[derive(Default)]
pub struct NcToastStore {
    pub(super) next_id: u64,
    pub(super) toasts: Vec<NcToastRecord>,
}

impl Global for NcToastStore {}

impl NcToastStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(
        &mut self,
        variant: NcToastVariant,
        message: impl Into<SharedString>,
        options: NcToastOptions,
    ) -> NcToastRecord {
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let duration_ms = options
            .duration_ms
            .unwrap_or_else(|| variant.default_duration_ms());
        let record = NcToastRecord {
            id: self.next_id,
            variant,
            title: options.title,
            message: message.into(),
            duration_ms,
            action_label: options.action_label,
            on_click: options.on_click,
        };
        self.toasts.push(record.clone());
        record
    }

    pub fn dismiss(&mut self, id: u64) -> bool {
        let before = self.toasts.len();
        self.toasts.retain(|t| t.id != id);
        self.toasts.len() != before
    }

    pub fn clear(&mut self) {
        self.toasts.clear();
    }

    pub fn toasts(&self) -> &[NcToastRecord] {
        &self.toasts
    }

    pub fn is_empty(&self) -> bool {
        self.toasts.is_empty()
    }

    /// Official `toast.tsx:86`: skip auto-dismiss timer when `duration === 0`.
    pub const fn should_auto_dismiss(duration_ms: u64) -> bool {
        duration_ms > 0
    }
}

/// Imperative global toast API (`components/ui/toast.tsx:31-57` & `application/notification.ts`).
pub mod toast {
    use super::super::*;

    pub fn show(
        cx: &mut App,
        variant: NcToastVariant,
        message: impl Into<SharedString>,
        options: NcToastOptions,
    ) -> u64 {
        if !cx.has_global::<NcToastStore>() {
            cx.set_global(NcToastStore::new());
        }
        let record = cx
            .global_mut::<NcToastStore>()
            .push(variant, message, options);
        let id = record.id;
        let duration_ms = record.duration_ms;
        cx.refresh_windows();

        if NcToastStore::should_auto_dismiss(duration_ms) {
            cx.spawn(async move |async_app: &mut AsyncApp| {
                async_app
                    .background_executor()
                    .timer(Duration::from_millis(duration_ms))
                    .await;
                let _ = async_app.update(|cx| {
                    if cx.has_global::<NcToastStore>()
                        && cx.global_mut::<NcToastStore>().dismiss(id)
                    {
                        cx.refresh_windows();
                    }
                });
            })
            .detach();
        }
        id
    }

    pub fn success(
        cx: &mut App,
        message: impl Into<SharedString>,
        options: NcToastOptions,
    ) -> u64 {
        show(cx, NcToastVariant::Success, message, options)
    }

    pub fn error(cx: &mut App, message: impl Into<SharedString>, options: NcToastOptions) -> u64 {
        show(cx, NcToastVariant::Error, message, options)
    }

    pub fn warning(
        cx: &mut App,
        message: impl Into<SharedString>,
        options: NcToastOptions,
    ) -> u64 {
        show(cx, NcToastVariant::Warning, message, options)
    }

    pub fn info(cx: &mut App, message: impl Into<SharedString>, options: NcToastOptions) -> u64 {
        show(cx, NcToastVariant::Info, message, options)
    }

    pub fn dismiss(cx: &mut App, id: u64) {
        if cx.has_global::<NcToastStore>() && cx.global_mut::<NcToastStore>().dismiss(id) {
            cx.refresh_windows();
        }
    }
}

#[derive(IntoElement)]
pub struct NcToast {
    pub(super) id: ElementId,
    pub(super) tokens: UiTokens,
    pub(super) variant: NcToastVariant,
    pub(super) title: SharedString,
    pub(super) description: Option<SharedString>,
    pub(super) action_label: Option<SharedString>,
    pub(super) on_click: Option<SharedDismissHandler>,
    pub(super) on_dismiss: Option<ClickHandler>,
    pub(super) defer_paint: bool,
}

impl NcToast {
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        tokens: &UiTokens,
    ) -> Self {
        Self {
            id: id.into(),
            tokens: *tokens,
            variant: NcToastVariant::Info,
            title: title.into(),
            description: None,
            action_label: None,
            on_click: None,
            on_dismiss: None,
            defer_paint: true,
        }
    }

    pub fn variant(mut self, variant: NcToastVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn description(mut self, desc: impl Into<SharedString>) -> Self {
        self.description = Some(desc.into());
        self
    }

    pub fn action_label(mut self, label: impl Into<SharedString>) -> Self {
        self.action_label = Some(label.into());
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    pub fn on_dismiss(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_dismiss = Some(Box::new(handler));
        self
    }

    pub(super) fn inline(mut self) -> Self {
        self.defer_paint = false;
        self
    }
}

impl RenderOnce for NcToast {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let (icon, accent) = match self.variant {
            NcToastVariant::Info => (IconName::Info, t.sky()),
            NcToastVariant::Success => (IconName::CircleCheck, t.emerald()),
            NcToastVariant::Warning => (IconName::TriangleAlert, t.amber()),
            NcToastVariant::Error => (IconName::CircleAlert, t.destructive),
        };
        let is_clickable = self.on_click.is_some();

        let mut card = div()
            .id(self.id.clone())
            .min_w(px(280.0))
            .max_w(px(384.0))
            .p(px(12.0))
            .rounded(px(RADIUS_LG))
            .border_1()
            .border_color(accent)
            .bg(t.card)
            .shadow(t.popover_shadow())
            .flex()
            .flex_row()
            .items_start()
            .gap(px(12.0))
            .when(is_clickable, |this| {
                this.cursor_pointer().hover(|s| s.opacity(0.90))
            })
            .child(
                div()
                    .pt(px(2.0))
                    .flex_shrink_0()
                    .child(Icon::new(icon).size(px(16.0)).text_color(accent)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.foreground)
                            .whitespace_normal()
                            .child(self.title),
                    )
                    .when_some(self.description, |this, desc| {
                        this.child(
                            div()
                                .text_size(px(13.5))
                                .text_color(t.muted_foreground)
                                .whitespace_normal()
                                .child(desc),
                        )
                    })
                    .when_some(self.action_label, |this, label| {
                        this.child(
                            div()
                                .mt(px(4.0))
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.primary)
                                .child(format!("{label} →")),
                        )
                    }),
            )
            .when_some(self.on_dismiss, |this, on_dismiss| {
                this.child(
                    div()
                        .id((self.id, "dismiss"))
                        .w(px(22.0))
                        .h(px(22.0))
                        .rounded(px(RADIUS_SM))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_color(t.muted_foreground)
                        .hover(move |s| s.bg(t.subtle_hover()).text_color(t.foreground))
                        .on_click(move |ev, window, cx| {
                            cx.stop_propagation();
                            on_dismiss(ev, window, cx);
                        })
                        .child(Icon::new(IconName::X).size(px(14.0))),
                )
            });

        if let Some(on_click) = self.on_click {
            card = card.on_click(move |_, window, cx| {
                on_click(window, cx);
            });
        }

        if self.defer_paint {
            deferred(card).with_priority(Z_TOAST).into_any_element()
        } else {
            card.into_any_element()
        }
    }
}

/// Floating bottom-right toast stack (`components/ui/toast.tsx:126-142` `ToastContainer` parity).
/// Renders nothing when `NcToastStore` is empty. Mount once at the root shell.
#[derive(IntoElement)]
pub struct NcToastContainer {
    pub(super) tokens: UiTokens,
}

impl NcToastContainer {
    pub fn new(tokens: &UiTokens) -> Self {
        Self { tokens: *tokens }
    }
}

impl RenderOnce for NcToastContainer {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let records: Vec<NcToastRecord> = cx
            .try_global::<NcToastStore>()
            .map(|s| s.toasts().to_vec())
            .unwrap_or_default();
        if records.is_empty() {
            return div().into_any_element();
        }
        let t = self.tokens;
        let items: Vec<AnyElement> = records
            .into_iter()
            .map(|rec| {
                let id = rec.id;
                let (title, desc) = match rec.title {
                    Some(title) => (title, Some(rec.message)),
                    None => (rec.message, None),
                };
                let mut item = NcToast::new(SharedString::from(format!("nc-toast-{id}")), title, &t)
                    .inline()
                    .variant(rec.variant)
                    .on_dismiss(move |_, _, cx| toast::dismiss(cx, id));
                if let Some(d) = desc {
                    item = item.description(d);
                }
                if let Some(action_label) = rec.action_label {
                    item = item.action_label(action_label);
                }
                if let Some(cb) = rec.on_click {
                    item = item.on_click(move |window, cx| {
                        cb(window, cx);
                        toast::dismiss(cx, id);
                    });
                }
                item.into_any_element()
            })
            .collect();

        deferred(
            div()
                .id("nc-toast-container")
                .absolute()
                .bottom(px(16.0))
                .right(px(16.0))
                .max_w(px(384.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .children(items),
        )
        .with_priority(Z_TOAST)
        .into_any_element()
    }
}

