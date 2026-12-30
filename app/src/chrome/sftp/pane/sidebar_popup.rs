use super::super::state::BookmarkMenu;
use super::*;

pub(in crate::chrome::sftp) fn sidebar_popup<V: 'static>(
    tokens: &NetcattyTokens,
    state: &SftpWorkspaceState,
    bookmarks_open: bool,
    nested: bool,
    trigger: netcatty_ui::overlay::MenuTriggerBounds,
    dispatch: impl Fn(&mut V, SftpAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let pane = &state.sidebar;
    let body = if bookmarks_open {
        bookmarks::render_bookmarks_menu(tokens, state, pane, dispatch.clone(), cx)
            .into_any_element()
    } else {
        render_encoding_menu(tokens, pane, false, dispatch.clone(), cx).into_any_element()
    };
    let outside = dispatch.clone();
    let renaming = bookmarks_open && matches!(state.bookmark_menu, BookmarkMenu::Rename { .. });
    let composing = move |window: &Window, cx: &App| {
        renaming
            && crate::ui_bridge::UiInputRegistry::input(
                window.window_handle().window_id(),
                "sftp.bookmark.sidebar",
                cx,
            )
            .is_some_and(|input| input.read(cx).is_composing())
    };
    super::super::register_input_dismiss_binding(cx);
    let escape = move |v: &mut V, w: &mut Window, cx: &mut Context<V>| {
        cx.stop_propagation();
        if !composing(w, cx) {
            let action = if renaming {
                SftpAction::BookmarkMenu(BookmarkMenu::Manage)
            } else if nested {
                SftpAction::TogglePopover(SftpPopover::More(SftpPaneSide::Sidebar))
            } else {
                SftpAction::ClosePopover
            };
            dispatch(v, action, w, cx);
        }
    };
    let input_escape = escape.clone();
    let panel = div()
        .id("sftp-sidebar-popup")
        .occlude()
        .key_context("SftpDismissible")
        .capture_action(move |_: &gpui_kit::component::input::Enter, w, cx| {
            if composing(w, cx) {
                cx.stop_propagation();
            }
        })
        .capture_action(move |_: &gpui_kit::component::input::Escape, w, cx| {
            if composing(w, cx) {
                cx.stop_propagation();
            }
        })
        .on_action(
            cx.listener(move |v, _: &super::super::DismissSftpInputOverlay, w, cx| {
                input_escape(v, w, cx)
            }),
        )
        .on_key_down(cx.listener(move |v, ev: &KeyDownEvent, w, cx| {
            if ev.keystroke.key == "escape" {
                escape(v, w, cx);
            }
        }))
        .on_mouse_down_out(cx.listener(move |v, ev: &MouseDownEvent, w, cx| {
            if !trigger
                .bounds()
                .is_some_and(|bounds| bounds.contains(&ev.position))
            {
                outside(v, SftpAction::ClosePopover, w, cx);
            }
        }))
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(
            NcPopover::new("sftp-popover-card-sidebar", &to_ui_tokens(tokens))
                .non_deferred()
                .p(if bookmarks_open { 0. } else { 4. })
                .child(body),
        );
    SidebarPopup(panel).into_any_element()
}

// Focus once per open, never on each render while typing a bookmark name.
#[derive(IntoElement)]
struct SidebarPopup(Stateful<Div>);

impl RenderOnce for SidebarPopup {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = window.use_keyed_state("sftp-sidebar-popup-focus", cx, |window, cx| {
            let handle = cx.focus_handle();
            handle.focus(window, cx);
            handle
        });
        self.0.track_focus(focus.read(cx))
    }
}
