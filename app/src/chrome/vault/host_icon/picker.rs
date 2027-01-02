use super::*;
use crate::chrome::distro_avatar::{
    lookup_distro, render_host_distro_badge_with_override, DEFAULT_DISTRO_BG_HEX,
};
use gpui_kit::base::{Popover, PopoverState};
use netcatty_domain::host_tree::{LINUX_DISTRO_OPTIONS, NETWORK_DEVICE_OPTIONS};
use netcatty_ui::i18n::Messages;
use std::rc::Rc;

type Choose = Rc<dyn Fn(HostIconPickerAction, &mut Window, &mut App)>;

#[derive(Clone, Copy)]
enum Badge {
    Brand(&'static str),
    Type(HostIconId, u32),
    Color(u32),
}
impl Badge {
    fn render(self, border: Hsla) -> AnyElement {
        let square = div()
            .size(px(16.))
            .rounded(px(2.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden();
        match self {
            Self::Brand(id) => {
                let spec = lookup_distro(id);
                let shape = spec.and_then(|spec| spec.logo_path).map_or_else(
                    || {
                        div()
                            .size(px(8.))
                            .rounded_full()
                            .bg(white().alpha(0.7))
                            .into_any_element()
                    },
                    |path| {
                        svg()
                            .path(path)
                            .size(px(12.))
                            .text_color(white())
                            .into_any_element()
                    },
                );
                square
                    .bg(rgb(spec.map_or(DEFAULT_DISTRO_BG_HEX, |spec| spec.bg_hex)))
                    .child(shape)
                    .into_any_element()
            }
            Self::Type(id, hex) => square
                .bg(rgb(hex))
                .child(Icon::new(id.icon_name()).size(px(12.)).text_color(white()))
                .into_any_element(),
            Self::Color(hex) => div()
                .size(px(16.))
                .flex_shrink_0()
                .rounded_full()
                .border_1()
                .border_color(border.alpha(0.7))
                .bg(rgb(hex))
                .into_any_element(),
        }
    }
}

#[derive(Clone)]
struct Choice {
    id: String,
    text: String,
    badge: Option<Badge>,
    action: HostIconPickerAction,
    selected: bool,
}

fn content(text: String, badge: Option<Badge>, border: Hsla) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .flex_1()
        .min_w_0()
        .when_some(badge, |el, b| el.child(b.render(border)))
        .child(div().min_w_0().truncate().child(text))
}
fn field(label: &'static str, value: impl IntoElement, muted: Hsla) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(div().text_size(px(12.)).text_color(muted).child(label))
        .child(value)
}
#[derive(IntoElement)]
struct FieldRow {
    first: Option<AnyElement>,
    second: AnyElement,
}
impl RenderOnce for FieldRow {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .w_full()
            .flex()
            .gap(px(8.))
            .when(window.viewport_size().width < px(768.), |el| el.flex_col())
            .children(self.first)
            .child(self.second)
    }
}

fn display(text: String, badge: Option<Badge>, t: &NetcattyTokens) -> Div {
    div()
        .h(px(32.))
        .w_full()
        .flex()
        .items_center()
        .px(px(12.))
        .rounded(px(6.))
        .border_1()
        .border_color(t.border.alpha(0.6))
        .bg(t.background.alpha(0.5))
        .text_size(px(14.))
        .child(content(text, badge, t.border))
}

#[derive(Default)]
struct MenuNavigation {
    active: Option<usize>,
    query: String,
    typed_at: Option<std::time::Instant>,
    scroll: UniformListScrollHandle,
}

fn select(
    id: &'static str,
    title: String,
    badge: Option<Badge>,
    options: Vec<Choice>,
    tabs: Option<bool>,
    choose: Choose,
    m: Messages,
    t: NetcattyTokens,
) -> impl IntoElement {
    Popover::new(id)
        .w_full()
        .trigger_with(move |open, _, _| {
            div()
                .id(SharedString::from(format!("{id}-button")))
                .debug_selector(move || id.to_string())
                .w_full()
                .h(px(32.))
                .px(px(12.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(6.))
                .border_1()
                .border_color(if open { t.ring } else { t.input })
                .bg(t.background)
                .cursor_pointer()
                .text_size(px(14.))
                .child(content(title, badge, t.border))
                .child(
                    Icon::new(IconName::ChevronDown)
                        .size(px(14.))
                        .text_color(t.muted_foreground),
                )
                .into_any_element()
        })
        .content(move |popover, window, cx| {
            let nav = window.use_keyed_state(
                SharedString::from(format!("{id}-nav-{tabs:?}")),
                cx,
                |_, _| MenuNavigation::default(),
            );
            let active = nav
                .read(cx)
                .active
                .unwrap_or_else(|| {
                    options
                        .iter()
                        .position(|option| option.selected)
                        .unwrap_or(0)
                })
                .min(options.len() - 1);
            let scroll = nav.read(cx).scroll.clone();
            let choices = options.clone();
            let invoke = choose.clone();
            let mut menu = div()
                .track_focus(&popover.focus_handle(cx))
                .on_key_down(cx.listener(
                    move |popover: &mut PopoverState, ev: &KeyDownEvent, w, cx| {
                        let key = &ev.keystroke.key;
                        let next = match key.as_str() {
                            "enter" | "space" | " " => {
                                cx.stop_propagation();
                                popover.dismiss(w, cx);
                                invoke(choices[active].action.clone(), w, cx);
                                return;
                            }
                            "down" => (active + 1).min(choices.len() - 1),
                            "up" => active.saturating_sub(1),
                            "home" => 0,
                            "end" => choices.len() - 1,
                            _ if key.chars().count() == 1
                                && !ev.keystroke.modifiers.control
                                && !ev.keystroke.modifiers.platform =>
                            {
                                let now = std::time::Instant::now();
                                let query = nav.update(cx, |n, _| {
                                    if n.typed_at.is_none_or(|last| {
                                        now.duration_since(last) > std::time::Duration::from_secs(1)
                                    }) {
                                        n.query.clear();
                                    }
                                    n.query.push_str(&key.to_lowercase());
                                    n.typed_at = Some(now);
                                    n.query.clone()
                                });
                                choices
                                    .iter()
                                    .position(|choice| {
                                        choice.text.to_lowercase().starts_with(&query)
                                    })
                                    .unwrap_or(active)
                            }
                            _ => return,
                        };
                        cx.stop_propagation();
                        nav.update(cx, |n, _| {
                            n.active = Some(next);
                            n.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
                        });
                        w.refresh();
                    },
                ))
                .id(SharedString::from(format!("{id}-options")))
                .debug_selector(move || format!("{id}-list"))
                .occlude()
                .w(px(if tabs.is_some() { 256. } else { 180. }))
                .rounded(px(6.))
                .p(px(4.))
                .border_1()
                .border_color(t.border.alpha(0.6))
                .bg(t.popover)
                .text_color(t.foreground)
                .shadow_md()
                .flex()
                .flex_col();
            if let Some(is_type) = tabs {
                menu = menu.child(
                    div()
                        .flex()
                        .gap(px(2.))
                        .p(px(2.))
                        .mb(px(4.))
                        .rounded(px(6.))
                        .bg(t.secondary.alpha(0.5))
                        .children(
                            [
                                (false, "host-icon-tab-brand", "hostDetails.icon.tab.brand"),
                                (true, "host-icon-tab-type", "hostDetails.icon.tab.type"),
                            ]
                            .map(|(ty, id, key)| {
                                let cb = choose.clone();
                                div()
                                    .id(id)
                                    .debug_selector(move || id.to_string())
                                    .flex_1()
                                    .h(px(28.))
                                    .rounded(px(4.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(12.))
                                    .cursor_pointer()
                                    .when(ty == is_type, |el| el.bg(t.background).shadow_sm())
                                    .on_click(move |_, w, cx| {
                                        cx.stop_propagation();
                                        cb(HostIconPickerAction::SetDropdownTabType(ty), w, cx);
                                    })
                                    .child(m.text(key))
                            }),
                        ),
                );
            }
            let popover_weak = cx.entity().downgrade();
            let items = Rc::new(options);
            let item_count = items.len();
            let cb_row = choose.clone();
            let rows = div()
                .id(SharedString::from(format!("{id}-scroll")))
                .debug_selector(move || format!("{id}-scroll"))
                .w_full()
                .max_h(px(256.))
                .overflow_hidden()
                .child(
                    uniform_list(
                        SharedString::from(format!("{id}-virtual")),
                        item_count,
                        move |range, _, _| {
                            range
                                .map(|index| {
                                    let Choice {
                                        id: row_id,
                                        text,
                                        badge,
                                        action,
                                        selected,
                                    } = items[index].clone();
                                    let debug_id = row_id.clone();
                                    let cb = cb_row.clone();
                                    let pop = popover_weak.clone();
                                    div()
                                        .id(SharedString::from(row_id))
                                        .debug_selector(move || debug_id.clone())
                                        .w_full()
                                        .h(px(30.))
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .px(px(8.))
                                        .rounded(px(4.))
                                        .cursor_pointer()
                                        .text_size(px(14.))
                                        .when(index == active, |el| el.bg(t.secondary))
                                        .hover(move |s| s.bg(t.secondary))
                                        .child(content(text, badge, t.border))
                                        .when(selected, |el| {
                                            el.child(Icon::new(IconName::Check).size(px(14.)))
                                        })
                                        .on_click(move |_, w, cx| {
                                            cx.stop_propagation();
                                            if let Some(p) = pop.upgrade() {
                                                p.update(cx, |popover, cx| popover.dismiss(w, cx));
                                            }
                                            cb(action.clone(), w, cx);
                                        })
                                        .into_any_element()
                                })
                                .collect::<Vec<_>>()
                        },
                    )
                    .track_scroll(&scroll)
                    .with_sizing_behavior(ListSizingBehavior::Infer)
                    .w_full()
                    .max_h(px(256.)),
                );
            menu.child(rows)
        })
}

pub fn render_host_icon_picker<V: 'static>(
    t: &NetcattyTokens,
    distro: &str,
    manual_brand: &str,
    hide_auto: bool,
    state: &HostIconPickerState,
    on_action: impl Fn(&mut V, HostIconPickerAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let m = Messages::current(cx);
    let weak = cx.weak_entity();
    let choose: Choose = Rc::new(move |act, w, cx| {
        let _ = weak.update(cx, |v, cx| on_action(v, act, w, cx));
    });
    let ui = crate::ui_bridge::to_ui_tokens(t);
    let tint = state.effective_color_hex();
    let badge = netcatty_terminal::distro_avatar::HostAvatarOverride {
        custom_icon: (state.source_manual && state.use_custom_type)
            .then(|| state.icon_id.icon_name()),
        custom_color_hex: (state.color_manual || state.use_custom_type).then_some(tint),
    };
    let selected_brand = netcatty_domain::host_tree::normalize_distro_id(Some(manual_brand));
    let brand_label = |brand: &str| {
        m.lookup(&format!("hostDetails.distro.option.{brand}"))
            .unwrap_or(brand)
            .to_owned()
    };
    let icon_label = |id: HostIconId| {
        m.lookup(&format!("hostDetails.icon.option.{}", id.id()))
            .unwrap_or(id.label())
            .to_owned()
    };
    let color_label = |id: &str| {
        m.lookup(&format!("hostDetails.icon.color.{id}"))
            .unwrap_or(id)
            .to_owned()
    };
    let mode = |source: bool, manual: bool| {
        let ids = if source {
            ["host-icon-source-auto", "host-icon-source-manual"]
        } else {
            ["host-icon-color-auto", "host-icon-color-manual"]
        };
        let keys = if source {
            [
                "hostDetails.distro.mode.auto",
                "hostDetails.distro.mode.manual",
            ]
        } else {
            ["hostDetails.icon.colorAuto", "hostDetails.icon.colorManual"]
        };
        let options = [false, true]
            .into_iter()
            .enumerate()
            .map(|(i, on)| Choice {
                id: ids[i].into(),
                text: m.text(keys[i]).into(),
                badge: None,
                action: if source {
                    HostIconPickerAction::SetSourceManual(on)
                } else {
                    HostIconPickerAction::SetColorManual(on)
                },
                selected: on == manual,
            })
            .collect();
        select(
            if source {
                "host-icon-source"
            } else {
                "host-icon-color-mode"
            },
            m.text(keys[manual as usize]).into(),
            None,
            options,
            None,
            choose.clone(),
            m,
            *t,
        )
    };
    let selected_icon = if state.use_custom_type {
        Badge::Type(state.icon_id, tint)
    } else {
        Badge::Brand(selected_brand)
    };
    let selected_label = if state.use_custom_type {
        icon_label(state.icon_id)
    } else if !selected_brand.is_empty() {
        brand_label(selected_brand)
    } else {
        m.text("hostDetails.distro.unknown").into()
    };
    let source = field(
        m.text("hostDetails.icon.source"),
        mode(true, state.source_manual),
        t.muted_foreground,
    );
    let manual = if hide_auto || state.source_manual {
        let options = if state.dropdown_tab_type {
            HostIconId::ALL
                .iter()
                .copied()
                .map(|id| Choice {
                    id: format!("host-icon-type-{}", id.id()),
                    text: icon_label(id),
                    badge: Some(Badge::Type(
                        id,
                        if state.color_manual {
                            tint
                        } else {
                            host_icon_color_hex(id.default_color_id())
                        },
                    )),
                    action: HostIconPickerAction::SelectType(id),
                    selected: state.use_custom_type && state.icon_id == id,
                })
                .collect()
        } else {
            LINUX_DISTRO_OPTIONS
                .iter()
                .copied()
                .chain(["macos", "freebsd", "windows"])
                .chain(NETWORK_DEVICE_OPTIONS.iter().copied())
                .map(|id| Choice {
                    id: format!("host-icon-brand-{id}"),
                    text: brand_label(id),
                    badge: Some(Badge::Brand(id)),
                    action: HostIconPickerAction::SelectBrand(id.into()),
                    selected: !state.use_custom_type && selected_brand == id,
                })
                .collect()
        };
        field(
            m.text("hostDetails.icon.manualLabel"),
            select(
                "host-icon-manual-trigger",
                selected_label.clone(),
                Some(selected_icon),
                options,
                Some(state.dropdown_tab_type),
                choose.clone(),
                m,
                *t,
            ),
            t.muted_foreground,
        )
    } else {
        field(
            m.text("hostDetails.distro.detectedLabel"),
            display(
                if distro.is_empty() {
                    m.text("hostDetails.distro.unknown").into()
                } else {
                    brand_label(distro)
                },
                None,
                t,
            ),
            t.muted_foreground,
        )
    };
    let color_mode = field(
        m.text("hostDetails.icon.colorLabel"),
        mode(false, state.color_manual),
        t.muted_foreground,
    );
    let color_choice = if state.color_manual {
        let custom = !state.custom_hex.is_empty();
        let mut options: Vec<_> = HOST_ICON_COLORS
            .iter()
            .map(|c| Choice {
                id: format!("host-icon-color-{}", c.id),
                text: color_label(c.id),
                badge: Some(Badge::Color(c.hex)),
                action: HostIconPickerAction::SelectPresetColor(c.id),
                selected: !custom && state.color_id == c.id,
            })
            .collect();
        options.push(Choice {
            id: "host-icon-color-custom-hex".into(),
            text: color_label("custom"),
            badge: None,
            action: HostIconPickerAction::ApplyCustomHex(if custom {
                state.custom_hex.clone()
            } else {
                format!("#{:06X}", host_icon_color_hex(state.color_id))
            }),
            selected: custom,
        });
        field(
            m.text("hostDetails.icon.colorChoice"),
            select(
                "host-icon-color-choice",
                color_label(if custom { "custom" } else { state.color_id }),
                Some(Badge::Color(tint)),
                options,
                None,
                choose.clone(),
                m,
                *t,
            ),
            t.muted_foreground,
        )
    } else {
        field(
            m.text("hostDetails.icon.autoColorLabel"),
            display(
                selected_label,
                Some(Badge::Color(if state.use_custom_type {
                    tint
                } else {
                    lookup_distro(selected_brand)
                        .map_or(host_icon_color_hex("blue"), |spec| spec.bg_hex)
                })),
                t,
            ),
            t.muted_foreground,
        )
    };
    let colors = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.))
        .pt(px(12.))
        .border_t_1()
        .border_color(t.border.alpha(0.6))
        .child(FieldRow {
            first: Some(color_mode.into_any_element()),
            second: color_choice.into_any_element(),
        })
        .when(state.color_manual && !state.custom_hex.is_empty(), |row| {
            row.child(HostHexField {
                color: state.custom_hex.clone(),
                ui,
                choose: Rc::new(move |hex, w, cx| {
                    choose(HostIconPickerAction::ApplyCustomHex(hex), w, cx)
                }),
            })
        });
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(
            div()
                .w_full()
                .py(px(20.))
                .rounded(px(12.))
                .bg(t.secondary.alpha(0.2))
                .border_1()
                .border_color(t.border.alpha(0.6))
                .flex()
                .items_center()
                .justify_center()
                .child(render_host_distro_badge_with_override(
                    Some(distro),
                    None,
                    Some(badge),
                    AvatarSize::Lg,
                )),
        )
        .child(FieldRow {
            first: (!hide_auto).then(|| source.into_any_element()),
            second: manual.into_any_element(),
        })
        .child(colors)
}
