//! Detached `EditorWindowPage`, `EditorWindowTabBar`, and `EditorWindowControls`
//! ported from official Netcatty:
//! - `components/editor/EditorWindowPage.tsx` (`sftp-031..sftp-052`)
//! - `components/editor/EditorWindowTabBar.tsx` (`sftp-053..sftp-061`)
//! - `application/state/editorWindowClient.ts` (`sftp-041`, `sftp-049`)

use std::collections::HashMap;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::dialogs::{UnsavedChoice, render_unsaved_changes_dialog};
use super::file_utils::is_code_file_name;
use super::{CodeEditorState, EditorAction, EditorChromeMode, EditorTab, EditorTabPlacement};
use crate::theme::NetcattyTokens;

/// Official `EditorWindowTabBar` height (`h-8` = 32px, `EditorWindowTabBar.tsx:28`).
pub const EDITOR_WINDOW_TAB_BAR_HEIGHT: f32 = 32.0;
/// Official `EditorWindowPage` titlebar height (`h-10` = 40px, `EditorWindowPage.tsx:320`).
pub const EDITOR_WINDOW_HEADER_HEIGHT: f32 = 40.0;
/// Official macOS traffic-light spacer (`w-[72px]`, `EditorWindowPage.tsx:321`).
pub const EDITOR_WINDOW_MAC_TRAFFIC_LIGHT_SPACER_W: f32 = 72.0;
/// Official debounce interval for `reportDetachedEditorDirty` (`150ms`, `EditorWindowPage.tsx:113`).
pub const DETACHED_DIRTY_REPORT_DEBOUNCE_MS: u64 = 150;

/// Platform helper matching `EditorWindowPage.tsx:31`.
pub const fn is_mac_platform() -> bool {
    cfg!(target_os = "macos")
}

/// Compute OS window title matching `EditorWindowTitle` (`EditorWindowPage.tsx:176-193`,
/// `EditorWindowPage.performance.test.ts:113,121,126`).
pub fn compute_editor_window_title(
    active_tab: Option<&EditorTab>,
    messages: netcatty_ui::i18n::Messages,
) -> String {
    match active_tab.filter(|tab| !tab.title.is_empty()) {
        Some(tab) => {
            if tab.is_dirty() {
                format!("* {}", tab.title)
            } else {
                tab.title.clone()
            }
        }
        None => messages.text("sftp.editor.windowTitle").into(),
    }
}

/// Compute tab display label with official middle-dot host disambiguation
/// (`EditorWindowTabBar.tsx:22-38`, `sftp-054`).
pub fn format_editor_window_tab_label(tab: &EditorTab, duplicate_count: usize) -> String {
    if duplicate_count > 1 {
        let host = if tab.host_label.is_empty() {
            tab.host_id.as_str()
        } else {
            tab.host_label.as_str()
        };
        format!("{} \u{00B7} {}", tab.title, host)
    } else {
        tab.title.clone()
    }
}

/// Window-chrome control actions (`EditorWindowControls`, `EditorWindowPage.tsx:35-85`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorWindowControlAction {
    Minimize,
    ToggleMaximize,
    CloseWindow,
}

/// Render official `EditorWindowTabBar` (`components/editor/EditorWindowTabBar.tsx:16-84`):
/// - Horizontally scrollable container `h-8 min-w-0 flex-1 items-end gap-0.5 overflow-x-auto px-1` (`sftp-055`)
/// - Tab button `h-7 min-w-[120px] max-w-[220px] rounded-t-md px-2.5 text-xs font-semibold` (`sftp-056`)
/// - Active `bg-background text-foreground`; inactive `text-muted-foreground hover:bg-muted/60 hover:text-foreground` (`sftp-056`)
/// - `FileCode`/`FileText` 13px icon via `CODE_EXTENSIONS_RE` inheriting tab foreground (`sftp-053`, `sftp-057`)
/// - Inline primary dirty dot `●` before filename (`sftp-058`)
/// - Middle-dot ` · hostLabel` duplicate disambiguation (`sftp-054`)
/// - Close button (`X 11px`) `rounded-full p-0.5` hover-revealed via group hover (`sftp-059`)
pub fn render_editor_window_tab_bar<V: 'static>(
    tokens: &NetcattyTokens,
    tabs: &[&EditorTab],
    active_tab_id: Option<&str>,
    on_action: impl Fn(&mut V, EditorAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover_bg = tokens.muted.alpha(0.6);
    let destructive = tokens.destructive;

    let mut title_counts: HashMap<&str, usize> = HashMap::new();
    for tab in tabs {
        *title_counts.entry(tab.title.as_str()).or_insert(0) += 1;
    }

    div()
        .id("editor-window-tab-bar")
        .debug_selector(|| "editor-window-tab-bar".into())
        .flex_1()
        .min_w_0()
        .h(px(EDITOR_WINDOW_TAB_BAR_HEIGHT))
        .px(px(4.0))
        .flex()
        .flex_row()
        .items_end()
        .gap(px(2.0))
        .overflow_x_scroll()
        .children(tabs.iter().enumerate().map(|(index, tab)| {
            let is_active = active_tab_id == Some(tab.id.as_str());
            let dup_count = title_counts.get(tab.title.as_str()).copied().unwrap_or(1);
            let label = format_editor_window_tab_label(tab, dup_count);
            let is_code = is_code_file_name(&tab.title);
            let is_dirty = tab.is_dirty();
            let id_select = tab.id.clone();
            let id_close = tab.id.clone();
            let on_select = on_action.clone();
            let on_close = on_action.clone();
            let group_name = SharedString::from(format!("editor-win-tab-grp-{}", tab.id));

            div()
                .id(SharedString::from(format!("editor-window-tab-{}", tab.id)))
                .debug_selector(move || format!("editor-window-tab-{index}"))
                .role(Role::Tab)
                .aria_label(label.clone())
                .aria_selected(is_active)
                .group(group_name.clone())
                .relative()
                .flex_shrink_0()
                .h(px(28.0))
                .min_w(px(120.0))
                .max_w(px(220.0))
                .px(px(10.0))
                .gap(px(6.0))
                .rounded_t(px(6.0))
                .flex()
                .flex_row()
                .items_center()
                .cursor_pointer()
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .when(is_active, |el| el.bg(tokens.background).text_color(fg))
                .when(!is_active, |el| {
                    el.text_color(muted)
                        .hover(move |s| s.bg(hover_bg).text_color(fg))
                })
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |view, _, window, cx| {
                    cx.stop_propagation();
                    on_select(
                        view,
                        EditorAction::SelectDetachedTab(id_select.clone()),
                        window,
                        cx,
                    );
                }))
                .child(
                    Icon::new(if is_code {
                        IconName::FileCode
                    } else {
                        IconName::FileText
                    })
                    .size(px(13.0))
                    .flex_shrink_0(),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .items_center()
                        .overflow_hidden()
                        .when(is_dirty, |el| {
                            el.child(
                                div()
                                    .mr(px(2.0))
                                    .flex_shrink_0()
                                    .text_color(tokens.primary)
                                    .child("\u{25CF}"),
                            )
                        })
                        .child(div().flex_1().min_w_0().truncate().child(label)),
                )
                // Hover-revealed close button (`rounded-full p-0.5 opacity-0 group-hover:opacity-100`, `sftp-059`)
                .child(
                    div()
                        .id(SharedString::from(format!(
                            "editor-window-tab-close-{}",
                            tab.id
                        )))
                        .debug_selector(move || format!("editor-window-tab-close-{index}"))
                        .role(Role::Button)
                        .aria_label(netcatty_ui::i18n::Messages::current(cx).text("common.close"))
                        .ml_auto()
                        .w(px(15.0))
                        .h(px(15.0))
                        .rounded_full()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .opacity(0.0)
                        .group_hover(group_name, |s| s.opacity(1.0))
                        .hover(move |s| s.bg(destructive.alpha(0.10)).text_color(destructive))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            cx.stop_propagation();
                            on_close(
                                view,
                                EditorAction::RequestCloseDetachedTab(id_close.clone()),
                                window,
                                cx,
                            );
                        }))
                        .child(Icon::new(IconName::X).size(px(11.0))),
                )
        }))
        // Keep native caption hit-testing on Windows in addition to the
        // pointer handling required by client-decorated windows.
        .child(
            div()
                .id("editor-window-drag-region")
                .flex_1()
                .h_full()
                .window_control_area(WindowControlArea::Drag),
        )
}

mod controls;
pub use controls::render_editor_window_controls;

/// Render the full detached `EditorWindowPage` (`components/editor/EditorWindowPage.tsx:317-366`):
/// - Header `h-10 border-b border-border/60` with macOS `72px` spacer (`sftp-046`), title, `EditorWindowTabBar`, and `EditorWindowControls` (`sftp-031`)
/// - Empty state (`sftp-047`) when 0 detached tabs exist
/// - Active detached tab hosted in `TextEditorPane` with `EditorChromeMode::Window` (with Dock button, `sftp-036`)
/// - Wraps its own `UnsavedChangesDialog` overlay when closing a dirty detached tab (`sftp-048`)
pub fn render_editor_window_page<V: 'static>(
    tokens: &NetcattyTokens,
    state: &CodeEditorState,
    is_mac: bool,
    window: &mut Window,
    on_action: impl Fn(&mut V, EditorAction, &mut Window, &mut Context<V>) + Clone + 'static,
    on_window_control: impl Fn(&mut V, EditorWindowControlAction, &mut Window, &mut Context<V>)
        + Clone
        + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let detached_tabs: Vec<&EditorTab> = state
        .tabs
        .iter()
        .filter(|t| t.placement == EditorTabPlacement::Window)
        .collect();
    let active_tab = state.active_detached_tab();
    let active_id = active_tab.map(|t| t.id.as_str());
    let prompt = state.detached_unsaved_prompt.pending.as_ref();
    let on_unsaved = on_action.clone();
    let cancel_prompt = on_action.clone();
    let is_window_maximized = window.is_maximized();
    let on_double_click = on_window_control.clone();
    // The press and first movement may straddle a render. Keep the gesture
    // scoped to this window and arm it only on the unoccupied titlebar.
    let drag = window.use_keyed_state("editor-window-drag", cx, |_, _| std::cell::Cell::new(false));
    let down = drag.clone();
    let up = drag.clone();
    let outside = drag.clone();

    div()
        .id("editor-window-page")
        .when(prompt.is_some(), |page| page.capture_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "escape" {
                window.prevent_default();
                cx.stop_propagation();
                cancel_prompt(view, EditorAction::ResolveDetachedUnsavedPrompt(UnsavedChoice::Cancel), window, cx);
            }
        })))
        .relative()
        .w_full()
        .h_full()
        .bg(tokens.background)
        .text_color(tokens.foreground)
        .flex()
        .flex_col()
        .overflow_hidden()
        // Header bar (`h-10 shrink-0 items-center border-b border-border/60`, `sftp-046`)
        .child(
            div()
                .id("editor-window-header")
                .debug_selector(|| "editor-window-header".into())
                .w_full()
                .h(px(EDITOR_WINDOW_HEADER_HEIGHT))
                .flex_shrink_0()
                .border_b_1()
                .border_color(tokens.border.alpha(0.6))
                .flex()
                .flex_row()
                .items_center()
                .on_mouse_down_out(move |_, _, cx| outside.read(cx).set(false))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    down.read(cx).set(!window.default_prevented());
                })
                .on_mouse_up(MouseButton::Left, move |_, _, cx| up.read(cx).set(false))
                .on_mouse_move(move |event, window, cx| {
                    if drag.read(cx).replace(false) && event.pressed_button == Some(MouseButton::Left) {
                        cx.stop_active_drag(window);
                        window.start_window_move();
                    }
                })
                .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
                    if event.click_count() == 2 {
                        if is_mac {
                            window.titlebar_double_click();
                        } else {
                            on_double_click(view, EditorWindowControlAction::ToggleMaximize, window, cx);
                        }
                    }
                }))
                .when(is_mac, |el| {
                    el.child(
                        div()
                            .debug_selector(|| "editor-traffic-space".into())
                            .w(px(EDITOR_WINDOW_MAC_TRAFFIC_LIGHT_SPACER_W))
                            .h_full()
                            .flex_shrink_0(),
                    )
                })
                .child(
                    div()
                        .id("editor-window-title")
                        .debug_selector(|| "editor-window-title".into())
                        .px(px(12.0))
                        .text_size(px(12.0))
                        .line_height(px(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.muted_foreground)
                        .flex_shrink_0()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(netcatty_ui::i18n::Messages::current(cx).text("sftp.editor.windowTitle")),
                )
                .child(render_editor_window_tab_bar(
                    tokens,
                    &detached_tabs,
                    active_id,
                    on_action.clone(),
                    cx,
                ))
                .child(render_editor_window_controls(
                    tokens,
                    is_mac,
                    is_window_maximized,
                    on_window_control,
                    cx,
                )),
        )
        // Body (`relative min-h-0 flex-1`, `sftp-032`, `sftp-036`, `sftp-047`)
        .child(
            div()
                .id("editor-window-body")
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .overflow_hidden()
                .when_some(active_tab, |el, tab| {
                    el.child(super::render_editor_pane_for_tab(
                        tokens,
                        state,
                        tab,
                        EditorChromeMode::Window,
                        on_action.clone(),
                        cx,
                    ))
                })
                .when(detached_tabs.is_empty(), |el| {
                    el.items_center().justify_center().child(
                        div()
                            .text_size(px(14.0))
                            .text_color(tokens.muted_foreground)
                            .child(netcatty_ui::i18n::Messages::current(cx).text("sftp.editor.windowEmpty")),
                    )
                }),
        )
        // Detached window UnsavedChangesDialog (`sftp-048`)
        .when_some(prompt, |el, prompt| {
            el.child(render_unsaved_changes_dialog(
                tokens,
                prompt,
                move |view, choice, window, cx| {
                    on_unsaved(
                        view,
                        EditorAction::ResolveDetachedUnsavedPrompt(choice),
                        window,
                        cx,
                    );
                },
                cx,
            ))
        })
}
