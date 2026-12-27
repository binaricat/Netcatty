mod list;
mod toolbar;
use super::VaultDropdownAnchors;
use super::known_hosts::{VaultLiveInput, view_text_callback};
use crate::chrome::distro_avatar::{AvatarSize, render_host_distro_badge_with_override};
use crate::chrome::i18n::Messages;
use crate::model::{HostEntry, HostGroup, VaultSortMode as TargetSort};
use crate::ui_bridge::{ResizeLayoutGlobal, ResizeTarget, render_vertical_resize_handle};
use gpui_kit::{assets::IconName, component::Icon, prelude::FluentBuilder as _, *};
use netcatty_forms::NcInputSize;
use netcatty_ui::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TargetKind {
    Hosts,
    Groups,
    SingleHost,
}
#[derive(Debug, Clone)]
pub(crate) struct TargetPicker {
    pub(crate) id: String,
    pub(crate) kind: TargetKind,
    embedded: bool,
    path: String,
    search: String,
    tags: BTreeSet<String>,
    sort: TargetSort,
    menu: Option<bool>,
    tag_query: String,
    tag_query_revision: usize,
    anchors: VaultDropdownAnchors,
    active: std::cell::Cell<usize>,
    scroll: ListState,
    panel_focus: std::cell::OnceCell<FocusHandle>,
    list_focus: std::cell::OnceCell<FocusHandle>,
    toolbar_focus: [std::cell::OnceCell<FocusHandle>; 2],
}
impl TargetPicker {
    pub(crate) fn search_key(&self, revision: u64) -> String {
        format!("snippet-target-query-{}-{revision}", self.id)
    }

    pub(crate) fn release_inputs(&self, owner: WindowId, revision: u64, cx: &mut App) {
        use crate::ui_bridge::UiInputRegistry;
        UiInputRegistry::remove_inputs(owner, [self.search_key(revision)], cx);
        UiInputRegistry::remove_prefix(owner, &format!("snippet-target-tag-query-{revision}-"), cx);
    }

    pub(crate) fn has_open_menu(&self) -> bool {
        self.menu.is_some()
    }
    pub(crate) fn focus_inline(&self, w: &mut Window, cx: &mut App) {
        self.panel_focus.get_or_init(|| cx.focus_handle()).focus(w, cx);
    }
    pub(crate) fn is_inline(&self) -> bool {
        !self.embedded && self.kind != TargetKind::Groups
    }
}

#[derive(Debug, Clone)]
pub(crate) enum TargetAction {
    Open(String, TargetKind, bool),
    NewHost,
    Close,
    Path(String),
    Search(String),
    Hosts(Vec<String>),
    Group(String),
    Menu(bool),
    DismissMenu,
    FilterTags(String),
    ClearTags,
    Focus(usize, usize),
    Tag(String),
    Sort(TargetSort),
}
impl TargetPicker {
    pub(crate) fn new(id: String, kind: TargetKind, embedded: bool) -> Self {
        Self {
            id,
            kind,
            embedded,
            path: String::new(),
            search: String::new(),
            tags: Default::default(),
            sort: TargetSort::Az,
            menu: None,
            anchors: Default::default(),
            tag_query: String::new(),
            tag_query_revision: 0,
            active: Default::default(),
            panel_focus: Default::default(),
            list_focus: Default::default(),
            toolbar_focus: Default::default(),
            scroll: ListState::new(0, ListAlignment::Top, px(384.)),
        }
    }
    pub(crate) fn navigate(&mut self, action: TargetAction) {
        if matches!(
            &action,
            TargetAction::Search(_)
                | TargetAction::Sort(_)
                | TargetAction::Tag(_)
                | TargetAction::ClearTags
                | TargetAction::Path(_)
        ) {
            self.active.set(0);
            self.scroll.reset(0);
        }
        match action {
            TargetAction::Focus(index, row) => {
                self.active.set(index);
                if self.scroll.bounds_for_item(row).is_some() {
                    self.scroll.scroll_to_reveal_item(row);
                } else {
                    self.scroll.scroll_to(ListOffset {
                        item_ix: row,
                        offset_in_item: px(0.),
                    });
                }
            }
            TargetAction::Path(path) => {
                self.path = path;
                self.menu = None;
            }
            TargetAction::Search(query) => self.search = query,
            TargetAction::Menu(which) => {
                self.menu = (self.menu != Some(which)).then_some(which);
                self.tag_query.clear();
                self.tag_query_revision = self.tag_query_revision.wrapping_add(1);
            }
            TargetAction::DismissMenu => self.menu = None,
            TargetAction::FilterTags(query) => self.tag_query = query,
            TargetAction::ClearTags => self.tags.clear(),
            TargetAction::Sort(value) => {
                self.sort = value;
                self.menu = None;
            }
            TargetAction::Tag(tag) => {
                if !self.tags.remove(&tag) {
                    self.tags.insert(tag);
                }
            }
            _ => {}
        }
    }
}
pub(super) fn control<V: 'static, A: Clone + 'static>(
    ui: &UiTokens,
    id: String,
    label: String,
    icon: Option<IconName>,
    selected: bool,
    action: A,
    callback: impl Fn(&mut V, A, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> NcButton {
    let weak = cx.entity().downgrade();
    let mut btn = NcButton::new(SharedString::from(id), ui)
        .variant(if selected {
            NcButtonVariant::Secondary
        } else {
            NcButtonVariant::Ghost
        })
        .size(NcButtonSize::Compact)
        .label(label)
        .on_click(move |_, w, cx| {
            if let Some(v) = weak.upgrade() {
                v.update(cx, |v, cx| callback(v, action.clone(), w, cx));
            }
        });
    if let Some(icon) = icon {
        btn = btn.icon(icon);
    }
    btn
}

/// Host-owned dialogs can embed the same searchable, keyboard-navigable
/// picker without inheriting the aside panel or its completion action.
pub(crate) fn render_body<V: 'static>(
    p: &TargetPicker,
    revision: u64,
    selected_ids: &[String],
    selected_groups: &[String],
    custom_groups: &[String],
    groups: &[HostGroup],
    ungrouped: &[HostEntry],
    include: impl Fn(&HostEntry) -> bool,
    ui: &UiTokens,
    callback: impl Fn(&mut V, TargetAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let m = Messages::current(cx);
    let group_mode = p.kind == TargetKind::Groups;
    let rows: Vec<_> = ungrouped
        .iter()
        .map(|h| ("", h))
        .chain(
            groups
                .iter()
                .flat_map(|g| g.hosts.iter().map(move |h| (g.path.as_str(), h))),
        )
        .filter(|(_, h)| include(h))
        .collect();
    let mut paths = BTreeSet::new();
    for path in rows.iter().map(|(path, _)| *path)
        .chain(custom_groups.iter().map(String::as_str))
        .chain(selected_groups.iter().map(String::as_str)) {
        let mut cur = String::new();
        for part in path.split('/').filter(|part| !part.is_empty()) {
            if !cur.is_empty() {
                cur.push('/');
            }
            cur.push_str(part);
            paths.insert(cur.clone());
        }
    }
    let query_callback = view_text_callback(cx, callback.clone(), |s| TargetAction::Search(s));
    let search = VaultLiveInput::new(
        p.search_key(revision),
        p.search.clone(),
        m.text("common.searchPlaceholder"),
        ui,
    )
    .size(NcInputSize::Compact)
    .leading_icon(IconName::Search)
    .cleanable(true)
    .on_change(query_callback);
    let dismiss = callback.clone();
    let dismiss_action = if p.menu.is_some() { TargetAction::DismissMenu } else { TargetAction::Close };
    let mut body = div()
        .id("snippet-target-body")
        .on_action(cx.listener(move |view, _: &crate::shell::DismissOverlayAction, window, cx| {
            dismiss(view, dismiss_action.clone(), window, cx);
            cx.stop_propagation();
        }))
        .when(p.menu.is_some(), |el| {
            let esc_menu = callback.clone();
            el.on_key_down(cx.listener(move |view, ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key == "escape" {
                    esc_menu(view, TargetAction::DismissMenu, window, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
        })
        .debug_selector(|| "snippet-target-body".into())
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0();
    if group_mode {
        body = body.child(
            div()
                .px(px(16.))
                .py(px(12.))
                .border_b_1()
                .border_color(ui.border.alpha(0.6))
                .child(search),
        );
    } else {
        body = body.children(toolbar::render(
            p,
            revision,
            &rows,
            search,
            *ui,
            m,
            callback.clone(),
            cx,
        ));
    }
    let owner = cx.weak_entity();
    let select = callback.clone();
    let focus = p.list_focus.get_or_init(|| cx.focus_handle().tab_stop(true)).clone();
    let choices = list::render(
        p,
        selected_ids,
        selected_groups,
        paths,
        rows,
        *ui,
        m,
        focus,
        std::rc::Rc::new(move |action, w, cx| {
            let _ = owner.update(cx, |v, cx| select(v, action, w, cx));
        }),
    );
    body.child(choices)
}

pub(crate) fn render<V: 'static>(
    input_owner: WindowId,
    p: &TargetPicker,
    revision: u64,
    selected_ids: &[String],
    selected_groups: &[String],
    custom_groups: &[String],
    groups: &[HostGroup],
    ungrouped: &[HostEntry],
    ui: &UiTokens,
    callback: impl Fn(&mut V, TargetAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    render_with_snippet_width(input_owner, None, p, revision, selected_ids, selected_groups,
        custom_groups, groups, ungrouped, ui, callback, cx)
}

pub(crate) fn render_with_snippet_width<V: 'static>(
    input_owner: WindowId,
    snippet_width: Option<f32>,
    p: &TargetPicker,
    revision: u64,
    selected_ids: &[String],
    selected_groups: &[String],
    custom_groups: &[String],
    groups: &[HostGroup],
    ungrouped: &[HostEntry],
    ui: &UiTokens,
    callback: impl Fn(&mut V, TargetAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let m = Messages::current(cx);
    let group_mode = p.kind == TargetKind::Groups;
    let body = render_body(
        p, revision, selected_ids, selected_groups, custom_groups, groups, ungrouped,
        |h| h.protocol != crate::model::HostProtocol::Serial
            && (p.kind != TargetKind::SingleHost || h.protocol != crate::model::HostProtocol::Local),
        ui, callback.clone(), cx,
    );
    let button = |id: String, text: String, icon, checked, a, cx: &mut Context<V>| {
        control(ui, id, text, icon, checked, a, callback.clone(), cx)
    };
    let selected = if group_mode {
        selected_groups.len()
    } else {
        selected_ids.len()
    };
    let title = m.text(if p.kind == TargetKind::SingleHost {
        "selectHost.title"
    } else if group_mode {
        "snippets.targets.selectGroups"
    } else {
        "snippets.targets.add"
    });
    let finish = button(
        "snippet-target-done".into(),
        if p.kind == TargetKind::SingleHost {
            m.text("selectHost.continue").into()
        } else {
            m.format(
                "selectHost.continueWithCount",
                &[("count", &selected.to_string())],
            )
        },
        None,
        true,
        TargetAction::Close,
        cx,
    )
    .disabled(!group_mode && selected == 0);
    let body = body.child(
        div()
            .px(px(16.))
            .py(px(12.))
            .border_t_1()
            .border_color(ui.border.alpha(0.6))
            .child(
                finish
                    .variant(NcButtonVariant::Default)
                    .size(NcButtonSize::Default)
                    .full_width(),
            ),
    );
    let weak = cx.entity().downgrade();
    let close = callback.clone();
    if group_mode || p.embedded {
        NcDialog::new("snippet-target-dialog", title, ui)
            .width(448.)
            .dismiss_on_escape(p.menu.is_none())
            .list_viewport(
                if group_mode { 0.78 } else { 0.85 },
                if group_mode { 600. } else { 640. },
                if group_mode { 12. } else { 8. },
            )
            .on_dismiss(move |w, cx| {
                if let Some(v) = weak.upgrade() {
                    v.update(cx, |v, cx| close(v, TargetAction::Close, w, cx));
                }
            })
            .child(body)
            .into_any_element()
    } else {
        let layout = ResizeLayoutGlobal::snapshot(input_owner, cx);
        let (target, width) = match snippet_width {
            Some(width) => (ResizeTarget::SnippetsAside, width),
            None => (ResizeTarget::VaultUtilityAside, layout.dims.vault_utility_aside_width),
        };
        let dragging = layout
            .active_drag
            .is_some_and(|d| d.target == target);
        let back = move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
            let _ = weak.update(cx, |view, cx| close(view, TargetAction::Close, w, cx));
        };
        let grip = render_vertical_resize_handle(
                "snippet-target-resize",
                target,
                width,
                0.,
                dragging,
                ui.border,
                ui.primary,
            );
        let mut panel = div().h_full().flex().flex_shrink_0();
        panel = if snippet_width.is_some() {
            let focus = p.panel_focus.get_or_init(|| cx.focus_handle()).clone();
            panel.track_focus(&focus).child(
                div().h_full().flex_shrink_0()
                    .capture_any_mouse_down(move |_, w, cx| focus.focus(w, cx))
                    .child(grip),
            )
        } else {
            panel.child(grip)
        };
        panel.child(
                NcAsidePanel::new("snippet-target-host-panel", title, ui)
                    .width(width)
                    .content_padding((0., 0.))
                    .show_back(true)
                    .on_back(back.clone())
                    .on_close(back)
                    .child(body),
            )
            .into_any_element()
    }
}
