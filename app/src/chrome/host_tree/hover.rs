use super::*;
use gpui_kit::component::text::{TextView, TextViewStyle};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

#[derive(Default, Clone)]
pub struct HoverCard(Rc<RefCell<State>>);
#[derive(Default)]
struct State {
    id: Option<String>,
    visible: bool,
    epoch: u64,
    anchor: Point<Pixels>,
    height: Pixels,
    card_bounds: Option<Bounds<Pixels>>,
}
impl HoverCard {
    fn schedule(
        &self,
        id: &str,
        opening: bool,
        anchor: Point<Pixels>,
        w: &mut Window,
        cx: &mut App,
    ) {
        let epoch = {
            let mut state = self.0.borrow_mut();
            if opening {
                if state.id.as_deref() != Some(id) {
                    state.visible = false;
                    state.card_bounds = None;
                }
                state.id = Some(id.to_owned());
                state.anchor = anchor;
                state.height = w.viewport_size().height;
            } else if state.id.as_deref() != Some(id) {
                return;
            }
            state.epoch = state.epoch.wrapping_add(1);
            state.epoch
        };
        let state = Rc::downgrade(&self.0);
        let handle = w.window_handle();
        let timer = cx
            .background_executor()
            .timer(Duration::from_millis(if opening { 650 } else { 80 }));
        cx.spawn(async move |cx| {
            timer.await;
            if let Some(slot) = state.upgrade() {
                let mut state = slot.borrow_mut();
                if state.epoch != epoch {
                    return;
                }
                if !opening {
                    let cursor = handle
                        .update(cx, |_, window, _| window.mouse_position())
                        .ok();
                    if state
                        .card_bounds
                        .zip(cursor)
                        .is_some_and(|(bounds, cursor)| bounds.contains(&cursor))
                    {
                        return;
                    }
                }
                state.visible = opening;
                if !opening {
                    state.id = None;
                }
                drop(state);
                let _ = handle.update(cx, |_, w, _| w.refresh());
            }
        })
        .detach();
    }
    pub fn dismiss(&self) {
        let mut s = self.0.borrow_mut();
        s.epoch = s.epoch.wrapping_add(1);
        s.id = None;
        s.visible = false;
        s.card_bounds = None;
    }
    fn keep(&self) {
        let mut s = self.0.borrow_mut();
        s.epoch = s.epoch.wrapping_add(1);
    }
    pub fn attach(
        &self,
        row: Stateful<Div>,
        host: &HostEntry,
        domain: Option<&Host>,
        tokens: &NetcattyTokens,
        editing: bool,
        cx: &App,
    ) -> Stateful<Div> {
        if editing {
            return row;
        }
        let anchor = Rc::new(Cell::new(Point::default()));
        let measured = anchor.clone();
        let hovering = self.clone();
        let id = host.id.clone();
        let mut row = row
            .relative()
            .child(
                canvas(
                    move |b, _, _| measured.set(point(b.right() + px(10.), b.top())),
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .on_hover(move |inside, w, cx| hovering.schedule(&id, *inside, anchor.get(), w, cx));
        let state = self.0.borrow();
        if state.visible && state.id.as_deref() == Some(host.id.as_str()) {
            let holding = self.clone();
            let id = host.id.clone();
            let measured_card = self.clone();
            let details = details(host, domain, tokens, state.height, cx)
                .relative()
                .child(
                    canvas(
                        move |bounds, _, _| measured_card.0.borrow_mut().card_bounds = Some(bounds),
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .on_hover(move |inside, w, cx| {
                    if *inside {
                        holding.keep();
                    } else {
                        holding.schedule(&id, false, Point::default(), w, cx);
                    }
                });
            row = row.child(
                deferred(
                    anchored()
                        .position(state.anchor)
                        .snap_to_window_with_margin(px(8.))
                        .child(details),
                )
                .with_priority(netcatty_ui::overlay::Z_POPOVER),
            );
        }
        row
    }
}
fn details(
    host: &HostEntry,
    domain: Option<&Host>,
    t: &NetcattyTokens,
    screen: Pixels,
    cx: &App,
) -> Stateful<Div> {
    let m = crate::chrome::i18n::Messages::current(cx);
    let rd = domain.and_then(|h| h.rdp_config.as_ref());
    let vnc = domain.and_then(|h| h.vnc_config.as_ref());
    let source = domain
        .and_then(|h| h.protocol.as_ref())
        .map_or(host.protocol.as_str(), |p| p.as_str());
    let companions = domain
        .map(crate::chrome::protocol_visuals::CompanionDesktops::from_host)
        .unwrap_or_default();
    let available = companions.names().collect::<Vec<_>>();
    let mut protocol = source.to_ascii_uppercase();
    if !available.is_empty() {
        protocol.push_str(" + ");
        protocol.push_str(&available.join(", "));
    }
    let port = match source {
        "rdp" => rd.and_then(|c| c.port),
        "vnc" => vnc.and_then(|c| c.port),
        _ => None,
    }
    .or_else(|| domain.and_then(|h| h.port))
    .unwrap_or(match source {
        "rdp" => 3389,
        "vnc" => 5900,
        _ => 22,
    });
    let fields = [
        (
            "host",
            "terminal.layer.hostTree.details.host",
            host.hostname.clone(),
        ),
        (
            "user",
            "terminal.layer.hostTree.details.user",
            domain
                .map_or(host.username.as_str(), |h| h.username.as_str())
                .trim()
                .to_owned(),
        ),
        (
            "port",
            "terminal.layer.hostTree.details.port",
            port.to_string(),
        ),
        (
            "protocol",
            "terminal.layer.hostTree.details.protocol",
            protocol,
        ),
        (
            "group",
            "terminal.layer.hostTree.details.group",
            domain.and_then(|h| h.group.clone()).unwrap_or_default(),
        ),
        (
            "tags",
            "terminal.layer.hostTree.details.tags",
            host.tags.join(", "),
        ),
    ];
    let notes = domain
        .and_then(|h| h.notes.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let avatar = render_host_distro_badge_with_override(
        Some(&host.distro),
        Some(source),
        domain.and_then(crate::shell::host_avatar_override),
        AvatarSize::Sm,
    );
    div()
        .id("sidebar-host-details")
        .debug_selector(|| "sidebar-host-details".into())
        .occlude()
        .w(px(288.))
        .max_h(screen - px(16.))
        .p(px(12.))
        .rounded(px(8.))
        .border_1()
        .border_color(t.border)
        .bg(t.popover)
        .text_color(t.popover_foreground)
        .text_xs()
        .shadow_md()
        .flex()
        .flex_col()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(
            div().flex().items_center().gap(px(8.)).child(avatar).child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(host.label.clone()),
            ),
        )
        .child(
            div().mt(px(12.)).flex().flex_col().gap(px(6.)).children(
                fields
                    .into_iter()
                    .filter(|(_, _, v)| !v.is_empty())
                    .map(|(id, key, value)| {
                        let selector = format!("sidebar-details-{id}");
                        div()
                            .debug_selector(move || selector.clone())
                            .w_full()
                            .flex()
                            .gap(px(8.))
                            .child(
                                div()
                                    .w(px(82.))
                                    .flex_shrink_0()
                                    .text_color(t.muted_foreground)
                                    .child(m.text(key)),
                            )
                            .child(div().min_w_0().flex_1().truncate().child(value))
                    }),
            ),
        )
        .when_some(notes, |card, notes| {
            let mut style = TextViewStyle::default();
            style.is_dark = to_ui_tokens(t).is_dark;
            card.child(
                div()
                    .mt(px(12.))
                    .pt(px(12.))
                    .border_t_1()
                    .border_color(t.border.alpha(0.6))
                    .child(
                        div()
                            .mb(px(4.))
                            .text_color(t.muted_foreground)
                            .child(m.text("hostDetails.notes.label")),
                    )
                    .child(
                        div()
                            .id("sidebar-detail-notes")
                            .debug_selector(|| "sidebar-detail-notes".into())
                            .overflow_y_scroll()
                            .max_h((screen * 0.44).min(px(420.)))
                            .pr(px(8.))
                            .child(
                                TextView::markdown(
                                    SharedString::from(format!("sidebar-hover-note-{}", host.id)),
                                    notes.to_owned(),
                                )
                                .style(style)
                                .selectable(true),
                            ),
                    ),
            )
        })
}
