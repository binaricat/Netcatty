//! Shared right-click menu for customizable icon rows.
use gpui_kit::{assets::IconName, *};
use netcatty_ui::prelude::NcContextMenuEntry;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Placement {
    Show,
    Collapse,
    Hide,
}
impl Placement {
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Show => "show",
            Self::Collapse => "collapse",
            Self::Hide => "hide",
        }
    }
}
#[derive(Debug, Clone, Copy)]
pub enum Change<Id = &'static str> {
    Set(Id, Placement),
    Move(Id, bool),
    Reset,
}

// Stable identifier, localized label, icon, placement and whether hiding is forbidden.
pub(crate) type Item<Id> = (Id, SharedString, IconName, Placement, bool);

pub(crate) fn entries<V: 'static, Id: Clone + std::fmt::Display + 'static>(
    items: &[Item<Id>],
    selected: Option<usize>,
    select: impl Fn(Option<usize>, &mut Window, &mut App) + Clone + 'static,
    close: impl Fn(&mut V, &mut Window, &mut Context<V>) + Clone + 'static,
    f: impl Fn(&mut V, Change<Id>, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> Vec<NcContextMenuEntry> {
    let m = crate::chrome::i18n::Messages::current(cx);
    let mut entries = vec![
        NcContextMenuEntry::label(m.text("toolbar.layout.customize")),
        NcContextMenuEntry::Separator,
    ];
    for (n, (id, label, icon, placement, locked)) in items.iter().cloned().enumerate() {
        let mut sub = Vec::new();
        for (p, k) in [
            (Placement::Show, "toolbar.layout.show"),
            (Placement::Collapse, "toolbar.layout.collapse"),
            (Placement::Hide, "toolbar.layout.hide"),
        ] {
            let update = f.clone();
            let id = id.clone();
            let close = close.clone();
            sub.push(
                NcContextMenuEntry::radio(
                    format!("toolbar-{id}-{}", p.id()),
                    m.text(k),
                    placement == p,
                )
                .disabled(locked && p == Placement::Hide)
                .on_click(cx.listener(move |v, _, w, cx| {
                    close(v, w, cx);
                    update(v, Change::Set(id.clone(), p), w, cx)
                })),
            );
        }
        sub.push(NcContextMenuEntry::Separator);
        for (later, k, disabled) in [
            (false, "toolbar.layout.moveEarlier", n == 0),
            (true, "toolbar.layout.moveLater", n + 1 == items.len()),
        ] {
            let update = f.clone();
            let id = id.clone();
            sub.push(
                NcContextMenuEntry::item(
                    format!("toolbar-{id}-{}", if later { "later" } else { "earlier" }),
                    m.text(k),
                )
                .with_icon(if later {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronUp
                })
                .disabled(disabled)
                .on_click(
                    cx.listener(move |v, _, w, cx| {
                        update(v, Change::Move(id.clone(), later), w, cx)
                    }),
                ),
            );
        }
        let exit = select.clone();
        let enter = select.clone();
        let click = select.clone();
        entries.push(
            NcContextMenuEntry::submenu(
                format!("toolbar-custom-{id}"),
                label,
                selected == Some(n),
                sub,
            )
            .with_icon(icon)
            .submenu_hint(
                match placement {
                    Placement::Show => IconName::Eye,
                    Placement::Collapse => IconName::List,
                    Placement::Hide => IconName::EyeOff,
                },
                m.text(match placement {
                    Placement::Show => "toolbar.layout.show",
                    Placement::Collapse => "toolbar.layout.collapse",
                    Placement::Hide => "toolbar.layout.hide",
                }),
            )
            .on_submenu_exit(move |w, cx| exit(None, w, cx))
            .on_submenu_enter(move |w, cx| enter(Some(n), w, cx))
            .on_click(move |_, w, cx| click(Some(n), w, cx)),
        );
    }
    entries.push(NcContextMenuEntry::Separator);
    entries.push(
        NcContextMenuEntry::item("toolbar-custom-reset", m.text("toolbar.layout.reset")).on_click(
            cx.listener(move |v, _, w, cx| {
                close(v, w, cx);
                f(v, Change::Reset, w, cx)
            }),
        ),
    );
    entries
}

/// Include the right-opening submenu when fitting the menu to the viewport.
pub(crate) fn popup(pos: Point<Pixels>, menu: netcatty_ui::prelude::NcContextMenu) -> AnyElement {
    deferred(
        anchored()
            .position(pos)
            .snap_to_window_with_margin(px(8.))
            .child(div().pr(px(172.)).pb(px(104.)).child(menu.min_w(248.))),
    )
    .with_priority(netcatty_ui::overlay::Z_CONTEXT_MENU)
    .into_any_element()
}
