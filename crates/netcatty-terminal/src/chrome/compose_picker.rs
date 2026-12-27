//! Shared trigger geometry and keyboard navigation for the compose-bar pickers.
use super::*;
use gpui_kit::*;
use std::{cell::Cell, rc::Rc};

pub(crate) mod quick;
pub(crate) use quick::QuickNavigation;

gpui_kit::actions!(compose_branch_menu, [FocusBranchDelete]);

pub(crate) type Trigger = Rc<Cell<Option<Bounds<Pixels>>>>;

#[derive(Default)]
pub(crate) struct Pickers {
    pub directory: directory_picker::DirectoryNavigation,
    pub branches: BranchNavigation,
    pub manager: Trigger,
    pub manager_focus: Option<FocusHandle>,
    pub quick: Option<QuickNavigation>,
}

#[derive(Default)]
pub(crate) struct BranchNavigation {
    pub generation: u64,
    pub trigger: Trigger,
    pub scroll: UniformListScrollHandle,
    pub active: usize,
    pub delete_focus: Option<FocusHandle>,
    pub items: Rc<[String]>,
    query: String,
    pub root: Option<String>,
    pub opened_scope: Option<(Option<String>, Option<String>)>,
}

impl BranchNavigation {
    pub fn update(&mut self, s: &ComposeState, query: &str) {
        let query = query.trim().to_lowercase();
        if self.query != query || self.root != s.context_worktree {
            self.active = 0;
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
            self.query = query;
            self.root = s.context_worktree.clone();
        }
        if s.git_branch_list_loading || s.git_branch_list_unavailable {
            self.items=Default::default();
            self.active=0;
            return;
        }
        let matches = |b: &String| self.query.is_empty() || b.to_lowercase().contains(&self.query);
        if !s
            .git_branches
            .iter()
            .filter(|b| matches(b))
            .eq(self.items.iter())
        {
            self.items = s
                .git_branches
                .iter()
                .filter(|b| matches(b))
                .cloned()
                .collect();
        }
        self.active = self.active.min(self.items.len().saturating_sub(1));
    }
    pub fn step(&mut self, down: bool) {
        if self.items.is_empty() {
            return;
        }
        self.active = if down {
            (self.active + 1).min(self.items.len() - 1)
        } else {
            self.active.saturating_sub(1)
        };
        self.scroll
            .scroll_to_item(self.active, ScrollStrategy::Nearest);
    }
    pub fn reopen(&mut self, cwd: Option<String>, root: Option<String>) {
        self.opened_scope = Some((cwd, root));
        self.generation = self.generation.wrapping_add(1);
        self.query.clear();
        self.active = 0;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }
}

pub(super) fn measure(trigger: &Trigger, border: Pixels) -> impl IntoElement {
    let tracked = trigger.clone();
    canvas(
        move |bounds, _, _| tracked.set(Some(bounds.dilate(border))),
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .size_full()
}

#[derive(IntoElement)]
struct PickerPopup {
    trigger: Trigger,
    width: f32,
    right: bool,
    card: AnyElement,
}
impl RenderOnce for PickerPopup {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let bounds = self.trigger.get().unwrap_or_default();
        let width = px(self.width).min((window.viewport_size().width - px(16.)).max(px(1.)));
        let x = if self.right {
            bounds.right()
        } else {
            bounds.left()
        };
        deferred(
            anchored()
                .anchor(if self.right {
                    Anchor::BottomRight
                } else {
                    Anchor::BottomLeft
                })
                .position(point(x, bounds.top() - px(6.)))
                .snap_to_window_with_margin(px(8.))
                .child(div().w(width).child(self.card)),
        )
        .with_priority(10)
    }
}
pub(super) fn popup(
    trigger: &Trigger,
    width: f32,
    right: bool,
    card: impl IntoElement,
) -> AnyElement {
    PickerPopup {
        trigger: trigger.clone(),
        width,
        right,
        card: card.into_any_element(),
    }
    .into_any_element()
}

pub(super) fn branches<F>(
    nav: &BranchNavigation,
    s: &ComposeState,
    input: Option<&Entity<InputState>>,
    query: &str,
    c: &TerminalChromeColors,
    m: netcatty_ui::i18n::Messages,
    dispatch: F,
) -> AnyElement
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
{
    let selected = nav.active;
    let rows = nav.items.clone();
    let current = s.git_branch.clone();
    let unavailable =
        s.context_write_pending || s.git_branch_list_loading || s.git_branch_list_unavailable;
    let can_delete = !unavailable && s.staged_branch.is_none();
    let delete_focus = nav.delete_focus.clone();
    let tab_target = if can_delete && rows.get(selected).is_some_and(|name| Some(name) != current.as_ref()) {
        delete_focus.clone()
    } else { None };
    let keys = dispatch.clone();
    let mouse = dispatch.clone();
    let outside = dispatch.clone();
    let trigger = nav.trigger.clone();
    let field = input.cloned();
    let c = *c;
    let palette = super::compose_palette::ComposePalette::new(c.surface_fg, c.surface_bg);
    let muted = palette.muted;
    let active_bg = palette.chip_hover;
    let edge = palette.border;
    let count = rows.len();
    let list = uniform_list("compose-branch-scroll", count, move |range, _, _| {
        range
            .map(|index| {
                let name = rows[index].clone();
                let checked = Some(&name) == current.as_ref();
                let hovering = mouse.clone();
                let choose = mouse.clone();
                let drop_action = mouse.clone();
                let switch = name.clone();
                let deletion = name.clone();
                let selected = index == selected;
                let row_name = format!("compose-branch-row-{index}");
                let delete_name = format!("compose-branch-delete-{name}");
                div()
                    .id(("compose-branch-row", index))
                    .debug_selector(move || row_name)
                    .role(Role::Row)
                    .aria_row_index(index + 1)
                    .w_full()
                    .h(px(32.))
                    .pr(px(8.))
                    .flex()
                    .items_center()
                    .font_family("JetBrains Mono")
                    .text_size(px(12.))
                    .text_color(c.surface_fg)
                    .when(selected, |d| d.bg(active_bg))
                    .child(
                        div()
                            .id(("compose-branch-choice", index))
                            .role(Role::GridCell)
                            .aria_label(name.clone())
                            .aria_selected(checked)
                            .when(selected, |d| d.aria_active_descendant())
                            .min_w_0()
                            .h_full()
                            .flex_1()
                            .px(px(12.))
                            .gap(px(8.))
                            .flex()
                            .items_center()
                            .when(!unavailable, |d| d.cursor_pointer())
                            .on_mouse_move(move |_, w, cx| {
                                if !selected {
                                    hovering(TerminalChromeAction::HoverComposeBranch(index), w, cx)
                                }
                            })
                            .on_mouse_down(MouseButton::Left, |_, w, cx| {
                                w.prevent_default();
                                cx.stop_propagation();
                            })
                            .on_click(move |_, w, cx| {
                                if !unavailable {
                                    choose(
                                        TerminalChromeAction::SwitchGitBranch(switch.clone()),
                                        w,
                                        cx,
                                    )
                                }
                            })
                            .child(div().w(px(12.)).flex_shrink_0().children(
                                checked.then(|| Icon::new(IconName::Check).size(px(12.))),
                            ))
                            .child(div().min_w_0().truncate().child(name.clone())),
                    )
                    .child(div().w(px(24.)).flex_shrink_0().when(!checked, |d| {
                        d.child(
                            div()
                                .id(("branch-delete", index))
                                .when(can_delete && selected, |d| d.when_some(delete_focus.as_ref(), |d, focus| d.track_focus(focus).tab_index(0)))
                                .debug_selector(move || delete_name)
                                .size(px(24.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .role(Role::Button)
                                .aria_label(
                                    m.format("terminal.gitBranch.draftDelete", &[("value", &name)]),
                                )
                                .opacity(if can_delete { 0.7 } else { 0.3 })
                                .when(can_delete, |d| d.cursor_pointer().hover(|d| d.opacity(1.)))
                                .on_mouse_down(MouseButton::Left, |_, w, cx| {
                                    cx.stop_propagation();
                                    w.prevent_default();
                                })
                                .on_click(move |_, w, cx| {
                                    if can_delete {
                                        drop_action(
                                            TerminalChromeAction::StageDeleteGitBranch(
                                                deletion.clone(),
                                            ),
                                            w,
                                            cx,
                                        )
                                    }
                                })
                                .child(
                                    svg()
                                        .path("icons/compose-trash-2.svg")
                                        .size(px(12.))
                                        .text_color(c.surface_fg),
                                ),
                        )
                    }))
            })
            .collect()
    })
    .w_full()
    .h(px((count.min(7) * 32) as f32))
    .track_scroll(&nav.scroll);
    let card = div()
        .id("compose-branch-picker")
        .key_context("NetcattyComposeBranches")
        .on_action({
            let field = field.clone();
            move |_: &FocusBranchDelete, window, cx| {
                let searching = field.as_ref().is_some_and(|f| f.read(cx).focus_handle(cx).is_focused(window));
                if let Some(target) = tab_target.as_ref().filter(|_| searching) {
                    target.focus(window, cx);
                } else {
                    window.focus_next(cx);
                }
                cx.stop_propagation();
            }
        })
        .debug_selector(|| "compose-branch-picker".into())
        .w_full()
        .flex()
        .flex_col()
        .rounded(px(8.4))
        .border_1()
        .border_color(edge)
        .bg(c.surface_bg)
        .text_color(c.surface_fg)
        .shadow_lg()
        .occlude()
        .overflow_hidden()
        .on_mouse_down_out(move |e, w, cx| {
            if !trigger.get().is_some_and(|b| b.contains(&e.position)) {
                outside(TerminalChromeAction::DismissComposeOutside, w, cx)
            }
        })
        .capture_key_down(move |ev, w, cx| {
            let key = ev.keystroke.key.as_str();
            if key != "escape"
                && !field.as_ref().is_some_and(|f| {
                    f.read(cx).focus_handle(cx).is_focused(w) && !f.read(cx).is_composing()
                })
            {
                return;
            }
            let action = match key {
                "up" => TerminalChromeAction::StepComposeBranch(false),
                "down" => TerminalChromeAction::StepComposeBranch(true),
                "enter" => TerminalChromeAction::ChooseActiveComposeBranch,
                "escape" => TerminalChromeAction::CloseComposePopover,
                _ => return,
            };
            w.prevent_default();
            cx.stop_propagation();
            keys(action, w, cx);
        })
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .when_some(input, |d, input| {
            d.child(
                div()
                    .id("compose-branch-search")
                    .debug_selector(|| "compose-branch-search".into())
                    .role(Role::ComboBox)
                    .aria_expanded(true)
                    .aria_label(m.text("terminal.gitBranch.search"))
                    .px(px(12.))
                    .py(px(8.))
                    .border_b_1()
                    .border_color(edge)
                    .h(px(41.)).flex().items_center()
                    .child(Input::new(input).appearance(false).bordered(false).p_0().h(px(16.)).w_full().text_size(px(12.)).line_height(px(16.))),
            )
        })
        .child(
            div()
                .id("compose-branch-grid")
                .role(Role::Grid)
                .aria_label(m.text("terminal.gitBranch.branches"))
                .aria_column_count(2)
                .aria_row_count(count)
                .child(list),
        )
        .when(
            count == 0
                || s.context_notice.is_some()
                || s.git_branch_list_loading
                || s.git_branch_list_unavailable,
            |d| {
                let message = if s.git_branch_list_loading {
                    m.text("terminal.gitBranch.loading").into()
                } else if s.git_branch_list_unavailable {
                    m.text("terminal.gitBranch.unavailable").into()
                } else {
                    s.context_notice.clone().unwrap_or_else(|| {
                        m.text(if query.trim().is_empty() {
                            "terminal.gitBranch.empty"
                        } else {
                            "terminal.gitBranch.noMatches"
                        })
                        .into()
                    })
                };
                d.child(
                    div()
                        .id("compose-branch-status")
                        .debug_selector(|| "compose-branch-status".into())
                        .role(
                            if s.git_branch_list_unavailable || s.context_notice.is_some() {
                                Role::Alert
                            } else {
                                Role::Status
                            },
                        )
                        .px(px(12.))
                        .py(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(12.))
                        .text_color(muted)
                        .when(s.git_branch_list_loading, |d| {
                            d.child(
                                Icon::new(IconName::LoaderCircle)
                                    .size(px(12.))
                                    .with_animation(
                                        "git-branch-loading",
                                        Animation::new(Duration::from_secs(1)).repeat(),
                                        |i, t| i.transform(Transformation::rotate(percentage(t))),
                                    ),
                            )
                        })
                        .child(message),
                )
            },
        );
    popup(&nav.trigger, 360., false, card)
}
