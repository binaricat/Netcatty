//! TerminalToolbar.tsx and ToolbarCustomizeContextMenu. A placement selection
//! commits and closes, whereas reorder actions leave the submenu open.
use super::context_menus::{context_menu_separator, pointer_menu_panel};
use super::*;
use gpui_kit::{MouseButton, ScrollHandle};
use netcatty_ui::{i18n::Messages, overlay::MenuFocus};
use std::rc::Rc;
use TerminalChromeAction as Action;
use TerminalToolbarItem as Item;

fn item_label(item: Item, logging: bool, m: Messages) -> &'static str {
    m.text(match item {
        Item::Highlight => "terminal.toolbar.hostHighlight.title",
        Item::Sftp => "terminal.toolbar.openSftp",
        Item::Browser => "terminal.browser.open",
        Item::YmodemSend => "terminal.toolbar.sendYmodem",
        Item::YmodemReceive => "terminal.toolbar.receiveYmodem",
        Item::Compose => "terminal.toolbar.composeBar",
        Item::Search => "terminal.toolbar.searchTerminal",
        Item::SessionLog if logging => "terminal.toolbar.stopSessionLog",
        Item::SessionLog => "terminal.toolbar.startSessionLog",
        Item::OpenSessionLog => "terminal.toolbar.sessionLog.menu",
        Item::Scripts => "terminal.toolbar.scripts",
        Item::History => "terminal.toolbar.history",
        Item::ConfigureOsc7 => "terminal.toolbar.configureOsc7",
        Item::Theme => "terminal.toolbar.terminalSettings",
        Item::Recording => "scripts.recording.start",
        Item::Encoding => "terminal.toolbar.encoding",
        _ => return toolbar_item_label(item),
    })
}

fn placement(name: &str, m: Messages) -> (IconName, &'static str) {
    match name {
        "show" => (IconName::Eye, m.text("toolbar.layout.show")),
        "collapse" => (IconName::List, m.text("toolbar.layout.collapse")),
        _ => (IconName::EyeOff, m.text("toolbar.layout.hide")),
    }
}

fn row(id: String, label: &'static str, colors: &TerminalChromeColors) -> gpui_kit::Stateful<Div> {
    let bg = colors.accent;
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .role(gpui_kit::Role::MenuItem)
        .aria_label(label)
        .flex()
        .items_center()
        .flex_shrink_0()
        .h(px(32.))
        .gap(px(8.))
        .px(px(8.))
        .rounded(px(5.))
        .text_size(px(14.))
        .text_color(colors.surface_fg)
        .cursor_pointer()
        .hover(move |s| s.bg(bg).text_color(white()))
}

#[allow(clippy::too_many_arguments)]
pub fn render_topbar_context_menu<F>(
    protocol: &str,
    host_id: Option<&str>,
    pos: Point<Pixels>,
    window: &Window,
    toolbar: &TerminalToolbarLayout,
    logging: bool,
    selected: Option<&(Item, MenuFocus)>,
    colors: &TerminalChromeColors,
    focus: &MenuFocus,
    scroll: ScrollHandle,
    dispatch: F,
    cx: &mut App,
) -> AnyElement
where
    F: Fn(Action, &mut Window, &mut App) + Clone + 'static,
{
    let m = Messages::current(cx);
    let available: Vec<Item> = toolbar
        .order
        .iter()
        .copied()
        .filter(|&i| i != Item::SidePanel && toolbar_item_available_for_host(i, protocol, host_id))
        .collect();
    let viewport = window.viewport_size();
    let width = px(294.).min(viewport.width);
    let height =
        px(92. + 32. * available.len() as f32).min((viewport.height - px(48.)).max(px(32.)));
    let left = if pos.x + width + px(14.) > viewport.width {
        (pos.x - width - px(2.)).max(px(0.))
    } else {
        pos.x + px(2.)
    };
    let top = pos.y.min(viewport.height - height - px(12.)).max(px(0.));
    let mut keys = focus.rows();
    let mut menu = pointer_menu_panel(0., colors)
        .absolute()
        .left(left)
        .top(top)
        .w(width)
        .max_h(height)
        .child(
            div()
                .h(px(32.))
                .px(px(8.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colors.surface_fg)
                .child(
                    Icon::new(IconName::PanelTop)
                        .size(px(14.))
                        .text_color(colors.muted_fg),
                )
                .child(m.text("toolbar.layout.customize")),
        )
        .child(context_menu_separator(colors));
    for &item in &available {
        let label = item_label(item, logging, m);
        let (icon, hint) = placement(toolbar.placement(item), m);
        let active = selected.is_some_and(|(i, _)| *i == item);
        let open = dispatch.clone();
        let enter = dispatch.clone();
        let key = dispatch.clone();
        let trigger = row(format!("terminal-toolbar-custom-{item:?}"), label, colors)
            .aria_expanded(active)
            .when(active, |r| r.bg(colors.accent).text_color(white()))
            .on_hover(move |inside, w, cx| {
                if *inside && !active {
                    enter(Action::ToolbarSubmenu(Some(item)), w, cx)
                }
            })
            .on_key_down(move |event, w, cx| {
                if event.keystroke.key == "right" {
                    cx.stop_propagation();
                    key(Action::ToolbarSubmenu(Some(item)), w, cx)
                }
            })
            .child(Icon::new(toolbar_item_icon(item)).size(px(14.)).text_color(
                if item == Item::Recording {
                    rgb(0xef4444).into()
                } else {
                    colors.muted_fg
                },
            ))
            .child(div().min_w_0().flex_1().truncate().child(label))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_color(colors.muted_fg)
                    .text_size(px(10.))
                    .child(Icon::new(icon).size(px(12.)))
                    .child(hint),
            )
            .child(Icon::new(IconName::ChevronRight).size(px(14.)));
        menu = menu.child(keys.item(
            trigger,
            label,
            Rc::new(move |w, cx| open(Action::ToolbarSubmenu(Some(item)), w, cx)),
            colors.accent,
            cx,
        ));
    }
    let reset = dispatch.clone();
    let label = m.text("toolbar.layout.reset");
    let trigger = row("terminal-toolbar-reset".into(), label, colors).child(label);
    menu = menu.child(context_menu_separator(colors)).child(keys.item(
        trigger,
        label,
        Rc::new(move |w, cx| reset(Action::ResetToolbarLayout, w, cx)),
        colors.accent,
        cx,
    ));
    let dismiss = dispatch.clone();
    let indices = (2..available.len() + 2)
        .chain([available.len() + 3])
        .collect();
    let menu = keys.scrollable_panel(
        menu.id("terminal-customize-menu")
            .role(gpui_kit::Role::Menu),
        move |w, cx| dismiss(Action::CloseContextMenu, w, cx),
        scroll.clone(),
        indices,
    );
    let outside = dispatch.clone();
    let right = dispatch.clone();
    let mut surface = div()
        .relative()
        .w(viewport.width)
        .h(viewport.height)
        .occlude()
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            outside(Action::CloseContextMenu, w, cx)
        })
        .on_mouse_down(MouseButton::Right, move |_, w, cx| {
            cx.stop_propagation();
            right(Action::CloseContextMenu, w, cx)
        })
        .child(menu);
    if let Some((item, child)) = selected {
        if let Some(index) = available.iter().position(|i| i == item) {
            let x = if left + width + px(162.) <= viewport.width {
                left + width + px(2.)
            } else {
                (left - px(162.)).max(px(0.))
            };
            let y = (top + px(46. + 32. * index as f32) + scroll.offset().y)
                .min(viewport.height - px(if *item == Item::Highlight { 159. } else { 191. }))
                .max(px(0.));
            let panel = submenu(
                *item, &available, index, toolbar, child, colors, dispatch, cx,
            )
            .absolute()
            .left(x)
            .top(y);
            surface = surface.child(panel);
        }
    }
    deferred(
        gpui_kit::anchored()
            .position(gpui_kit::point(px(0.), px(0.)))
            .child(surface),
    )
    .with_priority(netcatty_ui::overlay::Z_TOAST + 1)
    .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn submenu<F>(
    item: Item,
    available: &[Item],
    index: usize,
    toolbar: &TerminalToolbarLayout,
    focus: &MenuFocus,
    colors: &TerminalChromeColors,
    dispatch: F,
    cx: &mut App,
) -> gpui_kit::Stateful<Div>
where
    F: Fn(Action, &mut Window, &mut App) + Clone + 'static,
{
    let mut keys = focus.rows();
    let m = Messages::current(cx);
    let mut panel = pointer_menu_panel(160., colors).w(px(160.)).occlude();
    for id in ["show", "collapse", "hide", "earlier", "later"] {
        if id == "collapse" && item == Item::Highlight {
            continue;
        }
        if id == "earlier" {
            panel = panel.child(context_menu_separator(colors));
        }
        let (icon, label, target) = match id {
            "earlier" => (
                IconName::ChevronUp,
                m.text("toolbar.layout.moveEarlier"),
                index
                    .checked_sub(1)
                    .map(|n| Action::SwapToolbarItems(item, available[n])),
            ),
            "later" => (
                IconName::ChevronDown,
                m.text("toolbar.layout.moveLater"),
                available
                    .get(index + 1)
                    .map(|&to| Action::SwapToolbarItems(item, to)),
            ),
            _ => {
                let (icon, label) = placement(id, m);
                (
                    icon,
                    label,
                    (!(id == "hide" && item == Item::Search))
                        .then_some(Action::SetToolbarPlacement(item, id)),
                )
            }
        };
        let back = dispatch.clone();
        let button = row(format!("terminal-toolbar-{item:?}-{id}"), label, colors)
            .when(!matches!(id, "earlier" | "later"), |r| {
                r.child(
                    div()
                        .w(px(14.))
                        .text_size(px(10.))
                        .when(toolbar.placement(item) == id, |v| v.child("●")),
                )
            })
            .child(Icon::new(icon).size(px(12.)))
            .child(div().flex_1().truncate().child(label))
            .on_key_down(move |e, w, cx| {
                if e.keystroke.key == "left" {
                    cx.stop_propagation();
                    back(Action::ToolbarSubmenu(None), w, cx)
                }
            });
        let button = if let Some(action) = target {
            let choose = dispatch.clone();
            keys.item(
                button,
                label,
                Rc::new(move |w, cx| choose(action.clone(), w, cx)),
                colors.accent,
                cx,
            )
            .into_any_element()
        } else {
            button
                .opacity(0.45)
                .cursor_default()
                .a11y_disabled(true)
                .into_any_element()
        };
        panel = panel.child(button);
    }
    keys.panel(
        panel
            .id("terminal-toolbar-placement")
            .role(gpui_kit::Role::Menu),
        move |w, cx| dispatch(Action::CloseContextMenu, w, cx),
    )
}
