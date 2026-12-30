//! Drag intent and drop indicators from components/vault/vaultReorderDrag.ts.
use super::{VaultAction, VaultListItem};
use crate::theme::NetcattyTokens;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DropTarget {
    Root,
    Item(VaultListItem),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropIntent {
    Before,
    Inside,
    After,
}

#[derive(Clone, Debug)]
pub struct DropRequest {
    pub selection: Option<HostSelection>,
    pub source: VaultListItem,
    pub target: DropTarget,
    pub intent: DropIntent,
}

/// Shared by all visible cards. GPUI retains the original payload until mouse-up.
pub(crate) type HostSelection = std::sync::Arc<std::collections::HashSet<String>>;

#[derive(Clone)]
struct HostDrag {
    selection: Option<HostSelection>,
    offset: Point<Pixels>,
    item: VaultListItem,
    label: String,
    tokens: NetcattyTokens,
}
impl Render for HostDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(ids) = self.selection.as_ref().filter(|ids| ids.len() > 1) {
            let count = ids.len().to_string();
            let label = crate::chrome::i18n::Messages::current(cx)
                .format("vault.hosts.dragSelectionCount", &[("count", &count)]);
            // GPUI positions the drag view at the original row's top left.
            // Centre the badge on the pointer regardless of where the user grabbed it.
            return div()
                .relative().left(self.offset.x).top(self.offset.y)
                .size(px(0.)).flex().items_center().justify_center()
                .child(div()
                    .debug_selector(move || format!("vault-host-drag-badge-{count}"))
                    .flex_shrink_0().whitespace_nowrap()
                    .px(px(8.)).py(px(2.)).rounded_full()
                    .text_size(px(12.)).line_height(px(16.))
                    .bg(rgb(0x111827)).text_color(rgb(0xffffff)).child(label))
                .into_any_element();
        }
        div()
            .px(px(10.))
            .py(px(5.))
            .rounded_md()
            .bg(self.tokens.popover)
            .border_1()
            .border_color(self.tokens.border)
            .text_sm()
            .text_color(self.tokens.foreground)
            .child(self.label.clone()).into_any_element()
    }
}

#[derive(Clone, Default)]
struct Hover {
    dragged: Option<VaultListItem>,
    selection: Option<HostSelection>,
    zone: Option<(DropTarget, DropIntent)>,
    // The physical row and highlighted parent differ for group-on-host drops.
    sidebar_inside: Option<DropTarget>,
    // Independent of the highlighted zone: crossing the dragged card or a
    // folder does not invalidate the last host preview for this drag.
    last_preview: Option<(DropTarget, DropIntent)>,
}
impl Global for Hover {}

#[derive(Default)]
struct CardHit {
    bounds: std::cell::Cell<Option<Bounds<Pixels>>>,
    candidate: std::cell::Cell<Option<DropRequest>>,
}

fn single_host_pair(source: &HostDrag, target: &DropTarget) -> bool {
    matches!((&source.item, target),
        (VaultListItem::Host(from), DropTarget::Item(VaultListItem::Host(to))) if from != to)
        && source.selection.as_ref().is_none_or(|ids| ids.len() == 1)
}

fn target_key(target: &DropTarget) -> String {
    match target {
        DropTarget::Root => "root".into(),
        DropTarget::Item(VaultListItem::Host(id)) => format!("host-{id}"),
        DropTarget::Item(VaultListItem::Group(path)) => format!("group-{path}"),
    }
}

// Convert between physical drop edges and logical order in either direction.
fn mirror_edge(intent: DropIntent, reverse: bool) -> DropIntent {
    match (intent, reverse) {
        (DropIntent::Before, true) => DropIntent::After,
        (DropIntent::After, true) => DropIntent::Before,
        _ => intent,
    }
}

fn intent(
    source: &VaultListItem,
    target: &DropTarget,
    grid: bool,
    sidebar: bool,
    bounds: Bounds<Pixels>,
    pos: Point<Pixels>,
) -> DropIntent {
    use DropIntent::*;
    let (offset, length): (f32, f32) = if grid {
        ((pos.x - bounds.origin.x).into(), bounds.size.width.into())
    } else {
        ((pos.y - bounds.origin.y).into(), bounds.size.height.into())
    };
    match (source, target) {
        (_, DropTarget::Root)
        | (VaultListItem::Host(_), DropTarget::Item(VaultListItem::Group(_))) => Inside,
        (VaultListItem::Group(_), DropTarget::Item(VaultListItem::Host(_))) if sidebar => Inside,
        (VaultListItem::Group(_), DropTarget::Item(VaultListItem::Group(_))) => {
            let edge = if grid {
                (length * 0.22).clamp(18., 36.)
            } else if sidebar {
                // TerminalHostTreeSidebar.getHostTreeDropZone has narrower
                // edges than the vault list, even on a standard 28px row.
                (length * 0.28).clamp(6., 12.)
            } else {
                (length * 0.28).clamp(8., 14.)
            };
            if offset <= edge {
                Before
            } else if offset >= length - edge {
                After
            } else {
                Inside
            }
        }
        _ => {
            if offset < length / 2. {
                Before
            } else {
                After
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowKind<'a> {
    Card,
    Sidebar,
    SidebarHost { group: Option<&'a str>, active: bool },
    Other,
}

pub(super) fn row<V: 'static>(
    element: Stateful<Div>,
    target: DropTarget,
    source_label: Option<String>,
    selection: Option<HostSelection>,
    grid: bool,
    tokens: &NetcattyTokens,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &Context<V>,
) -> Stateful<Div> {
    drag_row(
        element,
        target,
        source_label,
        selection,
        grid,
        RowKind::Other,
        true,
        tokens,
        on_action,
        cx,
    )
}

pub(super) fn card<V: 'static>(
    element: Stateful<Div>,
    target: DropTarget,
    source_label: Option<String>,
    selection: Option<HostSelection>,
    grid: bool,
    tokens: &NetcattyTokens,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &Context<V>,
) -> Stateful<Div> {
    drag_row(
        element,
        target,
        source_label,
        selection,
        grid,
        RowKind::Card,
        true,
        tokens,
        on_action,
        cx,
    )
}

pub(crate) fn sidebar_row<V: 'static>(
    element: Stateful<Div>,
    target: DropTarget,
    label: Option<String>,
    can_reorder: bool,
    tokens: &NetcattyTokens,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &Context<V>,
) -> Stateful<Div> {
    drag_row(
        element,
        target,
        label,
        None,
        false,
        RowKind::Sidebar,
        can_reorder,
        tokens,
        on_action,
        cx,
    )
}

pub(crate) fn sidebar_host_row<V: 'static>(
    group: Option<&str>,
    active: bool,
    element: Stateful<Div>,
    target: DropTarget,
    label: Option<String>,
    can_reorder: bool,
    tokens: &NetcattyTokens,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &Context<V>,
) -> Stateful<Div> {
    drag_row(
        element,
        target,
        label,
        None,
        false,
        RowKind::SidebarHost { group, active },
        can_reorder,
        tokens,
        on_action,
        cx,
    )
}

fn drag_row<V: 'static>(
    element: Stateful<Div>,
    target: DropTarget,
    source_label: Option<String>,
    selection: Option<HostSelection>,
    grid: bool,
    kind: RowKind<'_>,
    can_reorder: bool,
    tokens: &NetcattyTokens,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &Context<V>,
) -> Stateful<Div> {
    let sidebar = matches!(kind, RowKind::Sidebar | RowKind::SidebarHost { .. });
    let sidebar_parent = match kind {
        RowKind::SidebarHost { group, .. } => Some(
            group.filter(|path| !path.is_empty())
                .map(|path| DropTarget::Item(VaultListItem::Group(path.to_owned())))
                .unwrap_or(DropTarget::Root),
        ),
        _ => None,
    };
    let reverse = grid && netcatty_ui::i18n::Messages::current(cx).is_rtl();
    let drag = match (&target, source_label) {
        (DropTarget::Item(item), Some(label)) => Some(HostDrag {
            item: item.clone(),
            selection,
            offset: Point::default(),
            label,
            tokens: tokens.clone(),
        }),
        _ => None,
    };
    // The terminal tree also resolves the final physical edge on mouse-up.
    // The last drag-move can describe a different row entirely.
    let card_hit = (kind == RowKind::Card || sidebar)
        .then(|| std::rc::Rc::new(CardHit::default()));
    let grid_host = grid && card_hit.is_some() && matches!(target, DropTarget::Item(VaultListItem::Host(_)));
    let capture = card_hit.clone().filter(|_| grid_host);
    let hit = target.clone();
    let paint = target.clone();
    let accent = tokens.primary;
    let background = tokens.background;
    let inside_fill = if sidebar {
        tokens.host_tree_row_drop
    } else if tokens.resolved_mode == crate::theme::ResolvedThemeMode::Dark {
        rgba(0xffffff1a).into()
    } else {
        rgb(0xe7ebf0).into()
    };
    let active = cx.has_active_drag();
    let hover = cx.try_global::<Hover>().cloned().unwrap_or_default();
    let multi_drag = hover.selection.as_ref().is_some_and(|ids| ids.len() > 1);
    let dragging_self = active
        && (matches!(&paint, DropTarget::Item(VaultListItem::Host(id))
            if hover.selection.as_ref().is_some_and(|ids| ids.contains(id)))
            || matches!(
                (&paint, hover.dragged.as_ref()),
                (DropTarget::Item(item), Some(dragged)) if item == dragged
            ));
    let drop_intent = active
        .then(|| {
            hover
                .zone
                .as_ref()
                .filter(|(zone_target, _)| zone_target == &paint)
                .map(|(_, intent)| *intent)
        })
        .flatten()
        .filter(|_| can_reorder && !dragging_self)
        .filter(|_| !(multi_drag && matches!(&paint, DropTarget::Item(VaultListItem::Host(_)))))
        .filter(|_| !(grid_host && matches!(hover.dragged, Some(VaultListItem::Host(_)))));
    let drop_intent = if sidebar && active && can_reorder && hover.sidebar_inside.is_some() {
        let current = sidebar_parent.as_ref().unwrap_or(&paint);
        // Active host styling wins over a drop tint, as in isRowDragOver.
        (!dragging_self && !matches!(kind, RowKind::SidebarHost { active: true, .. })
            && hover.sidebar_inside.as_ref() == Some(current))
            .then_some(DropIntent::Inside)
    } else {
        drop_intent
    };
    let highlight = sidebar && drop_intent == Some(DropIntent::Inside);
    let indicator_key = target_key(&paint);
    element
        .relative()
        .when(dragging_self, |row| row.opacity(0.45))
        .when(highlight, |row| row.bg(inside_fill))
        .when_some(drop_intent, |row, intent| {
            let selector = match intent {
                DropIntent::Before => format!("vault-drop-indicator-before-{indicator_key}"),
                DropIntent::After => format!("vault-drop-indicator-after-{indicator_key}"),
                DropIntent::Inside => format!("vault-drop-indicator-inside-{indicator_key}"),
            };
            row.child(drop_indicator(
                mirror_edge(intent, reverse),
                grid,
                sidebar,
                accent,
                background,
                inside_fill,
                selector,
            ))
        })
        .when_some(drag, |row, drag| {
            row.on_drag(drag, |source, offset, _, cx| {
                cx.set_global(Hover {
                    dragged: Some(source.item.clone()),
                    selection: source.selection.clone(),
                    ..Hover::default()
                });
                cx.new(|_| HostDrag {
                    offset,
                    ..source.clone()
                })
            })
        })
        .on_drag_move::<HostDrag>(move |event, window, cx| {
            if !can_reorder {
                return;
            }
            if !event.bounds.contains(&event.event.position) {
                // Moving into a gap has no new row to replace the old indicator.
                if cx.try_global::<Hover>().and_then(|h| h.zone.as_ref())
                    .is_some_and(|(target, _)| target == &hit)
                {
                    let hover = cx.global_mut::<Hover>();
                    hover.zone = None;
                    hover.sidebar_inside = None;
                    window.refresh();
                }
                return;
            }
            {
                let zone = intent(
                    &event.drag(cx).item,
                    &hit,
                    grid,
                    sidebar,
                    event.bounds,
                    event.event.position,
                );
                // Capture sees even clipped and occluded cards. Commit only in
                // the hovered card's bubble handler, after GPUI hit testing.
                let source = event.drag(cx);
                if let Some(hitbox) = &capture {
                    hitbox
                        .candidate
                        .set(single_host_pair(source, &hit).then(|| DropRequest {
                            source: source.item.clone(),
                            selection: source.selection.clone(),
                            target: hit.clone(),
                            intent: mirror_edge(zone, reverse),
                        }));
                }
                let current = cx.try_global::<Hover>().cloned().unwrap_or_default();
                let next = Some((hit.clone(), mirror_edge(zone, reverse)));
                if current.zone.as_ref() != next.as_ref() {
                    cx.set_global(Hover {
                        dragged: current
                            .dragged
                            .or_else(|| Some(event.drag(cx).item.clone())),
                        selection: event.drag(cx).selection.clone(),
                        sidebar_inside: (sidebar && zone == DropIntent::Inside)
                            .then(|| sidebar_parent.as_ref().unwrap_or(&hit).clone()),
                        zone: next,
                        last_preview: current.last_preview,
                    });
                    window.refresh();
                }
            }
        })
        .when_some(card_hit.clone(), |row, hitbox| {
            row.child(
                canvas(
                    move |bounds, _, _| hitbox.bounds.set(Some(bounds)),
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
        })
        .when_some(card_hit.clone().filter(|_| grid_host), |row, hitbox| {
            let preview = on_action.clone();
            row.on_mouse_move(cx.listener(move |view, _, window, cx| {
                let Some(request) = hitbox.candidate.take() else {
                    return;
                };
                if !cx.has_active_drag() {
                    return;
                }
                let key = (request.target.clone(), request.intent);
                let mut hover = cx.try_global::<Hover>().cloned().unwrap_or_default();
                if hover.last_preview.as_ref() != Some(&key) {
                    hover.last_preview = Some(key);
                    cx.set_global(hover);
                    preview(view, VaultAction::DropHostList(request), window, cx);
                }
            }))
        })
        .drag_over::<HostDrag>(move |style, _, _, _| {
            if highlight { style.bg(inside_fill) } else { style }
        })
        .on_drop(cx.listener(move |view, source: &HostDrag, window, cx| {
            if !can_reorder {
                return;
            }
            let hover = cx.try_global::<Hover>();
            let zone = hover
                .and_then(|h| h.zone.as_ref())
                .filter(|(t, _)| t == &target)
                .map(|(_, i)| *i);
            // Mouse-up can land on another card or cross the boundary between
            // nesting and sorting a group without an intervening mouse move.
            let intent = if let Some(hitbox) = &card_hit {
                hitbox
                    .bounds
                    .get()
                    .map(|bounds| {
                        mirror_edge(
                            intent(&source.item, &target, grid, sidebar, bounds, window.mouse_position()),
                            reverse,
                        )
                    })
                    .or(zone)
                    .filter(|edge| {
                        !grid_host
                            || (single_host_pair(source, &target)
                                && !hover
                                    .and_then(|h| h.last_preview.as_ref())
                                    .is_some_and(|(item, last)| item == &target && last == edge))
                    })
            } else {
                zone
            };
            cx.set_global(Hover::default());
            cx.stop_propagation();
            if let Some(intent) = intent {
                on_action(
                    view,
                    VaultAction::DropHostList(DropRequest {
                        source: source.item.clone(),
                        selection: source.selection.clone(),
                        target: target.clone(),
                        intent,
                    }),
                    window,
                    cx,
                );
            }
        }))
}

fn drop_indicator(
    intent: DropIntent,
    grid: bool,
    sidebar: bool,
    accent: Hsla,
    background: Hsla,
    inside_fill: Hsla,
    selector: String,
) -> AnyElement {
    if intent == DropIntent::Inside {
        let mark = div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .absolute()
            .inset_0()
            .when(!sidebar, |el| el.bg(inside_fill));
        return mark
            .when(!sidebar, |el| el.rounded(px(if grid { 12. } else { 6. })))
            .into_any_element();
    }
    let before = intent == DropIntent::Before;
    let mut line = div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector)
        .absolute()
        .bg(accent)
        .rounded_full()
        .shadow(vec![
            BoxShadow::new(px(0.), px(0.), background).spread_radius(px(1.)),
            BoxShadow::new(px(0.), px(0.), accent.alpha(0.36)).blur_radius(px(12.)),
        ]);
    // Grid reorders on the horizontal axis (vertical bars). Lists use a 2px rule.
    line = if grid {
        let line = line.top(px(8.)).bottom(px(8.)).w(px(2.));
        if before { line.left(px(-1.)) } else { line.right(px(-1.)) }
    } else {
        let line = line.left(px(8.)).right(px(8.)).h(px(2.));
        if before { line.top(px(-1.)) } else { line.bottom(px(-1.)) }
    };
    line.into_any_element()
}

impl HostDrag {
    fn saved_host_id(&self) -> Option<&str> {
        let VaultListItem::Host(id) = &self.item else { return None };
        let id = id.trim();
        (!id.is_empty()).then_some(id)
    }
}

fn append_saved_host(
    append: impl Fn(String, &mut Window, &mut App) + 'static,
) -> impl Fn(&HostDrag, &mut Window, &mut App) + 'static {
    move |source, window, cx| {
        cx.set_global(Hover::default());
        if let Some(id) = source.saved_host_id() {
            cx.stop_propagation();
            append(id.to_owned(), window, cx);
        }
    }
}

/// A tab accepts a saved host without changing the vault order. Keep the
/// regular TopTabDrag handler on the same element for tab reordering.
pub(crate) fn workspace_tab_target(
    tab: Stateful<Div>,
    ring: Hsla,
    append: impl Fn(String, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    tab.drag_over::<HostDrag>(move |style, source, _, _| {
        if source.saved_host_id().is_some() {
            style.shadow(vec![BoxShadow {
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(1.),
                color: ring,
                inset: true,
            }])
        } else {
            style
        }
    })
    .on_drop(append_saved_host(append))
}

/// Dragging a saved host onto a workspace copies the target into the session
/// list. A filtered tree can initiate this even when vault reordering is off.
pub(crate) fn focus_sidebar_target(
    sidebar: Div,
    fill: Hsla,
    append: impl Fn(String, &mut Window, &mut App) + 'static,
) -> AnyElement {
    sidebar
        .debug_selector(|| "workspace-focus-host-drop".into())
        .drag_over::<HostDrag>(move |style, source, _, _| {
            if source.saved_host_id().is_some() {
                style.bg(fill)
            } else {
                style
            }
        })
        .on_drop(append_saved_host(append))
        .into_any_element()
}

#[cfg(all(test, feature="ui-tests"))]
#[path="focus_sidebar_drop_tests.rs"]
mod focus_sidebar_drop_tests;


#[cfg(all(test, feature = "ui-tests"))]
mod sidebar_tests;
