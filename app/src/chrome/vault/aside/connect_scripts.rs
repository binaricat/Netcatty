use super::*;
use netcatty_domain::{
    host_connect_scripts as queue,
    models::{Host, ScriptTrigger, Snippet, SnippetKind},
};
use netcatty_ui::i18n::Messages;
use std::{cell::Cell, rc::Rc};

pub(super) fn has_scripts(snippets: &[Snippet]) -> bool {
    snippets.iter().any(|s| s.kind == Some(SnippetKind::Script))
}

pub(super) fn section(
    owner: WindowId,
    aside: &HostAsideView<'_>,
    draft: &HostAsideInteractiveState,
    ui: &UiTokens,
    cx: &App,
) -> impl IntoElement {
    let m = Messages::current(cx);
    let mut host = Host {
        group: Some(aside.selected_group.to_owned()),
        ..Default::default()
    };
    if let Some(source) = aside.script_source {
        host.id.clone_from(&source.id);
        host.login_script_id.clone_from(&source.login_script_id);
        host.connect_script_ids
            .clone_from(&source.connect_script_ids);
    }
    if let Some(ids) = &draft.edited_queue {
        host.connect_script_ids = Some(ids.clone());
    }
    let snippets = aside.scripts;
    let ids = queue::get_editable_host_connect_script_ids(&host, snippets);
    let globals = queue::get_global_connect_scripts(snippets);
    let groups: Vec<_> = queue::get_group_connect_scripts_for_host(&host, snippets)
        .into_iter()
        .filter(|s| !ids.contains(&s.id))
        .collect();
    let options = snippets
        .iter()
        .filter(|s| {
            s.kind == Some(SnippetKind::Script)
                && !s.id.is_empty()
                && s.targets_all_hosts != Some(true)
                && !ids.contains(&s.id)
                && !groups.iter().any(|g| g.id == s.id)
        })
        .map(|s| NcComboboxOption::new(s.id.clone(), label(s, m)))
        .collect::<Vec<_>>();
    let card = NcSectionCard::new(m.text("hostDetails.section.automation"), ui)
        .icon(IconName::Play)
        .help_text(m.text("hostDetails.automation.queueHint"));
    let mut groups_ui = div()
        .debug_selector(|| "host-script-queue".to_string())
        .flex()
        .flex_col()
        .gap(px(16.));
    for (group, list) in [(false, globals), (true, groups)] {
        if list.is_empty() {
            continue;
        }
        let (icon, title, hint) = if group {
            (
                IconName::FolderTree,
                "hostDetails.automation.groupScripts",
                "hostDetails.automation.groupScriptsHint",
            )
        } else {
            (
                IconName::Globe,
                "hostDetails.automation.globalScripts",
                "hostDetails.automation.globalScriptsHint",
            )
        };
        groups_ui = groups_ui.child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_color(ui.muted_foreground)
                        .text_size(px(12.))
                        .child(Icon::new(icon).size(px(12.)))
                        .child(m.text(title)),
                )
                .child(
                    div()
                        .text_color(ui.muted_foreground)
                        .line_height(px(15.))
                        .text_size(px(10.))
                        .child(m.text(hint)),
                )
                .children(list.iter().map(|s| {
                    let info = if group {
                        s.target_groups.as_deref().unwrap_or_default().join(", ")
                    } else {
                        trigger(s, m).to_owned()
                    };
                    let id = format!(
                        "host-script-{}-{}",
                        if group { "group" } else { "global" },
                        s.id
                    );
                    row(s, info, ui, m)
                        .debug_selector(move || id.clone())
                        .bg(if group {
                            ui.primary.alpha(0.05)
                        } else {
                            ui.muted.alpha(0.2)
                        })
                })),
        );
    }
    let mut editable_rows = div().flex().flex_col().gap(px(6.));
    if ids.is_empty() {
        editable_rows = editable_rows.child(
            div()
                .text_color(ui.muted_foreground)
                .text_size(px(11.))
                .child(m.text("hostDetails.automation.connectQueueEmpty")),
        );
    }
    let ids = Rc::new(ids);
    for id in ids.iter() {
        if let Some(script) = snippets
            .iter()
            .find(|s| s.id == *id && s.kind == Some(SnippetKind::Script))
        {
            editable_rows = editable_rows.child(editable(owner, script, ids.clone(), *ui, m));
        }
    }
    if !options.is_empty() {
        editable_rows = editable_rows.child(Picker {
            owner,
            options,
            ids,
            ui: *ui,
        });
    }
    card.child(groups_ui.child(editable_rows))
}

fn label(s: &Snippet, m: Messages) -> String {
    if s.label.is_empty() {
        m.text("scripts.running.unnamed").to_owned()
    } else {
        s.label.clone()
    }
}

fn trigger(s: &Snippet, m: Messages) -> &'static str {
    m.text(match s.trigger {
        Some(ScriptTrigger::OnConnect) => "scripts.trigger.onConnect",
        Some(ScriptTrigger::OnOutput) => "scripts.trigger.onOutput",
        _ => "scripts.trigger.manual",
    })
}

fn row(s: &Snippet, info: String, ui: &UiTokens, m: Messages) -> Div {
    let (bg, fg) = crate::chrome::vault::snippets::automation_icon_colors(ui.is_dark);
    div()
        .w_full()
        .min_w_0()
        .rounded(px(6.))
        .border_1()
        .border_color(ui.border.alpha(0.7))
        .px(px(10.))
        .py(px(8.))
        .flex()
        .items_center()
        .gap(px(10.))
        .child(
            div()
                .size(px(32.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(10.))
                .bg(bg)
                .child(Icon::new(IconName::Play).size(px(14.)).text_color(fg)),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .child(
                    div()
                        .truncate()
                        .line_height(px(20.))
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(label(s, m)),
                )
                .child(
                    div()
                        .truncate()
                        .line_height(px(15.))
                        .text_size(px(10.))
                        .text_color(ui.muted_foreground)
                        .child(info),
                ),
        )
}

#[derive(Clone)]
struct ScriptDrag {
    owner: WindowId,
    id: String,
    after: Rc<Cell<bool>>,
    label: String,
}

struct Preview {
    label: String,
    _escape: Subscription,
}
impl Render for Preview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().text_sm().child(self.label.clone())
    }
}

fn editable(
    owner: WindowId,
    s: &Snippet,
    ids: Rc<Vec<String>>,
    ui: UiTokens,
    m: Messages,
) -> impl IntoElement {
    let id = format!("host-script-row-{}", s.id);
    let remove = format!("host-script-remove-{}", s.id);
    let target = s.id.clone();
    let hover = target.clone();
    let delete = target.clone();
    let queue = ids.clone();
    row(s, trigger(s, m).to_owned(), &ui, m)
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .bg(ui.background.alpha(0.6))
        .cursor_grab()
        .aria_label(m.text("hostDetails.automation.dragHandle"))
        .child(
            div()
                .id(SharedString::from(remove.clone()))
                .debug_selector(move || remove.clone())
                .size(px(28.))
                .flex_shrink_0()
                .flex()
                .justify_center()
                .items_center()
                .cursor_pointer()
                .text_color(ui.muted_foreground)
                .hover(move |s| s.text_color(ui.destructive))
                .aria_label(m.text("hostDetails.automation.removeFromQueue"))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    let next = queue.iter().filter(|id| **id != delete).cloned().collect();
                    HostAsideInteractiveState::update(owner, cx, |s| s.edited_queue = Some(next));
                })
                .child(Icon::new(IconName::Trash).size(px(13.))),
        )
        .on_drag(
            ScriptDrag {
                owner,
                id: s.id.clone(),
                after: Rc::new(Cell::new(false)),
                label: label(s, m),
            },
            |d, _, w, cx| {
                let window = w.window_handle();
                cx.new(|cx| Preview {
                    label: d.label.clone(),
                    _escape: cx.intercept_keystrokes(move |e, w, cx| {
                        if e.keystroke.key == "escape"
                            && w.window_handle() == window
                            && cx.stop_active_drag(w)
                        {
                            w.prevent_default();
                            cx.stop_propagation();
                        }
                    }),
                })
            },
        )
        .on_drag_move::<ScriptDrag>(|ev, _, cx| {
            if ev.bounds.contains(&ev.event.position) {
                ev.drag(cx)
                    .after
                    .set(ev.event.position.y > ev.bounds.center().y);
            }
        })
        .drag_over::<ScriptDrag>(move |el, d, _, _| {
            if d.owner != owner || d.id == hover {
                return el;
            }
            if d.after.get() {
                el.border_b_2()
            } else {
                el.border_t_2()
            }
            .border_color(ui.primary)
        })
        .on_drop(move |d: &ScriptDrag, _, cx| {
            cx.stop_propagation();
            if d.owner != owner || d.id == target {
                return;
            }
            let mut next = ids.as_ref().clone();
            let Some(index) = next.iter().position(|id| id == &d.id) else {
                return;
            };
            next.remove(index);
            let Some(index) = next.iter().position(|id| id == &target) else {
                return;
            };
            next.insert(index + usize::from(d.after.get()), d.id.clone());
            HostAsideInteractiveState::update(owner, cx, |s| s.edited_queue = Some(next));
        })
}

#[derive(IntoElement)]
struct Picker {
    owner: WindowId,
    options: Vec<NcComboboxOption>,
    ids: Rc<Vec<String>>,
    ui: UiTokens,
}
struct Search {
    input: Entity<InputState>,
    open: bool,
    active: isize,
    _sub: Subscription,
}
impl RenderOnce for Picker {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        use gpui_kit::component::input::InputEvent;
        let placeholder =
            Messages::current(cx).text("hostDetails.automation.addToQueuePlaceholder");
        let state = w.use_keyed_state("host-script-selector", cx, |w, cx| {
            let input = cx.new(|cx| InputState::new(w, cx).placeholder(placeholder));
            let sub = cx.subscribe(&input, |s: &mut Search, i, e, cx| {
                if matches!(e, InputEvent::Change) && !i.read(cx).value().is_empty() {
                    s.open = true;
                    s.active = -1;
                    cx.notify();
                }
            });
            Search {
                input,
                open: false,
                active: -1,
                _sub: sub,
            }
        });
        let s = state.read(cx);
        let input = s.input.clone();
        let open = state.clone();
        let active = state.clone();
        let query = input.read(cx).value().to_string();
        NcCombobox::new("host-script-picker", &input, self.options, &self.ui)
            .icon(IconName::Link2)
            .aria_label(placeholder)
            .height(36.)
            .clearable(false)
            .input_text(query)
            .searching(s.open)
            .active_index(s.active)
            .open(s.open)
            .on_open_change(move |show, w, cx| {
                open.update(cx, |s, cx| {
                    s.open = show;
                    s.active = -1;
                    if show {
                        s.input.read(cx).focus_handle(cx).focus(w, cx);
                    } else {
                        s.input.update(cx, |i, cx| i.set_value("", w, cx));
                    }
                    cx.notify();
                })
            })
            .on_active_change(move |index, _, cx| {
                active.update(cx, |s, cx| {
                    if s.active != index {
                        s.active = index;
                        cx.notify();
                    }
                })
            })
            .on_select(move |val, w, cx| {
                let mut next = self.ids.as_ref().clone();
                if !next.iter().any(|id| id == val.as_ref()) {
                    next.push(val.to_string());
                }
                HostAsideInteractiveState::update(self.owner, cx, |s| s.edited_queue = Some(next));
                input.update(cx, |i, cx| i.set_value("", w, cx));
            })
    }
}
