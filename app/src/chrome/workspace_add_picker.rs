//! Session target selection shared by workspace creation and append.
use crate::chrome::distro_avatar::{render_host_distro_badge_with_override, AvatarSize};
use crate::chrome::overlays::{quick_switcher_host_matches, quick_switcher_shell_matches};
use crate::model::HostEntry;
use crate::runtime::vault_runtime::domain_host_to_ui;
use crate::theme::AppearanceStoreHandle;
use crate::ui_bridge::to_ui_tokens;
use gpui_kit::{
    assets::IconName,
    component::{
        input::{Enter, Escape, Input, InputEvent, InputState, MoveDown, MoveUp},
        scroll::{Scrollbar, ScrollbarMode},
        Icon,
    },
    prelude::FluentBuilder as _,
    *,
};
use netcatty_domain::models::Host;
use netcatty_transport::LocalShellInfo;
use netcatty_ui::prelude::{step_list_index, NcButton, NcButtonSize, NcButtonVariant, UiTokens};
use std::collections::HashSet;

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub(crate) enum WorkspaceTarget {
    Local,
    Shell(String),
    Host(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum WorkspaceAddEvent {
    Close,
    Add(Vec<WorkspaceTarget>),
}

#[derive(Clone, Copy)]
enum Item {
    Local,
    Shell(usize),
    Host(usize),
}

#[derive(Copy, Clone)]
enum Row {
    Hint,
    Heading(&'static str),
    Item {
        cursor: usize,
        item: Item,
    },
}

impl Row {
    fn height(self) -> f32 {
        match self {
            Self::Hint => 36.,
            Self::Heading(_) => 32.,
            Self::Item { .. } => 44.,
        }
    }
}

pub(crate) struct WorkspaceAddPicker {
    title: Option<String>,
    can_name: bool,
    name_input: Entity<InputState>,
    hosts: Vec<HostEntry>,
    shells: Vec<LocalShellInfo>,
    input: Entity<InputState>,
    checked: HashSet<WorkspaceTarget>,
    rows: Vec<Row>,
    item_rows: Vec<usize>,
    cursor: usize,
    scroll: ListState,
}

fn picker_hosts(hosts: &[Host]) -> Vec<HostEntry> {
    hosts.iter().enumerate().map(|(index, host)| {
        let mut entry = domain_host_to_ui(host);
        entry.vault_index = index;
        entry
    }).collect()
}

impl EventEmitter<WorkspaceAddEvent> for WorkspaceAddPicker {}

impl WorkspaceAddPicker {
    pub(crate) fn selected_shells(&self, targets: &[WorkspaceTarget]) -> Vec<LocalShellInfo> {
        self.shells.iter().filter(|shell| {
            targets.iter().any(|target| matches!(target, WorkspaceTarget::Shell(id) if id == &shell.id))
        }).cloned().collect()
    }

    pub(crate) fn workspace_name(&self, cx: &App) -> Option<String> {
        if !self.can_name {
            return None;
        }
        let trimmed = self.name_input.read(cx).value().trim().to_string();
        (!trimmed.is_empty()).then_some(trimmed)
    }

    pub(crate) fn new(
        hosts: &[Host],
        shells: Vec<LocalShellInfo>,
        title: Option<String>,
        can_name: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name_input = cx.new(|cx| InputState::new(window, cx).placeholder("Workspace name"));
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Search hosts, tags, or local shells...")
        });
        input.focus_handle(cx).focus(window, cx);
        cx.subscribe(&input, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.filter(input.read(cx).value().as_ref());
                cx.notify();
            }
        })
        .detach();
        let mut picker = Self {
            title,
            can_name,
            name_input,
            hosts: picker_hosts(hosts),
            shells,
            input,
            checked: HashSet::new(),
            rows: Vec::new(),
            item_rows: Vec::new(),
            cursor: 0,
            scroll: ListState::new(0, ListAlignment::Top, px(352.)),
        };
        picker.filter("");
        picker
    }

    pub(crate) fn refresh_hosts(&mut self, hosts: &[Host], cx: &mut Context<Self>) {
        let cursor = self.cursor;
        self.hosts = picker_hosts(hosts);
        let ids: HashSet<_> = hosts.iter().map(|host| host.id.as_str()).collect();
        self.checked.retain(|target| match target {
            WorkspaceTarget::Local | WorkspaceTarget::Shell(_) => true,
            WorkspaceTarget::Host(id) => ids.contains(id.as_str()),
        });
        let query = self.input.read(cx).value();
        self.filter(query.as_ref());
        // A data refresh clamps the cursor. Only typing resets it to the first row.
        self.set_cursor(cursor.min(self.item_rows.len().saturating_sub(1)));
        cx.notify();
    }

    fn filter(&mut self, query: &str) {
        self.cursor = 0;
        self.rows.clear();
        self.item_rows.clear();
        self.rows.push(Row::Hint);
        let term = query.trim();
        let push_item = |rows: &mut Vec<Row>, items: &mut Vec<usize>, item| {
            let cursor = items.len();
            items.push(rows.len());
            rows.push(Row::Item { cursor, item });
        };
        let shells = quick_switcher_shell_matches(term, &self.shells);
        if !shells.is_empty() {
            self.rows.push(Row::Heading("Local Shells"));
            let indexes: std::collections::HashMap<_, _> = self.shells.iter().enumerate()
                .map(|(index, shell)| (shell.id.as_str(), index)).collect();
            for shell in shells {
                push_item(&mut self.rows, &mut self.item_rows, Item::Shell(indexes[shell.id.as_str()]));
            }
        } else if self.shells.is_empty() && "local terminal localhost".contains(&term.to_lowercase()) {
            self.rows.push(Row::Heading("Local Shells"));
            push_item(&mut self.rows, &mut self.item_rows, Item::Local);
        }
        let matches = quick_switcher_host_matches(term, &self.hosts);
        if !matches.is_empty() {
            self.rows.push(Row::Heading("Hosts"));
        }
        for host in matches {
            push_item(&mut self.rows, &mut self.item_rows, Item::Host(host.vault_index));
        }
        self.scroll.reset(self.rows.len());
    }

    fn target(&self, item: Item) -> WorkspaceTarget {
        match item {
            Item::Local => WorkspaceTarget::Local,
            Item::Shell(i) => WorkspaceTarget::Shell(self.shells[i].id.clone()),
            Item::Host(i) => WorkspaceTarget::Host(self.hosts[i].id.clone()),
        }
    }

    fn toggle(&mut self, cursor: usize) {
        if let Some(Row::Item { item, .. }) =
            self.item_rows.get(cursor).map(|&row| self.rows[row])
        {
            let target = self.target(item);
            if !self.checked.remove(&target) {
                self.checked.insert(target);
            }
            self.set_cursor(cursor);
        }
    }

    fn set_cursor(&mut self, cursor: usize) {
        if let Some(&row) = self.item_rows.get(cursor) {
            self.cursor = cursor;
            if self.scroll.bounds_for_item(row).is_some() {
                self.scroll.scroll_to_reveal_item(row);
            } else {
                self.scroll.scroll_to(ListOffset {
                    item_ix: row,
                    offset_in_item: px(0.),
                });
            }
        }
    }

    fn commit(&self, cx: &mut Context<Self>) {
        if self.checked.is_empty() {
            return;
        }
        let ordered = std::iter::once(WorkspaceTarget::Local)
            .chain(self.shells.iter().map(|shell| WorkspaceTarget::Shell(shell.id.clone())))
            .chain(
                self.hosts
                    .iter()
                    .map(|entry| WorkspaceTarget::Host(entry.id.clone())),
            )
            .filter(|t| self.checked.contains(t))
            .collect();
        cx.emit(WorkspaceAddEvent::Add(ordered));
    }

    fn key(&mut self, key: &str, commit_mod: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.input.read(cx).is_composing() {
            return;
        }
        match key {
            "escape" => cx.emit(WorkspaceAddEvent::Close),
            "down" | "up" => self.set_cursor(step_list_index(
                self.cursor as isize,
                self.item_rows.len(),
                if key == "down" { 1 } else { -1 },
            )),
            "enter" if commit_mod => self.commit(cx),
            "enter" if !self.item_rows.is_empty() => self.toggle(self.cursor),
            "space" | " " if !commit_mod && self.input.read(cx).value().is_empty() => {
                self.toggle(self.cursor)
            }
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    fn row(&self, row: Row, t: UiTokens, cx: &mut Context<Self>) -> AnyElement {
        let style = div()
            .h(px(row.height()))
            .w_full()
            .px(px(16.))
            .flex()
            .text_color(t.muted_foreground);
        let (cursor, item) = match row {
            Row::Hint => {
                let kbd = |s| {
                    div()
                        .rounded(px(4.))
                        .font_family(netcatty_ui::prelude::MONO_FONT_FAMILY)
                        .bg(t.muted)
                        .px(px(4.))
                        .py(px(2.))
                        .child(s)
                };
                return style
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(10.))
                    .child(div().text_size(px(12.)).child("Pick one or more"))
                    .child(kbd("Space / Enter"))
                    .child("toggle")
                    .child(kbd(if cfg!(target_os = "macos") {
                        "⌘+Enter"
                    } else {
                        "Ctrl+Enter"
                    }))
                    .child("add")
                    .into_any_element();
            }
            Row::Heading(label) => {
                return style
                    .items_end()
                    .pb(px(6.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(label)
                    .into_any_element();
            }
            Row::Item { cursor, item } => (cursor, item),
        };
        let (id, label, hostname, icon, path) = match item {
            Item::Host(i) => {
                let h = &self.hosts[i];
                let path = h
                    .group
                    .as_deref()
                    .filter(|g| !g.is_empty())
                    .map_or_else(|| "Personal".to_owned(), |g| format!("Personal / {g}"));
                let host_sub = (!h.hostname.is_empty() && h.hostname != h.label)
                    .then(|| h.hostname.clone());
                (
                    format!("workspace-add-host-{}", h.id),
                    if h.label.is_empty() {
                        h.hostname.clone()
                    } else {
                        h.label.clone()
                    },
                    host_sub,
                    render_host_distro_badge_with_override(
                        Some(&h.distro),
                        Some(h.protocol.as_str()),
                        h.avatar,
                        AvatarSize::Sm,
                    )
                    .into_any_element(),
                    Some(path),
                )
            }
            local => {
                let shell = match local {
                    Item::Shell(i) => Some(&self.shells[i]),
                    _ => None,
                };
                (
                    if let Some(shell) = shell.filter(|shell| !shell.is_default) {
                        format!("workspace-add-shell-{}", shell.id)
                    } else {
                        "workspace-add-local".to_owned()
                    },
                    shell.map_or_else(|| "Local Terminal".to_owned(), |shell| shell.name.clone()),
                    shell.map(|shell| shell.path.clone()),
                    div()
                        .flex_shrink_0()
                        .size(px(24.))
                        .flex()
                        .justify_center()
                        .items_center()
                        .child(Icon::new(IconName::Terminal).size(px(16.)))
                        .into_any_element(),
                    None,
                )
            }
        };
        let checked = self.checked.contains(&self.target(item));
        let active = self.cursor == cursor;
        let alpha = match (active, checked) {
            (true, true) => 0.2,
            (true, false) => 0.15,
            (false, true) => 0.1,
            _ => 0.,
        };
        div()
            .h(px(row.height()))
            .w_full()
            .px(px(8.))
            .child(
                div()
                    .id(SharedString::from(id.clone()))
                    .debug_selector(move || id.clone())
                    .role(Role::ListBoxOption)
                    .aria_label(label.clone())
                    .aria_selected(checked)
                    .when(active, |d| d.aria_active_descendant())
                    .h_full()
                    .w_full()
                    .px(px(8.))
                    .rounded(px(netcatty_ui::tokens::RADIUS_MD))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.))
                    .overflow_hidden()
                    .cursor_pointer()
                    .text_color(t.muted_foreground)
                    .when(alpha > 0., |d| d.bg(t.primary.alpha(alpha)))
                    .when(alpha == 0., |d| d.hover(move |s| s.bg(t.muted.alpha(0.5))))
                    .child(
                        div()
                            .size(px(16.))
                            .flex_shrink_0()
                            .rounded(px(4.))
                            .border_1()
                            .border_color(if checked { t.primary } else { t.muted_foreground })
                            .when(checked, |b| b.bg(t.primary))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(checked, |b| {
                                b.child(
                                    div()
                                        .size(px(8.))
                                        .rounded(px(2.))
                                        .bg(t.primary_foreground),
                                )
                            }),
                    )
                    .child(icon)
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(14.))
                                    .line_height(px(18.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.foreground)
                                    .child(label),
                            )
                            .when_some(hostname, |col, host| {
                                col.child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(12.))
                                        .line_height(px(16.))
                                        .text_color(t.muted_foreground)
                                        .child(host),
                                )
                            }),
                    )
                    .when_some(path, |d, p| {
                        d.child(div().max_w(px(192.)).truncate().text_size(px(11.)).child(p))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle(cursor);
                        this.input.focus_handle(cx).focus(window, cx);
                        cx.notify();
                    })),
            )
            .into_any_element()
    }
}

impl Render for WorkspaceAddPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = to_ui_tokens(&cx.global::<AppearanceStoreHandle>().0.read(cx).tokens());
        let max_h = super::top_picker::list_max_height(window);
        let mut height = 0.;
        for row in &self.rows {
            height += row.height();
            if px(height) > max_h {
                break;
            }
        }
        let overflows = px(height) > max_h;
        let list_height = px(height).min(max_h);
        let body = if self.item_rows.is_empty() {
            div()
                .h(px(80.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.))
                .text_color(t.muted_foreground)
                .child("No matches")
                .into_any_element()
        } else {
            let entity = cx.entity();
            div()
                .id("workspace-add-list")
                .debug_selector(|| "workspace-add-list".into())
                .role(Role::ListBox)
                .aria_label("Session targets")
                .w_full()
                .relative()
                .h(list_height)
                .overflow_hidden()
                .child(
                    list(self.scroll.clone(), move |i, _, cx| {
                        let row = entity.update(cx, |this, cx| this.row(this.rows[i], t, cx));
                        div()
                            .w_full()
                            .when(overflows, |d| d.pr(px(10.)))
                            .child(row)
                            .into_any_element()
                    })
                    .size_full(),
                )
                .when(overflows, |d| {
                    let color = t.muted_foreground;
                    d.child(
                        Scrollbar::vertical(&self.scroll)
                            .id("workspace-add-scrollbar")
                            .mode(ScrollbarMode::Always)
                            .styles(move |styles| {
                                styles
                                    .track(|s| s.bg(Hsla::transparent_black()))
                                    .thumb(move |s| {
                                        s.bg(color.alpha(0.38))
                                            .width(px(4.))
                                            .inset(px(3.))
                                            .radius(px(2.))
                                    })
                                    .thumb_hover(move |s| s.bg(color.alpha(0.55)))
                                    .thumb_active(move |s| s.bg(color.alpha(0.55)))
                            }),
                    )
                })
                .into_any_element()
        };
        let count = self.checked.len();
        let add_label = if count == 0 {
            "Add".into()
        } else {
            format!("Add {count}")
        };
        let panel = super::top_picker::panel("workspace-add-picker", "Add to workspace", t)
            .child(
                div()
                    .w_full()
                    .px(px(16.))
                    .py(px(12.))
                    .h(px(57.))
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(t.border)
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        Icon::new(IconName::Search)
                            .size(px(16.))
                            .text_color(t.muted_foreground),
                    )
                    .child(
                        div()
                            .id("workspace-add-search")
                            .debug_selector(|| "workspace-add-search".into())
                            .flex_1()
                            .min_w_0()
                            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, w, cx| {
                                let k = &ev.keystroke;
                                this.key(
                                    &k.key,
                                    k.modifiers.platform || k.modifiers.control,
                                    w,
                                    cx,
                                );
                            }))
                            .capture_action(cx.listener(|this, _: &MoveDown, w, cx| {
                                this.key("down", false, w, cx)
                            }))
                            .capture_action(
                                cx.listener(|this, _: &MoveUp, w, cx| this.key("up", false, w, cx)),
                            )
                            .capture_action(cx.listener(|this, _: &Escape, w, cx| {
                                this.key("escape", false, w, cx)
                            }))
                            .capture_action(cx.listener(|this, enter: &Enter, w, cx| {
                                this.key("enter", enter.secondary, w, cx)
                            }))
                            .child(
                                Input::new(&self.input)
                                    .appearance(false)
                                    .h(px(32.))
                                    .p_0()
                                    .text_size(px(14.)),
                            ),
                    )
                    .when_some(self.title.clone().filter(|s| !s.is_empty()), |d, title| {
                        let label = self.workspace_name(cx).unwrap_or(title);
                        if self.can_name && self.name_input.focus_handle(cx).is_focused(window) {
                            return d.child(
                                div()
                                    .id("workspace-name")
                                    .debug_selector(|| "workspace-name".into())
                                    .w(px(180.))
                                    .h(px(32.))
                                    .min_w_0()
                                    .capture_key_down(cx.listener(
                                        |this, e: &KeyDownEvent, w, cx| {
                                            if this.name_input.read(cx).is_composing() {
                                                return;
                                            }
                                            let k = &e.keystroke;
                                            if k.key == "enter"
                                                && !(k.modifiers.platform || k.modifiers.control)
                                            {
                                                this.input.focus_handle(cx).focus(w, cx);
                                                w.prevent_default();
                                                cx.stop_propagation();
                                                cx.notify();
                                            } else if matches!(k.key.as_str(), "escape" | "enter") {
                                                this.key(&k.key, true, w, cx);
                                            }
                                        },
                                    ))
                                    .child(
                                        Input::new(&self.name_input)
                                            .appearance(false)
                                            .p_0()
                                            .h_full()
                                            .text_size(px(14.)),
                                    ),
                            );
                        }
                        d.child(
                            div()
                                .id("workspace-title")
                                .debug_selector(|| "workspace-title".into())
                                .max_w(px(180.))
                                .truncate()
                                .text_size(px(11.))
                                .text_color(t.muted_foreground)
                                .when(self.can_name, |el| {
                                    el.role(Role::Button)
                                        .aria_label(
                                            crate::chrome::i18n::Messages::current(cx)
                                                .text("placeholder.workspaceName"),
                                        )
                                        .focusable()
                                        .tab_index(0)
                                        .cursor_text()
                                        .tooltip(|w, cx| {
                                            let hint = crate::chrome::i18n::Messages::current(cx)
                                                .text("placeholder.workspaceName");
                                            netcatty_ui::controls::text_tooltip(hint)
                                                .build(w, cx)
                                        })
                                        .hover(move |style| style.text_color(t.foreground))
                                        .on_click(cx.listener(|this, _, w, cx| {
                                            this.name_input.focus_handle(cx).focus(w, cx);
                                            cx.notify();
                                        }))
                                })
                                .child(label),
                        )
                    }),
            )
            .child(body)
            .child(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(8.))
                    .border_t_1()
                    .border_color(t.border)
                    .child(
                        NcButton::new("workspace-add-cancel", &t)
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::Sm)
                            .font_size(px(14.))
                            .label("Cancel")
                            .accessibility_label("Cancel")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkspaceAddEvent::Close))),
                    )
                    .child(
                        NcButton::new("workspace-add-commit", &t)
                            .size(NcButtonSize::Sm)
                            .font_size(px(14.))
                            .label(add_label.clone())
                            .accessibility_label(add_label)
                            .disabled(count == 0)
                            .on_click(cx.listener(|this, _, _, cx| this.commit(cx))),
                    ),
            );
        super::top_picker::frame(
            panel,
            cx.listener(|_, _, _, cx| cx.emit(WorkspaceAddEvent::Close)),
        )
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::*;
    use gpui_kit::test::TestWindowExt;
    use std::{cell::RefCell, rc::Rc};

    #[::core::prelude::v1::test]
    fn workspace_add_picker_search_check_scroll_and_commit_in_a_window() {
        let test = TestAppContext::single();
        let events = Rc::new(RefCell::new(Vec::new()));
        let (handle, picker) = test.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init_appearance(cx);
            let mut hosts: Vec<_> = (0..28)
                .map(|i| Host {
                    id: format!("host-{i}"),
                    label: format!("Server {i}"),
                    hostname: format!("server-{i}.test"),
                    ..Host::default()
                })
                .collect();
            let last = hosts.last_mut().unwrap();
            last.label = "测试终端".into();
            last.username = "test-account".into();
            last.group = Some("Workgroup".into());
            last.tags = vec!["last-tag".into()];
            let (handle, picker) = gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(1080.), px(760.)),
                    ))),
                    ..WindowOptions::default()
                },
                cx,
                |window, cx| {
                    cx.new(|cx| {
                        WorkspaceAddPicker::new(&hosts, Vec::new(), Some("Work".into()), false, window, cx)
                    })
                },
            )
            .unwrap();
            let emitted = events.clone();
            cx.subscribe(&picker, move |_, event: &WorkspaceAddEvent, _| {
                emitted.borrow_mut().push(event.clone())
            })
            .detach();
            (handle, picker)
        });
        let mut ui = VisualTestContext::from_window(handle, &test);
        let render = |ui: &mut VisualTestContext| {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
        };
        render(&mut ui);
        let panel = ui.debug_bounds("workspace-add-picker").unwrap();
        assert_eq!(
            (panel.origin, panel.size.width),
            (point(px(204.), px(56.)), px(672.))
        );
        assert_eq!(
            ui.debug_bounds("workspace-add-list").unwrap().size.height,
            px(360.)
        );
        assert!(ui.update(|w, cx| picker.read(cx).input.focus_handle(cx).is_focused(w)));
        ui.simulate_keystrokes("ctrl-enter up");
        assert!(events.borrow().is_empty());
        assert_eq!(ui.read(|cx| picker.read(cx).cursor), 0);
        for _ in 0..31 {
            ui.simulate_keystrokes("down");
        }
        render(&mut ui);
        let last = ui.debug_bounds("workspace-add-host-host-27").unwrap();
        assert!(ui
            .debug_bounds("workspace-add-list")
            .unwrap()
            .contains(&last.center()));
        ui.simulate_keystrokes("enter");
        for query in [
            "last-tag",
            "test-account",
            "Workgroup",
            "ceshizhongduan",
            "cszd",
            "server-27.test",
        ] {
            ui.simulate_keystrokes(if cfg!(target_os = "macos") {
                "cmd-a"
            } else {
                "ctrl-a"
            });
            ui.simulate_input(query);
            render(&mut ui);
            assert!(
                ui.debug_bounds("workspace-add-host-host-27").is_some(),
                "{query}"
            );
            assert_eq!(
                ui.read(|cx| picker.read(cx).item_rows.len()),
                1,
                "query {query}"
            );
        }
        ui.simulate_keystrokes("space");
        render(&mut ui);
        assert_eq!(
            ui.read(|cx| picker.read(cx).input.read(cx).value().to_string()),
            "server-27.test "
        );
        assert_eq!(ui.read(|cx| picker.read(cx).checked.len()), 1);
        ui.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-a"
        });
        ui.simulate_input("missing-fixture");
        render(&mut ui);
        assert!(ui.debug_bounds("workspace-add-list").is_none());
        ui.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-a backspace"
        } else {
            "ctrl-a backspace"
        });
        render(&mut ui);
        let first = ui
            .debug_bounds("workspace-add-host-host-0")
            .unwrap()
            .center();
        ui.simulate_click(first, Modifiers::default());
        render(&mut ui);
        assert!(ui.update(|w, cx| picker.read(cx).input.focus_handle(cx).is_focused(w)));
        ui.simulate_keystrokes("up space ctrl-enter");
        assert_eq!(
            events.borrow().as_slice(),
            &[WorkspaceAddEvent::Add(vec![
                WorkspaceTarget::Local,
                WorkspaceTarget::Host("host-0".into()),
                WorkspaceTarget::Host("host-27".into()),
            ])]
        );
        events.borrow_mut().clear();
        ui.simulate_keystrokes("down down down");
        ui.update(|_, cx| picker.update(cx, |picker, cx| {
            let retained = Host { id: "host-27".into(), label: "Renamed".into(), ..Host::default() };
            picker.refresh_hosts(&[retained], cx);
            assert_eq!(picker.cursor, 1);
        }));
        render(&mut ui);
        ui.simulate_keystrokes("ctrl-enter");
        assert_eq!(
            events.borrow().as_slice(),
            &[WorkspaceAddEvent::Add(vec![
                WorkspaceTarget::Local,
                WorkspaceTarget::Host("host-27".into()),
            ])]
        );
        ui.simulate_keystrokes("escape");
        assert_eq!(events.borrow().last(), Some(&WorkspaceAddEvent::Close));
        events.borrow_mut().clear();
        ui.simulate_click(point(px(8.), px(8.)), Modifiers::default());
        assert_eq!(events.borrow().as_slice(), &[WorkspaceAddEvent::Close]);
        events.borrow_mut().clear();
        ui.update(|w, cx| {
            picker.update(cx, |picker, cx| {
                picker.checked.clear();
                picker.shells = vec![LocalShellInfo {
                    id: "pwsh".into(),
                    name: "PowerShell 7".into(),
                    path: "C:/example/pwsh.exe".into(),
                    args: vec!["-NoLogo".into()],
                    is_default: false,
                }];
                picker.input.update(cx, |input, cx| input.set_value("pwsh", w, cx));
                picker.filter("pwsh");
                picker.toggle(0);
                picker.commit(cx);
            });
        });
        render(&mut ui);
        assert!(ui.debug_bounds("workspace-add-shell-pwsh").is_some());
        assert_eq!(
            events.borrow().as_slice(),
            &[WorkspaceAddEvent::Add(vec![WorkspaceTarget::Shell("pwsh".into())])]
        );
    }
}
