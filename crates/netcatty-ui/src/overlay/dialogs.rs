use super::*;

pub(super) struct ConfirmKeyboardBindings;
impl Global for ConfirmKeyboardBindings {}

pub(super) type DialogKeyHandler = Rc<dyn Fn(&KeyDownEvent, &mut Window, &mut App)>;

// One entry per mounted dialog, including stacked confirmations. No references
// to dialogs or windows are retained. The active list follows element lifetime.
#[derive(Default)]
struct DialogWindows(Vec<WindowId>);
impl Global for DialogWindows {}

struct DialogMount;

pub fn has_window_dialog(window: &Window, cx: &App) -> bool {
    cx.try_global::<DialogWindows>()
        .is_some_and(|windows| windows.0.contains(&window.window_handle().window_id()))
}

#[derive(IntoElement)]
pub struct NcDialog {
    pub(super) id: ElementId,
    pub(super) tokens: UiTokens,
    pub(super) title: SharedString,
    pub(super) title_suffix: Option<SharedString>,
    title_color: Option<Hsla>,
    pub(super) title_prefix: Option<AnyElement>,
    pub(super) title_line_height: Option<f32>,
    pub(super) accessibility_label: Option<SharedString>,
    accessibility_description: Option<SharedString>,
    horizontal_inset: f32,
    pub(super) description: Option<SharedString>,
    pub(super) shadcn: bool,
    pub(super) width_px: f32,
    pub(super) list_viewport: Option<(f32, f32, f32)>,
    pub(super) dismiss_on_backdrop: bool,
    pub(super) dismiss_on_escape: bool,
    pub(super) hide_close_button: bool,
    pub(super) confirm_keyboard: Option<(FocusHandle, DialogKeyHandler)>,
    pub(super) backdrop_alpha: Option<f32>,
    pub(super) scroll_viewport_margin: Option<f32>,
    pub(super) max_height_fraction: f32,
    pub(super) footer: Option<AnyElement>,
    pub(super) on_close: Option<SharedClickHandler>,
    pub(super) on_backdrop: Option<SharedClickHandler>,
    pub(super) on_dismiss: Option<SharedDismissHandler>,
    pub(super) children: Vec<AnyElement>,
    pub(super) radius_px: Option<f32>,
    pub(super) header_padding: Option<(f32, f32, f32, f32)>,
    pub(super) content_padding: Option<(f32, f32, f32, f32)>,
    body_scroll: Option<ScrollHandle>,
    body_inset: f32,
    bottom_padding: f32,
    title_focus: Option<FocusHandle>,
    header_note: Option<AnyElement>,
    title_in_body: bool,
    pub(super) content_gap: Option<f32>,
    pub(super) footer_padding: Option<(f32, f32, f32, f32)>,
    pub(super) footer_border_color: Option<Hsla>,
    pub(super) title_font_size: Option<f32>,
    pub(super) close_button: Option<(f32, f32, f32)>,
}

impl NcDialog {
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        tokens: &UiTokens,
    ) -> Self {
        Self {
            id: id.into(),
            tokens: *tokens,
            title: title.into(),
            title_suffix: None,
            title_color: None,
            title_prefix: None,
            title_line_height: None,
            accessibility_label: None,
            accessibility_description: None,
            horizontal_inset: 16.,
            description: None,
            shadcn: false,
            width_px: 480.0,
            list_viewport: None,
            dismiss_on_backdrop: true,
            dismiss_on_escape: true,
            hide_close_button: false,
            confirm_keyboard: None,
            backdrop_alpha: None,
            scroll_viewport_margin: None,
            max_height_fraction: 1.0,
            footer: None,
            on_close: None,
            on_backdrop: None,
            on_dismiss: None,
            children: Vec::new(),
            radius_px: None,
            header_padding: None,
            content_padding: None,
            body_scroll: None,
            body_inset: 0.,
            bottom_padding: 24.,
            title_focus: None,
            header_note: None,
            title_in_body: false,
            content_gap: None,
            footer_padding: None,
            footer_border_color: None,
            title_font_size: None,
            close_button: None,
        }
    }

    /// Opt-in title size in pixels.
    pub fn title_font_size(mut self, size_px: f32) -> Self {
        self.title_font_size = Some(size_px);
        self
    }

    /// Opt-in close button placed absolutely at `(top, right)` with the given box size.
    pub fn close_button(mut self, top: f32, right: f32, size: f32) -> Self {
        self.close_button = Some((top, right, size));
        self
    }

    /// Opt-in corner radius for callers that must match a specific `DialogContent` class.
    pub fn radius(mut self, radius_px: f32) -> Self {
        self.radius_px = Some(radius_px);
        self
    }

    /// Opt-in header padding as `(top, right, bottom, left)` in pixels.
    pub fn header_padding(mut self, top: f32, right: f32, bottom: f32, left: f32) -> Self {
        self.header_padding = Some((top, right, bottom, left));
        self
    }

    /// Inset the scroll viewport, including the thumb, from both sides of the card.
    pub fn body_inset(mut self, inset: f32) -> Self {
        self.body_inset = inset;
        self
    }

    pub fn bottom_padding(mut self, padding: f32) -> Self {
        self.bottom_padding = padding;
        self
    }

    /// Keep the accessible title and close control while a custom heading
    /// scrolls with the rest of the form.
    pub fn title_in_body(mut self) -> Self {
        self.title_in_body = true;
        self
    }

    /// Keep instructions outside the scrollable body, below the title.
    pub fn header_note(mut self, note: impl IntoElement) -> Self {
        self.header_note = Some(note.into_any_element());
        self
    }

    pub fn track_title_focus(mut self, handle: &FocusHandle) -> Self {
        self.title_focus = Some(handle.clone());
        self
    }

    /// Keep a handle to the body for keyboard navigation in long forms.
    pub fn track_body_scroll(mut self, handle: &ScrollHandle) -> Self {
        self.body_scroll = Some(handle.clone());
        self
    }

    /// Opt-in scrollable content padding as `(top, right, bottom, left)` in pixels.
    pub fn content_padding(mut self, top: f32, right: f32, bottom: f32, left: f32) -> Self {
        self.content_padding = Some((top, right, bottom, left));
        self
    }

    /// Opt-in gap between content children in pixels (`space-y-4` is 16).
    pub fn content_gap(mut self, gap_px: f32) -> Self {
        self.content_gap = Some(gap_px);
        self
    }

    /// Opt-in footer padding as `(top, right, bottom, left)` in pixels.
    pub fn footer_padding(mut self, top: f32, right: f32, bottom: f32, left: f32) -> Self {
        self.footer_padding = Some((top, right, bottom, left));
        self
    }

    /// Opt-in footer top border colour; without it the layout default applies.
    pub fn footer_border(mut self, color: Hsla) -> Self {
        self.footer_border_color = Some(color);
        self
    }

    pub fn description(mut self, desc: impl Into<SharedString>) -> Self {
        self.description = Some(desc.into());
        self
    }

    /// Muted text after the title on the same line, like Electron `DialogTitle` with a second span.
    pub fn title_suffix(mut self, suffix: impl Into<SharedString>) -> Self {
        self.title_suffix = Some(suffix.into());
        self
    }

    /// Electron shadcn `DialogContent` geometry: `p-6` padding, `gap-4` between sections,
    /// `pr-8` header, 18px title, 14px description, 24px close box at `top-4 right-4`.
    pub fn shadcn_layout(mut self) -> Self {
        self.shadcn = true;
        self
    }

    /// Overrides the shadcn title line box (default 22.5px = `text-lg leading-tight`;
    /// `ConfirmDialog` uses `leading-snug` = 24.75px).
    pub fn title_line_height(mut self, line_height_px: f32) -> Self {
        self.title_line_height = Some(line_height_px);
        self
    }

    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// Override the spoken description when context is split across visible controls.
    pub fn accessibility_description(mut self, text: impl Into<SharedString>) -> Self {
        self.accessibility_description = Some(text.into());
        self
    }

    /// Minimum space on each side of the card, independent of its inner padding.
    pub fn horizontal_inset(mut self, inset: f32) -> Self {
        self.horizontal_inset = inset.max(0.);
        self
    }

    pub fn title_color(mut self, color: Hsla) -> Self {
        self.title_color = Some(color);
        self
    }

    pub fn title_prefix(mut self, icon: impl IntoElement) -> Self {
        self.title_prefix=Some(icon.into_any_element());
        self
    }

    pub fn width(mut self, width_px: f32) -> Self {
        self.width_px = width_px;
        self
    }

    /// Fit a picker to the window and let its own list handle scrolling.
    pub fn list_viewport(mut self, fraction: f32, max_height: f32, header_bottom: f32) -> Self {
        self.list_viewport = Some((fraction, max_height, header_bottom));
        self
    }

    pub fn max_height_fraction(mut self, fraction: f32) -> Self {
        self.max_height_fraction = fraction.clamp(0.0, 1.0);
        self
    }

    pub fn scroll_within_viewport(mut self, vertical_margin: f32) -> Self {
        self.scroll_viewport_margin=Some(vertical_margin);
        self
    }

    pub fn dismiss_on_backdrop(mut self, dismiss: bool) -> Self {
        self.dismiss_on_backdrop = dismiss;
        self
    }

    pub fn dismiss_on_escape(mut self, dismiss: bool) -> Self {
        self.dismiss_on_escape = dismiss;
        self
    }

    pub fn confirm_keyboard(mut self, close: &FocusHandle, handler: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static) -> Self {
        self.confirm_keyboard = Some((close.clone(), Rc::new(handler)));
        self
    }

    pub fn hide_close_button(mut self, hide: bool) -> Self {
        self.hide_close_button = hide;
        self
    }

    pub fn backdrop_alpha(mut self, alpha: f32) -> Self {
        self.backdrop_alpha = Some(alpha.clamp(0.0, 1.0));
        self
    }

    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }

    pub fn on_close(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }

    /// Override backdrop clicks when closing via X is a distinct, explicit action.
    pub fn on_backdrop(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_backdrop = Some(Rc::new(handler));
        self
    }

    /// Unified dismiss callback invoked on `X` button click, backdrop click (when enabled),
    /// AND `Escape` keydown (when enabled).
    pub fn on_dismiss(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }
}

impl ParentElement for NcDialog {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for NcDialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        window.use_keyed_state((self.id.clone(), "dialog-mount"), cx, |window, cx| {
            let id = window.window_handle().window_id();
            cx.default_global::<DialogWindows>().0.push(id);
            cx.on_release(move |_: &mut DialogMount, cx| {
                let windows = &mut cx.global_mut::<DialogWindows>().0;
                if let Some(index) = windows.iter().position(|w| *w == id) {
                    windows.swap_remove(index);
                }
            }).detach();
            DialogMount
        });
        const KEYS: &str = "NetcattyDialogControls";
        if self.confirm_keyboard.is_some() && !cx.has_global::<ConfirmKeyboardBindings>() {
            cx.bind_keys(["tab", "shift-tab", "space", "enter", "escape"]
                .map(|key| KeyBinding::new(key, NoAction, Some(KEYS))));
            cx.set_global(ConfirmKeyboardBindings);
        }
        let viewport = window.viewport_size();
        let margin = self.scroll_viewport_margin.unwrap_or(32.0);
        let available_height = (viewport.height - px(margin)).min(viewport.height * self.max_height_fraction).max(px(1.));
        let t = self.tokens.security_surface();
        let on_close_click = self.on_close;
        let on_dismiss = self.on_dismiss;
        let shadcn = self.shadcn;
        let title_suffix = self.title_suffix;
        let title_prefix = self.title_prefix;

        let mut close_btn = (!self.hide_close_button).then(|| {
            let mut btn = div()
                .id((self.id.clone(), "close"))
                .when_some(self.confirm_keyboard.as_ref(), |button, (handle, _)| {
                    button.track_focus(handle).role(Role::Button).aria_label("Close")
                        .focus_visible(move |style| style.bg(t.background).shadow(vec![
                            BoxShadow::new(px(0.), px(0.), t.ring).spread_radius(px(2.0)),
                        ]))
                })
                .when(shadcn, |btn| btn.absolute().top(px(16.0)).right(px(16.0)).w(px(24.0)).h(px(24.0)))
                .when(!shadcn, |btn| btn.w(px(28.0)).h(px(28.0)))
                .when_some(self.close_button, |btn, (top, right, size)| {
                    btn.absolute().top(px(top)).right(px(right)).w(px(size)).h(px(size))
                })
                .rounded(px(RADIUS_MD))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_color(t.muted_foreground)
                .hover(move |s| s.bg(t.subtle_hover()).text_color(t.foreground))
                .child(Icon::new(IconName::X).size(px(if shadcn { 16.0 } else { 14.0 })));
            let click_cb = on_close_click.clone();
            let dismiss_cb = on_dismiss.clone();
            if click_cb.is_some() || dismiss_cb.is_some() {
                btn = btn.on_click(move |ev, window, cx| {
                    cx.stop_propagation();
                    if let Some(cb) = &click_cb {
                        cb(ev, window, cx);
                    } else if let Some(cb) = &dismiss_cb {
                        cb(window, cx);
                    }
                });
            }
            btn
        });

        let scrim_alpha = self
            .backdrop_alpha
            .unwrap_or(if t.is_dark { 0.62 } else { 0.42 });

        let mut backdrop = div()
            .id((self.id.clone(), "backdrop"))
            .absolute()
            .inset_0()
            .bg(hsla(0.0, 0.0, 0.0, scrim_alpha))
            .flex()
            .items_center()
            .justify_center()
            .px(px(self.horizontal_inset));
        if self.dismiss_on_backdrop {
            let click_cb = self.on_backdrop.or_else(|| on_close_click.clone());
            let dismiss_cb = on_dismiss.clone();
            if click_cb.is_some() || dismiss_cb.is_some() {
                backdrop = backdrop.on_click(move |ev, window, cx| {
                    if let Some(cb) = &click_cb {
                        cb(ev, window, cx);
                    } else if let Some(cb) = &dismiss_cb {
                        cb(window, cx);
                    }
                });
            }
        }
        if self.dismiss_on_escape {
            if let Some(dismiss_cb) = on_dismiss.clone() {
                backdrop = backdrop.on_key_down(move |ev, window, cx| {
                    if ev.keystroke.key == "escape" {
                        cx.stop_propagation();
                        dismiss_cb(window, cx);
                    }
                });
            }
        }

        let dialog_id = self.id.clone();
        let body_id = self.id.clone();
        // Empty confirm dialogs have only a header and a footer. An empty
        // body would contribute a second layout gap.
        let show_body = !shadcn || !self.children.is_empty() || self.list_viewport.is_some();
        let prefix_title = title_prefix.is_some() && title_suffix.is_none();
        let mut body = div()
            .id((body_id.clone(), "body"))
            .debug_selector(move || format!("{body_id}-body"))
            .w_full()
            .min_h_0();
        if self.list_viewport.is_some() {
            body = body.flex_1().flex().flex_col().children(self.children);
        } else {
            body = body.overflow_y_scroll()
                .when_some(self.body_scroll.as_ref(), |el, scroll| el.track_scroll(scroll))
                .child(
                div().w_full()
                    .when(!shadcn, |inner| inner.px(px(20.)).py(px(8.)))
                    .when(shadcn, |inner| inner.px(px(24.)))
                    .when_some(self.content_padding, |inner, (top, right, bottom, left)| {
                        inner.pt(px(top)).pr(px(right)).pb(px(bottom)).pl(px(left))
                    })
                    .flex().flex_col()
                    .gap(px(self.content_gap.unwrap_or(12.))).children(self.children),
            );
        }
        let mut card = div()
            .id(self.id)
            .role(Role::Dialog)
            .when_some(self.confirm_keyboard, |card, (_, handler)| {
                // Handle dialog shortcuts before the focused control prepares a keyboard click.
                card.key_context(KEYS).capture_key_down(move |event, window, cx| handler(event, window, cx))
            })
            .aria_label(self.accessibility_label.unwrap_or_else(|| self.title.clone()))
            .when_some(self.accessibility_description.or_else(|| self.description.clone()), |card, text| card.aria_description(text))
            .debug_selector(move || dialog_id.to_string())
            .w(px(self.width_px).min((viewport.width - px(2. * self.horizontal_inset)).max(px(1.))))
            .max_h(available_height)
            .max_w_full()
            .when(!shadcn, |card| card.rounded(px(RADIUS_XL)))
            .when(shadcn, |card| card.rounded(px(RADIUS_LG)).relative().gap(px(16.0)).pb(px(self.bottom_padding)))
            .when_some(self.radius_px, |card, radius| card.rounded(px(radius)))
            .when(self.close_button.is_some(), |card| card.relative())
            .border_1()
            .border_color(t.border)
            .bg(t.background)
            .text_color(t.foreground)
            .shadow(t.dialog_shadow())
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation());
        if let Some((fraction, maximum, _)) = self.list_viewport {
            card = card.h((viewport.height * fraction).min(px(maximum)).min(available_height));
        }
        if self.dismiss_on_escape {
            if let Some(dismiss_cb) = on_dismiss {
                card = card.on_key_down(move |ev, window, cx| {
                    if ev.keystroke.key == "escape" {
                        cx.stop_propagation();
                        dismiss_cb(window, cx);
                    }
                });
            }
        }

        let floating_close = if self.title_in_body { close_btn.take() } else { None };
        window_dialog_overlay(
            backdrop.child(
                card
                    // Header
                    .when(!self.title_in_body, |card| card.child(
                        div()
                            .flex_shrink_0()
                            .w_full()
                            .when(!shadcn, |header| header.px(px(20.0)).pt(px(18.0)).pb(px(12.0)))
                            .when(shadcn, |header| header.px(px(24.0)).pt(px(24.0)).pr(px(32.0)).pb(px(0.0)))
                            .when_some(self.header_padding, |header, (top, right, bottom, left)| {
                                header.pt(px(top)).pr(px(right)).pb(px(bottom)).pl(px(left))
                            })
                            .when_some(self.list_viewport, |el, (_, _, bottom)| {
                                el.flex_shrink_0().px(px(16.)).pt(px(16.)).pb(px(bottom))
                                    .border_b_1().border_color(t.border.alpha(0.6))
                            })
                            .flex()
                            .flex_row()
                            .items_start()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(if shadcn { 6.0 } else { 4.0 }))
                                    .child(
                                        div()
                                            .when_some(self.title_focus, |title, handle| {
                                                title.track_focus(&handle)
                                            })
                                            // Electron `DialogTitle` with an icon uses `flex items-center gap-2`.
                                            .when_some(title_prefix, |row, icon| row.flex().items_center().gap(px(8.)).child(icon))
                                            .when(!shadcn, |row| {
                                                row.text_size(px(self.title_font_size.unwrap_or(16.0)))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(self.title_color.unwrap_or(t.foreground))
                                                    .truncate()
                                                    .when_some(self.title_line_height, |row, lh| row.line_height(px(lh)))
                                                    .child(self.title.clone())
                                            })
                                            .when(shadcn, |row| {
                                                row.flex().flex_row()
                                                    .when(prefix_title, |row| row.items_center())
                                                    .when(!prefix_title, |row| row.flex_wrap().items_baseline())
                                                    .gap(px(8.0))
                                                    .min_w_0()
                                                    .text_color(self.title_color.unwrap_or(t.foreground))
                                                    .child(
                                                        div()
                                                            .min_w_0()
                                                            .when(prefix_title, |title| title.flex_1().truncate())
                                                            .text_size(px(18.0))
                                                            .line_height(px(self
                                                                .title_line_height
                                                                .unwrap_or(22.5)))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .child(self.title.clone()),
                                                    )
                                                    .when_some(title_suffix, |row, suffix| {
                                                        row.child(
                                                            div()
                                                                .text_size(px(16.0))
                                                                .line_height(px(22.5))
                                                                .text_color(t.muted_foreground)
                                                                .child(suffix),
                                                        )
                                                    })
                                            }),
                                    )
                                    .when_some(self.description, |this, desc| {
                                        this.child(
                                            div()
                                                .when(!shadcn, |d| d.text_size(px(13.0)))
                                                .when(shadcn, |d| d.text_size(px(14.0)).line_height(px(20.0)))
                                                .text_color(t.muted_foreground)
                                                .child(desc),
                                        )
                                    })
                                    .children(self.header_note),
                            )
                            .when_some(close_btn, |this, btn| this.child(btn))
                    ))
                    .when(show_body, |card| {
                        if let Some(scroll) = self.body_scroll {
                            use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
                            let color = if t.is_dark { t.muted_foreground.alpha(0.4) } else { rgb(0xc6cbd2).into() };
                            card.child(div().relative().flex().flex_col().min_h_0()
                                .when(self.body_inset > 0., |el| el.mx(px(self.body_inset)))
                                .child(body)
                                .child(Scrollbar::vertical(&scroll)
                                    .mode(ScrollbarMode::Always)
                                    .styles(move |s| s
                                        .track(|s| s.bg(Hsla::transparent_black()))
                                        .thumb(move |s| s.bg(color).width(px(4.)).inset(px(3.)).radius(px(2.)))
                                    )))
                        } else {
                            card.child(body)
                        }
                    })
                    // Footer
                    .when_some(self.footer, |this, footer| {
                        this.child(
                            div()
                                .flex_shrink_0()
                                .w_full()
                                .when(!shadcn, |f| {
                                    f.px(px(20.0)).py(px(14.0)).border_t_1().border_color(t.border.alpha(0.6))
                                })
                                .when(shadcn, |f| f.px(px(24.0)).pb(px(0.0)))
                                .when_some(self.footer_padding, |f, (top, right, bottom, left)| {
                                    f.pt(px(top)).pr(px(right)).pb(px(bottom)).pl(px(left))
                                })
                                .when_some(self.footer_border_color, |f, color| {
                                    f.border_t_1().border_color(color)
                                })
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_end()
                                .gap(px(8.0))
                                .child(footer),
                        )
                    })
                    .children(floating_close)
                    .test_support(),
            ),
            window,
        )
    }
}

#[derive(IntoElement)]
pub struct NcConfirmDialog {
    pub(super) id: ElementId,
    pub(super) tokens: UiTokens,
    pub(super) title: SharedString,
    pub(super) message: Option<SharedString>,
    pub(super) confirm_label: SharedString,
    pub(super) cancel_label: SharedString,
    pub(super) destructive: bool,
    pub(super) busy: bool,
    pub(super) host_security_surface: bool,
    pub(super) on_confirm: Option<ClickHandler>,
    pub(super) on_cancel: Option<SharedClickHandler>,
    pub(super) on_dismiss: Option<SharedDismissHandler>,
}

impl NcConfirmDialog {
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        message: impl Into<SharedString>,
        tokens: &UiTokens,
    ) -> Self {
        let msg: SharedString = message.into();
        Self {
            id: id.into(),
            tokens: *tokens,
            title: title.into(),
            message: (!msg.is_empty()).then_some(msg),
            confirm_label: "Confirm".into(),
            cancel_label: "Cancel".into(),
            destructive: false,
            busy: false,
            host_security_surface: false,
            on_confirm: None,
            on_cancel: None,
            on_dismiss: None,
        }
    }

    pub fn new_optional(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        message: Option<SharedString>,
        tokens: &UiTokens,
    ) -> Self {
        Self {
            id: id.into(),
            tokens: *tokens,
            title: title.into(),
            message: message.filter(|m| !m.is_empty()),
            confirm_label: "Confirm".into(),
            cancel_label: "Cancel".into(),
            destructive: false,
            busy: false,
            host_security_surface: false,
            on_confirm: None,
            on_cancel: None,
            on_dismiss: None,
        }
    }

    pub fn confirm_label(mut self, label: impl Into<SharedString>) -> Self {
        self.confirm_label = label.into();
        self
    }

    pub fn cancel_label(mut self, label: impl Into<SharedString>) -> Self {
        self.cancel_label = label.into();
        self
    }

    pub fn destructive(mut self, destructive: bool) -> Self {
        self.destructive = destructive;
        self
    }

    /// Official `components/ui/confirm-dialog.tsx:54,62`: disables both Cancel and Confirm while busy.
    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }

    pub fn host_security_surface(mut self, enabled: bool) -> Self {
        self.host_security_surface = enabled;
        self
    }

    pub fn on_confirm(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_confirm = Some(Box::new(handler));
        self
    }

    pub fn on_cancel(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_cancel = Some(Rc::new(handler));
        self
    }

    pub fn on_dismiss(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for NcConfirmDialog {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = self.tokens.security_surface();
        let busy = self.busy;
        let mut cancel_btn = NcButton::new((self.id.clone(), "cancel"), &t)
            .variant(NcButtonVariant::Outline)
            .size(NcButtonSize::Sm)
            .disabled(busy)
            .accessibility_label(self.cancel_label.clone())
            .label(self.cancel_label);
        if let Some(on_cancel) = self.on_cancel.clone() {
            cancel_btn = cancel_btn.on_click(move |ev, window, cx| on_cancel(ev, window, cx));
        } else if let Some(on_dismiss) = self.on_dismiss.clone() {
            cancel_btn = cancel_btn.on_click(move |_, window, cx| on_dismiss(window, cx));
        }

        let mut confirm_btn = NcButton::new((self.id.clone(), "confirm"), &t)
            .variant(if self.destructive {
                NcButtonVariant::Destructive
            } else {
                NcButtonVariant::Default
            })
            .size(NcButtonSize::Sm)
            .disabled(busy)
            .accessibility_label(self.confirm_label.clone())
            .label(self.confirm_label);
        if let Some(on_confirm) = self.on_confirm {
            confirm_btn = confirm_btn.on_click(move |ev, window, cx| on_confirm(ev, window, cx));
        }

        let message_id = (self.id.clone(), "message");
        let mut dialog = NcDialog::new(self.id, self.title, &t)
            .width(380.0)
            .dismiss_on_backdrop(!busy)
            .dismiss_on_escape(!busy)
            .footer(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(cancel_btn)
                    .child(confirm_btn),
            );
        if let Some(msg) = self.message {
            dialog = dialog.child(
                div()
                    .id(message_id)
                    .role(Role::Paragraph)
                    .aria_label(msg.clone())
                    .min_w_0()
                    .text_size(px(14.0))
                    .text_color(t.muted_foreground)
                    .whitespace_normal()
                    .child(msg)
                    .test_support(),
            );
        }
        if let Some(on_cancel) = self.on_cancel {
            dialog = dialog.on_close(move |ev, window, cx| on_cancel(ev, window, cx));
        }
        if let Some(on_dismiss) = self.on_dismiss {
            dialog = dialog.on_dismiss(move |window, cx| on_dismiss(window, cx));
        }
        let _ = self.host_security_surface;
        dialog
    }
}

// ---------------------------------------------------------------------------
// Popover, ContextMenu & Toast
// ---------------------------------------------------------------------------

