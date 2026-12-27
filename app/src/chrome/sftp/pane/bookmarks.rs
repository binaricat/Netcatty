use gpui_kit::base::A11yDisabledExt as _;
use super::*;
use crate::chrome::sftp::state::{BookmarkMenu, SftpBookmark};
use BookmarkMenu::{Browse, Manage, Rename};

/// The selected bookmark uses a solid ribbon on both the trigger and the menu.
pub(in crate::chrome::sftp) fn selected_icon() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |bounds, _, window, _| {
            let pos = |x, y| bounds.origin + point(px(x), px(y));
            let mut path = PathBuilder::fill();
            path.move_to(pos(2., 1.5));
            for (x, y) in [
                (3., 0.5),
                (9., 0.5),
                (10., 1.5),
                (10., 11.5),
                (6., 9.),
                (2., 11.5),
            ] {
                path.line_to(pos(x, y));
            }
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, rgb(0xeab308));
            }
        },
    )
    .size(px(12.))
}

#[derive(Clone)]
struct BookmarkDrag {
    owner: EntityId,
    _preview: Option<std::rc::Rc<()>>,
    side: SftpPaneSide,
    id: String,
    global: bool,
    label: String,
    color: Hsla,
    background: Hsla,
}
impl Render for BookmarkDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(4.))
            .text_size(px(12.))
            .text_color(self.color)
            .bg(self.background)
            .child(self.label.clone())
    }
}

// The preview owns the marker, so dropping outside the menu also clears
// the source highlight without relying on a drop event in this window.
#[derive(IntoElement)]
struct DraggableBookmark {
    row: Stateful<Div>,
    payload: BookmarkDrag,
}

impl RenderOnce for DraggableBookmark {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = SharedString::from(format!(
            "sftp-drag-bookmark-{}-{}-{}",
            self.payload.side.id_prefix(), self.payload.global, self.payload.id,
        ));
        let source = window.use_keyed_state(key, cx, |_, _| std::rc::Weak::<()>::new());
        let dragging = cx.has_active_drag() && source.read(cx).upgrade().is_some();
        self.row
            .when(dragging, |row| row.opacity(0.6))
            .on_drag(self.payload, move |drag, _, _, cx| {
                let marker = std::rc::Rc::new(());
                source.update(cx, |weak, _| *weak = std::rc::Rc::downgrade(&marker));
                cx.new(|_| BookmarkDrag { _preview: Some(marker), ..drag.clone() })
            })
    }
}

pub(super) fn render_bookmarks_menu<V: 'static>(
    tokens: &NetcattyTokens,
    state: &SftpWorkspaceState,
    pane: &SftpPaneState,
    on_action: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &Context<V>,
) -> impl IntoElement {
    let side = pane.side;
    let p = side.id_prefix();
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let hover = tokens.foreground.alpha(0.08);
    let managing = matches!(state.bookmark_menu, Manage | Rename { .. });
    let button = |id: String, action: SftpAction| {
        let dispatch = on_action.clone();
        let removal = matches!(action, SftpAction::RequestDeleteBookmark { .. });
        let destructive = tokens.destructive;
        let ring = tokens.primary.alpha(0.5);
        let trigger = pane.active_tab().and_then(|tab| tab.bookmark_focus.get()).cloned();
        div()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || id.clone())
            .role(Role::Button)
            .focusable()
            .tab_index(0)
            .focus_visible(move |style| {
                let style = style.bg(hover).opacity(1.);
                if removal {
                    style.shadow(vec![BoxShadow::new(px(0.), px(0.), ring).spread_radius(px(1.)).inset()])
                } else {
                    style
                }
            })
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(4.))
            .px(px(5.))
            .h(px(28.))
            .rounded(px(4.))
            .cursor_pointer()
            .hover(move |s| {
                let s = s.bg(hover);
                if removal { s.text_color(destructive) } else { s }
            })
            .on_click(cx.listener(move |v, _, w, cx| {
                cx.stop_propagation();
                if matches!(action, SftpAction::RequestDeleteBookmark { .. }) {
                    if let Some(trigger) = &trigger {
                        trigger.focus(w, cx);
                    }
                }
                dispatch(v, action.clone(), w, cx);
            }))
    };
    let panel = div()
        .w(px(318.))
        .debug_selector(move || format!("sftp-bm-panel-{p}"))
        .flex()
        .flex_col()
        .text_size(px(12.))
        .text_color(tokens.foreground);
    let path = pane
        .active_tab()
        .map(|tab| tab.current_path.as_str())
        .unwrap_or("");
    let here = pane
        .bookmarks
        .iter()
        .filter(|b| b.path == path)
        .min_by_key(|b| b.global);
    let toggle = here.map_or(SftpAction::ToggleCurrentBookmark(side), |bookmark| {
        SftpAction::RequestDeleteBookmark { side, bookmark: bookmark.clone() }
    });
    let global = pane.bookmarks.iter().any(|b| b.path == path && b.global);
    let mut list = div()
        .id("sftp-bookmark-list")
        .max_h(px(256.))
        .when(!pane.bookmarks.is_empty(), |list| list.py(px(4.)).min_w(px(288.)))
        .overflow_y_scroll()
        .flex()
        .flex_col();
    if pane.bookmarks.is_empty() {
        list = list.child(
            div()
                .debug_selector(|| "sftp-bookmarks-empty".into())
                .p(px(12.))
                .text_center()
                .text_color(tokens.muted_foreground)
                .child(messages.text("sftp.bookmark.empty")),
        );
    }
    for (index, bm) in pane.bookmarks.iter().enumerate() {
        let id = bm.id.clone();
        let is_global = bm.global;
        // The same persisted id may occur in both lists. Keep GPUI focus
        // attached to the scoped bookmark when the list is reordered.
        let scope = if is_global { "global" } else { "location" };
        let group = SharedString::from(format!("sftp-bm-row-{p}-{scope}:{id}"));
        let mut row = div()
            .group(group.clone())
            .hover(|row| row.bg(tokens.secondary.alpha(0.6)))
            .id(group.clone())
            .debug_selector(move || format!("sftp-bm-item-{p}-{index}"))
            .flex()
            .flex_row()
            .items_start()
            .flex_shrink_0()
            .gap(px(4.))
            .px(px(8.))
            .py(px(6.))
            .when(
                index > 0 && pane.bookmarks[index - 1].global && !is_global,
                |row| row.mt(px(4.)).pt(px(8.)).border_t_1().border_color(tokens.border.opacity(0.6)),
            )
            .when(managing, |row| {
                row.child(
                    div().mt(px(4.)).cursor_grab().flex_shrink_0().child(
                        Icon::new(IconName::GripVertical).size(px(12.)).text_color(tokens.muted_foreground),
                    ),
                )
            })
            .when(is_global, |row| {
                row.child(
                    div().mt(px(4.)).flex_shrink_0().child(
                        Icon::new(IconName::Globe).size(px(10.)).text_color(tokens.primary),
                    ),
                )
            });
        let rename = match &state.bookmark_menu {
            Rename { global, id: editing, draft, edit } if *global == is_global && editing == &id => {
                Some((draft, *edit))
            }
            _ => None,
        };
        if let Some((draft, edit)) = rename {
            let change = on_action.clone();
            let enter = on_action.clone();
            let blur = on_action.clone();
            let blur_id = id.clone();
            let target = id.clone();
            let input = SftpBoundInput::new(
                format!("sftp.bookmark.{p}"),
                draft,
                messages.text("sftp.bookmark.rename"),
                &to_ui_tokens(tokens),
                cx,
                move |v, draft, w, cx| {
                    change(v, SftpAction::SetBookmarkDraft { edit, draft }, w, cx)
                },
            )
            .height(px(24.))
            .auto_focus(true)
            .select_on_open(edit)
            .on_blur(cx, move |v, label, w, cx| {
                blur(
                    v,
                    SftpAction::RenameBookmark {
                        edit,
                        side,
                        global: is_global,
                        bookmark_id: blur_id.clone(),
                        label,
                    },
                    w,
                    cx,
                )
            })
            .on_enter(cx, move |v, label, w, cx| {
                enter(
                    v,
                    SftpAction::RenameBookmark {
                        edit,
                        side,
                        global: is_global,
                        bookmark_id: target.clone(),
                        label,
                    },
                    w,
                    cx,
                )
            });
            row = row.child(
                div()
                    .debug_selector(move || format!("sftp-bm-editor-{p}-{index}"))
                    .flex_1()
                    .min_w_0()
                    .child(input),
            );
        } else {
            row = row.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().truncate().font_weight(FontWeight::MEDIUM).child(bm.label.clone()))
                    .child(
                        div()
                            .debug_selector(move || format!("sftp-bm-path-{p}-{index}"))
                            .w_full()
                            .min_w_0()
                            .whitespace_normal()
                            .font_family(MONO_FONT_FAMILY)
                            .text_size(px(10.))
                            .line_height(px(12.5))
                            .text_color(tokens.muted_foreground)
                            .child(bm.path.clone()),
                    ),
            );
        }
        let navigate = on_action.clone();
        let path = bm.path.clone();
        let mut payload = None;
        if managing {
            let dispatch = on_action.clone();
            let to_id = id.clone();
            let owner = cx.entity_id();
            payload = rename.is_none().then(|| BookmarkDrag {
                owner,
                _preview: None,
                side,
                id: id.clone(),
                global: is_global,
                label: bm.label.clone(),
                color: tokens.foreground,
                background: tokens.popover,
            });
            row = row
                .drag_over::<BookmarkDrag>(move |style, drag, _, _| {
                    if drag.owner == owner && drag.side == side && drag.global == is_global {
                        style.bg(hover)
                    } else {
                        style
                    }
                })
                .on_drop(cx.listener(move |v, drag: &BookmarkDrag, w, cx| {
                    cx.stop_propagation();
                    if drag.owner == owner && drag.side == side && drag.global == is_global && drag.id != to_id {
                        dispatch(
                            v,
                            SftpAction::ReorderBookmark {
                                side,
                                global: is_global,
                                from_id: drag.id.clone(),
                                to_id: to_id.clone(),
                            },
                            w,
                            cx,
                        );
                    }
                }));
            let to = |target: &SftpBookmark| SftpAction::ReorderBookmark {
                side,
                global: is_global,
                from_id: id.clone(),
                to_id: target.id.clone(),
            };
            for (step, key, icon) in [
                (-1, "up", IconName::ArrowUp),
                (1, "down", IconName::ArrowDown),
            ] {
                let label = messages.format(
                    if step < 0 { "sftp.bookmark.moveUp" } else { "sftp.bookmark.moveDown" },
                    &[("label", bm.label.as_str())],
                );
                let same_scope = |other: &&SftpBookmark| other.global == is_global;
                let neighbor = if step < 0 {
                    pane.bookmarks[..index].iter().rev().find(same_scope)
                } else {
                    pane.bookmarks[index + 1..].iter().find(same_scope)
                };
                if let Some(target) = neighbor {
                    row = row.child(
                        button(format!("sftp-bm-{key}-{p}-{index}"), to(target))
                            .aria_label(label)
                            .size(px(20.)).flex_shrink_0().text_color(tokens.muted_foreground)
                            .child(Icon::new(icon).size(px(10.))),
                    );
                } else {
                    row = row.child(
                        div()
                            .id(SharedString::from(format!("sftp-bm-disabled-{key}-{p}-{index}")))
                            .role(Role::Button)
                            .aria_label(label)
                            .size(px(20.)).flex_shrink_0().items_center()
                            .flex()
                            .justify_center()
                            .text_color(tokens.muted_foreground.alpha(0.5))
                            .child(Icon::new(icon).size(px(10.)))
                            .a11y_disabled(true),
                    );
                }
            }
            if rename.is_none() {
                row = row.child(
                    button(
                        format!("sftp-bm-rename-{p}-{index}"),
                        SftpAction::BookmarkMenu(Rename {
                            global: is_global,
                            id,
                            draft: bm.label.clone(),
                            edit: uuid::Uuid::new_v4(),
                        }),
                    )
                    .aria_label(messages.text("sftp.bookmark.rename"))
                    .size(px(20.)).flex_shrink_0().text_color(tokens.muted_foreground)
                    .child(Icon::new(IconName::Pencil).size(px(10.))),
                );
            }
        } else {
            row = row
                .tab_index(0)
                .role(Role::Button)
                .aria_label(format!("{} {}", bm.label, bm.path))
                .focus_visible(move |style| style.bg(hover))
                .cursor_pointer()
                .on_click(cx.listener(move |v, _, w, cx| {
                    navigate(
                        v,
                        SftpAction::NavigateBookmark {
                            side,
                            path: path.clone(),
                        },
                        w,
                        cx,
                    )
                }));
        }
        row = row.child(
                button(
                    format!("sftp-bm-del-{p}-{index}"),
                    SftpAction::RequestDeleteBookmark { side, bookmark: bm.clone() },
                )
                .text_color(tokens.muted_foreground)
                .aria_label(messages.text("sftp.bookmark.remove"))
                .size(px(20.)).flex_shrink_0()
                .when(!managing, |button| button.opacity(0.)
                    .group_hover(group, |s| s.opacity(1.)))
                .child(Icon::new(IconName::Trash).size(px(10.))),
        );
        list = if let Some(payload) = payload {
            list.child(DraggableBookmark { row, payload })
        } else {
            list.child(row)
        };
    }
    panel
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px(px(12.))
                .py(px(8.))
                .border_b_1()
                .border_color(tokens.border.alpha(0.4))
                .child(div().font_weight(FontWeight::MEDIUM).child(messages.text("sftp.bookmark.list")))
                .when(!pane.bookmarks.is_empty(), |header| header.child(
                    button(
                        format!("sftp-bm-manage-{p}"),
                        SftpAction::BookmarkMenu(if managing { Browse } else { Manage }),
                    )
                    .px(px(8.))
                    .h(px(24.))
                    .text_size(px(11.))
                    .child(messages.text(if managing {
                        "sftp.bookmark.done"
                    } else {
                        "sftp.bookmark.manage"
                    })),
                )),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(4.))
                .p(px(8.))
                .border_b_1()
                .border_color(tokens.border.alpha(0.4))
                .child(
                    button(format!("sftp-bm-toggle-{p}"), toggle)
                        .flex_1()
                        .justify_start()
                        .when(here.is_some(), |b| b.bg(tokens.secondary))
                        .when(here.is_some(), |b| b.child(selected_icon()))
                        .when(here.is_none(), |b| {
                            b.child(Icon::new(IconName::Bookmark).size(px(13.)))
                        })
                        .child(messages.text(if here.is_some() {
                            "sftp.bookmark.remove"
                        } else {
                            "sftp.bookmark.add"
                        })),
                )
                .when(!global && !path.is_empty(), |row| {
                    row.child(
                        button(
                            "add-global-sftp-bookmark".into(),
                            SftpAction::AddGlobalBookmark(side),
                        )
                        .tooltip(netcatty_ui::controls::nc_tooltip_builder(
                            messages.text("sftp.bookmark.addGlobalTooltip"),
                            to_ui_tokens(tokens),
                        ))
                        .px(px(8.)).flex_shrink_0()
                        .child(messages.text("sftp.bookmark.addGlobal")),
                    )
                }),
        )
        .child(list)
}
