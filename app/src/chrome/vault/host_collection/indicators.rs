//! Inline controls on host and group rows must not activate or drag their parent.
use super::*;
use gpui_kit::component::text::{TextView, TextViewStyle};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

const HOVER_DELAY: Duration = Duration::from_millis(180);

pub(super) fn desktop_indicators<V: 'static>(
    tokens: &NetcattyTokens,
    host: &HostEntry,
    meta: HostCardMeta,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &Context<V>,
) -> Vec<AnyElement> {
    let mut icons = Vec::new();
    let dark = tokens.resolved_mode == ResolvedThemeMode::Dark;
    let messages = crate::chrome::i18n::Messages::current(cx);
    for (protocol, label, key, light, night, hover_light, hover_dark) in [
        (
            HostProtocol::Rdp,
            "RDP",
            "vault.hosts.connectRdp",
            0x3b82f6,
            0x60a5fa,
            0x2563eb,
            0x93c5fd,
        ),
        (
            HostProtocol::Vnc,
            "VNC",
            "vault.hosts.connectVnc",
            0x14b8a6,
            0x2dd4bf,
            0x0d9488,
            0x5eead4,
        ),
    ] {
        let companion = host.protocol != protocol;
        if companion && !meta.companions.names().any(|name| name == label) {
            continue;
        }
        let hint = if companion { messages.text(key) } else { label };
        let id = format!(
            "host-{}-{}-{}",
            host.id,
            if companion { "companion" } else { "primary" },
            protocol.as_str()
        );
        let color = rgb(if dark { night } else { light });
        let hover = rgb(if dark { hover_dark } else { hover_light });
        let group = SharedString::from(id.clone());
        let glyph = svg()
            .path(if protocol == HostProtocol::Rdp {
                "icons/rdp-protocol.svg"
            } else {
                "icons/vnc-protocol.svg"
            })
            .size(px(14.))
            .flex_shrink_0()
            .text_color(color)
            .when(companion, |el| {
                el.group_hover(group.clone(), move |s| s.text_color(hover))
            });
        let mut button = div()
            .group(group)
            .id(SharedString::from(id.clone()))
            .debug_selector(move || id.clone())
            .flex_shrink_0()
            .size(px(14.))
            .flex()
            .items_center()
            .justify_center()
            .aria_label(hint)
            .tooltip(netcatty_ui::controls::nc_tooltip_builder(
                hint,
                crate::ui_bridge::to_ui_tokens(tokens),
            ))
            .tooltip_show_delay(HOVER_DELAY);
        if companion {
            let host_id = host.id.clone();
            let trigger = on_action.clone();
            let key_host = host_id.clone();
            let key_trigger = trigger.clone();
            button = button
                .role(Role::Button)
                .focusable()
                .tab_index(0)
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_key_down(cx.listener(move |view, ev: &KeyDownEvent, w, cx| {
                    if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                        w.prevent_default();
                        cx.stop_propagation();
                        if !ev.is_held {
                            key_trigger(
                                view,
                                VaultAction::ConnectDesktop(key_host.clone(), protocol),
                                w,
                                cx,
                            );
                        }
                    }
                }))
                .on_click(cx.listener(move |view, event: &ClickEvent, w, cx| {
                    cx.stop_propagation();
                    if event.click_count() <= 1 {
                        trigger(
                            view,
                            VaultAction::ConnectDesktop(host_id.clone(), protocol),
                            w,
                            cx,
                        );
                    }
                }));
        }
        let icon = button.child(glyph).into_any_element();
        if companion {
            icons.push(icon);
        } else {
            icons.insert(0, icon);
        }
    }
    icons
}

pub(super) fn group_note<'a>(
    groups: &'a [netcatty_domain::models::GroupConfig],
    path: &str,
) -> Option<&'a str> {
    groups.iter().find(|g| g.path == path)?.notes.as_deref()
}

pub(super) fn note(
    tokens: &NetcattyTokens,
    id: &str,
    notes: Option<&str>,
    group: bool,
) -> Option<AnyElement> {
    let text = crate::chrome::vault::notes::trim_note_field(notes?);
    if text.is_empty() {
        return None;
    }
    Some(
        NoteIndicator {
            selector: format!("vault-{}-notes-{id}", if group { "group" } else { "host" }).into(),
            label: if group { "Group notes" } else { "Host notes" },
            tokens: *tokens,
            text: text.to_owned().into(),
        }
        .into_any_element(),
    )
}

// The built-in hoverable tooltip uses a fixed 500ms close delay and follows
// the pointer. HostNotesIndicator anchors to the trigger with an 80ms grace
// period for moving across the gap. Drop the pending timer with its row.
#[derive(Clone, Default)]
struct NoteHover {
    visible: Rc<Cell<bool>>,
    timer: Rc<RefCell<Option<Task<()>>>>,
    trigger: netcatty_ui::overlay::MenuTriggerBounds,
}

impl NoteHover {
    fn schedule(&self, show: bool, window: &Window, cx: &mut App) {
        self.timer.borrow_mut().take();
        if self.visible.get() == show {
            return;
        }
        let delay = if show {
            HOVER_DELAY
        } else {
            Duration::from_millis(80)
        };
        let timer = cx.background_executor().timer(delay);
        let handle = window.window_handle();
        let visible = self.visible.clone();
        *self.timer.borrow_mut() = Some(cx.spawn(async move |cx| {
            timer.await;
            visible.set(show);
            let _ = handle.update(cx, |_, w, _| w.refresh());
        }));
    }

    fn dismiss(&self, window: &mut Window) {
        self.timer.borrow_mut().take();
        self.visible.set(false);
        window.refresh();
    }
}

#[derive(IntoElement)]
struct NoteIndicator {
    selector: SharedString,
    label: &'static str,
    tokens: NetcattyTokens,
    text: SharedString,
}

impl RenderOnce for NoteIndicator {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = SharedString::from(format!("{}-state", self.selector));
        let state = w.use_keyed_state(key, cx, |w, cx| {
            let focus = cx.focus_handle().tab_stop(true);
            let hover = NoteHover::default();
            let enter = hover.clone();
            let leave = hover.clone();
            let watch_focus = w.on_focus_in(&focus, cx, move |w, cx| enter.schedule(true, w, cx));
            let watch_blur =
                w.on_focus_out(&focus, cx, move |_, w, cx| leave.schedule(false, w, cx));
            (focus, hover, watch_focus, watch_blur)
        });
        let (focus, hover, ..) = state.read(cx);
        let focus = focus.clone();
        let hover = hover.clone();
        let pointer = hover.clone();
        let selector = self.selector.clone();
        let tokens = self.tokens;
        let trigger = div()
            .id(self.selector.clone())
            .debug_selector(move || selector.to_string())
            .role(Role::Button)
            .aria_label(self.label)
            .track_focus(&focus)
            .focus_visible(move |el| el.bg(tokens.secondary).text_color(tokens.foreground))
            .relative()
            .cursor_pointer()
            .size(px(16.))
            .rounded(px(4.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .text_color(tokens.muted_foreground)
            .hover(move |el| el.text_color(tokens.foreground))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(|ev, w, cx| {
                if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                    w.prevent_default();
                    cx.stop_propagation();
                }
            })
            .on_click(|_, _, cx| cx.stop_propagation())
            .on_hover(move |inside, w, cx| pointer.schedule(*inside, w, cx))
            .child(hover.trigger.marker())
            .child(Icon::new(IconName::FileText).size(px(12.)));
        let Some(bounds) = hover.trigger.bounds().filter(|_| hover.visible.get()) else {
            return trigger;
        };
        let owner = w.window_handle();
        let esc = hover.clone();
        w.use_keyed_state(
            SharedString::from(format!("{}-escape", self.selector)),
            cx,
            |_, cx| {
                cx.intercept_keystrokes(move |event, w, cx| {
                    if w.window_handle() == owner
                        && event.keystroke.key == "escape"
                        && esc.visible.get()
                    {
                        w.prevent_default();
                        cx.stop_propagation();
                        esc.dismiss(w);
                    }
                })
            },
        );
        let card = self.preview(hover, w.viewport_size());
        trigger.child(
            deferred(
                anchored()
                    .anchor(Anchor::BottomLeft)
                    .attach(bounds, Anchor::TopLeft)
                    .offset(point(px(0.), px(-4.)))
                    .snap_to_window_with_margin(px(16.))
                    .child(card),
            )
            .with_priority(netcatty_ui::overlay::Z_POPOVER + 1),
        )
    }
}

impl NoteIndicator {
    fn preview(self, hover: NoteHover, viewport: Size<Pixels>) -> impl IntoElement {
        let t = self.tokens;
        let outside = hover.clone();
        let mut style = TextViewStyle::default();
        style.is_dark = t.resolved_mode == ResolvedThemeMode::Dark;
        style.paragraph_gap = rems(0.25);
        style.heading_font_size = Some(std::sync::Arc::new(|level, _| {
            px(if level <= 2 { 14. } else { 12. })
        }));
        div()
            .id("vault-notes-preview")
            .debug_selector(|| "vault-notes-preview".into())
            .occlude()
            .p(px(12.))
            .w((viewport.width - px(32.)).clamp(px(1.), px(320.)))
            .border_1()
            .border_color(t.border.alpha(0.6))
            .rounded(px(8.))
            .bg(t.popover)
            .text_color(t.popover_foreground.alpha(0.9))
            .text_size(px(12.))
            .line_height(px(19.))
            .shadow_md()
            .on_hover(move |inside, w, cx| hover.schedule(*inside, w, cx))
            .on_mouse_down_out(move |ev, w, _| {
                if !outside
                    .trigger
                    .bounds()
                    .is_some_and(|bounds| bounds.contains(&ev.position))
                {
                    outside.dismiss(w);
                }
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .id("vault-notes-preview-scroll")
                    .pr(px(4.))
                    .overflow_y_scroll()
                    .max_h((viewport.height - px(56.)).clamp(px(1.), px(240.)))
                    .child(
                        TextView::markdown("vault-note", self.text.clone())
                            .style(style)
                            .selectable(true)
                            // Synced notes can contain external URLs. Hovering must never fetch or open them.
                            .image_source(|_| ImageSource::Custom(std::sync::Arc::new(|_, _| None)))
                            .link(|_, _| None),
                    ),
            )
    }
}
