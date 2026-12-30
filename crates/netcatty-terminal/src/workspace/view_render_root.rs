use super::*;

pub(super) struct WorkspaceComposePanel {
    pub(super) terminal: Entity<TerminalView>,
    pub(super) _subscriptions: Vec<gpui_kit::Subscription>,
}

impl Render for WorkspaceComposePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().debug_selector(|| "workspace-compose-panel".into())
            .w_full().flex_shrink_0().flex().flex_col()
            .children(self.terminal.update(cx, |view,cx| view.render_compose_controls(window, cx)))
    }
}

impl Render for SplitWorkspaceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.wake(cx);
        if let Some(style) = cx.try_global::<WorkspaceFocusStyle>().copied() {
            if self.focus_style != style {
                self.focus_style = style;
                self.sync_pane_dimming(cx);
            }
        }
        if self.active_sidebar_drag.is_none() {
            if let Some(width) = cx.try_global::<FocusSidebarWidth>() {
                self.focus_sidebar_width = width.0;
            }
        }
        if self.pending_restore_keyboard_focus && window.is_window_active() {
            self.pending_restore_keyboard_focus = false;
            self.focus_active_pane(window, cx);
        }
        if let Some(old) = self.closed_pane_focus.take() {
            if old.contains_focused(window, cx) || window.focused(cx).is_none() {
                self.focus_active_pane(window, cx);
            }
        }
        if self.view_mode == WorkspaceViewMode::Focus {
            if self.sidebar_search.is_none() {
                let field = cx.new(|cx| InputState::new(window, cx).placeholder("Search terminals..."));
                let changes = cx.subscribe(&field, |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                });
                self.sidebar_search = Some((field, changes));
            }
        } else if self.sidebar_search.take().is_some() {
            self.row_focus.clear();
            self.sidebar_scroll = gpui_kit::ScrollHandle::new();
        }
        let panes = self.render_panes(window, cx);
        let focus = self.focused_session_id.clone();
        let terminal = self.panes.get(&focus).cloned();
        // Explicit workspaces own the composer even after a detach leaves
        // one pane. TerminalView suppresses its own bar for these sessions.
        if !terminal.as_ref().is_some_and(|v| v.read(cx).session.read(cx).workspace_compose) {
            self.compose_panel = None;
            return panes;
        }
        let terminal = terminal.expect("focused terminal checked");
        if self.compose_panel.as_ref().is_none_or(|(id, _)| id != &focus) {
            if let Some((_, old_panel)) = &self.compose_panel {
                let previous = old_panel.read(cx).terminal.clone();
                previous.update(cx, |v,cx| v.hand_off_workspace_draft(&terminal,window,cx));
            }
            let panel = cx.new(|cx| {
                let session = terminal.read(cx).session.clone();
                WorkspaceComposePanel {
                    terminal: terminal.clone(),
                    _subscriptions: vec![
                        cx.observe(&terminal, |_,_,cx| cx.notify()),
                        cx.observe(&session, |_,_,cx| cx.notify()),
                    ],
                }
            });
            self.compose_panel = Some((focus, panel));
        }
        let panel = self.compose_panel.as_ref().unwrap().1.clone();
        let move_view = terminal.clone();
        let up_view = terminal.clone();
        div().id("workspace-with-composer").debug_selector(||"workspace-with-composer".into())
            .relative().size_full().min_h_0().min_w_0().flex().flex_col().overflow_hidden()
            .on_mouse_move(move |e,_,cx| {move_view.update(cx,|v,cx| v.workspace_compose_drag(e.position.y,cx));})
            .on_mouse_up(MouseButton::Left,move |e,w,cx| {up_view.update(cx,|v,cx| v.finish_workspace_compose_drag(e,w,cx));})
            .on_mouse_up_out(MouseButton::Left,move |e,w,cx| {terminal.update(cx,|v,cx| v.finish_workspace_compose_drag(e,w,cx));})
            .child(div().debug_selector(|| "workspace-panes-region".into()).flex_1().min_h_0().min_w_0().child(panes)).child(panel).into_any_element()
    }
}

impl SplitWorkspaceView {
    /// Window-level pointer watchers for the duration of a drag. GPUI only accepts
    /// `Window::on_mouse_event` from the paint phase, so both listeners are registered from a
    /// canvas child that paints nothing.
    pub(super) fn window_exit_watchers(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.entity().downgrade();
        gpui_kit::canvas(|_, _, _| (), move |_bounds, _state, window, _cx| {
            // X11 keeps sending motion to the window a button was pressed in, with positions
            // outside its viewport; element handlers never see those, a window listener does.
            window.on_mouse_event({
                let weak = weak.clone();
                move |event: &MouseMoveEvent, phase, window, cx: &mut gpui_kit::App| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let size = window.viewport_size();
                    let p = event.position;
                    if p.x < px(0.0) || p.y < px(0.0) || p.x >= size.width || p.y >= size.height {
                        let _ = weak.update(cx, |ws, cx| ws.handle_pointer_left_window(cx));
                    } else {
                        // The magnification backdrop occludes the workspace's normal
                        // move listener. Keep the visible pane's tab drag alive above it.
                        let _ = weak.update(cx, |ws, cx| {
                            if ws.active_pane_drag.is_some() && ws.magnified_session_id.is_some() {
                                ws.handle_mouse_move(event, window, cx);
                            }
                        });
                    }
                }
            });
            // Platforms that report the exit itself (and a leave without a pressed button).
            window.on_mouse_event(move |_: &MouseExitEvent, phase, _window, cx: &mut gpui_kit::App| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                let _ = weak.update(cx, |ws, cx| ws.handle_pointer_left_window(cx));
            });
        })
        .absolute()
        .top_0()
        .left_0()
        .size(px(1.0))
    }

    pub(super) fn render_empty_workspace(&self, cx: &Context<Self>) -> AnyElement {
        let messages = netcatty_ui::i18n::Messages::current(cx);
        let title = messages.text("terminal.layer.emptyWorkspace");
        let hint = messages.text("terminal.layer.emptyWorkspaceHint");
        let add = messages.text("terminal.layer.addTerminal");
        let colors = &gpui_kit::component::Theme::global(cx).colors;
        let primary = colors.primary;
        div()
            .id("empty-workspace")
            .debug_selector(|| "empty-workspace".into())
            .role(gpui_kit::Role::Group)
            .flex_1().min_w_0().h_full().p(px(24.)).flex().items_center().justify_center()
            .child(div().max_w(px(384.)).flex().flex_col().items_center().gap(px(12.)).text_center()
                .child(Icon::new(IconName::LayoutGrid).size(px(32.)).text_color(colors.muted_foreground.opacity(0.6)))
                .child(div().id("empty-workspace-title").role(gpui_kit::Role::Heading).aria_label(title)
                    .text_size(px(14.)).line_height(px(20.)).font_weight(gpui_kit::FontWeight::MEDIUM)
                    .text_color(colors.foreground).child(title))
                .child(div().id("empty-workspace-hint").role(gpui_kit::Role::Paragraph).aria_label(hint)
                    .text_size(px(14.)).line_height(px(20.)).text_color(colors.muted_foreground).child(hint))
                .child(self.add_terminal_button("empty-workspace-add", add)
                    .mt(px(4.)).h(px(40.)).px(px(16.)).gap(px(8.)).rounded(px(netcatty_ui::tokens::RADIUS_MD))
                    .flex().items_center().justify_center().bg(primary).text_color(colors.primary_foreground)
                    .text_size(px(14.)).font_weight(gpui_kit::FontWeight::MEDIUM).cursor_pointer()
                    .hover(move |s| s.bg(primary.opacity(0.9)))
                    .child(Icon::new(IconName::Plus).size(px(16.))).child(add)))
            .into_any_element()
    }

    pub(super) fn render_panes(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let colors = self.chrome_colors(cx);
        let multi = self.root.pane_count() > 1;

        let measured = self.workspace_bounds.clone();
        let mut root = div()
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_row()
            .bg(colors.surface_bg)
            .capture_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_move(cx.listener(Self::handle_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::handle_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::handle_mouse_up))
            .child(
                gpui_kit::canvas(move |bounds, _, _| measured.set(Some(bounds)), |_, _, _, _| {})
                    .absolute()
                    .inset_0()
                    .size_full(),
            );
        // While a drag is active, drop the hint and the ghost as soon as the pointer leaves the
        // window (Electron's hint is null outside the workspace and its ghost leaves with the
        // pointer). GPUI's element handlers stop at the window edge, so a pane or tab dragged out
        // of the window would keep its last hint and ghost until the release.
        if self.active_pane_drag.is_some() || self.external_drag_source.is_some() {
            root = root.child(self.window_exit_watchers(cx));
        }

        let owner = cx.entity().downgrade();
        for (sid, pane) in &self.panes {
            let zoom = ((multi || self.side_panel_visible) && self.view_mode == WorkspaceViewMode::Split)
                .then_some(self.magnified_session_id.as_ref() == Some(sid));
            let parent = (multi || self.side_panel_visible).then(|| owner.clone());
            let view = pane.read(cx);
            // Restored panes enter through from_layout without a split or focus event.
            let dimmed = self.should_dim_pane(sid, multi);
            if view.dimmed != dimmed || view.pane_magnified != zoom || view.pane_workspace != parent || view.show_close_button != multi {
                pane.update(cx, |v,cx| {
                    v.dimmed = dimmed;
                    v.pane_magnified = zoom;
                    v.pane_workspace = parent;
                    v.show_close_button = multi;
                    cx.notify();
                });
            }
        }

        if self.view_mode == WorkspaceViewMode::Focus {
            root = root.child(self.render_focus_sidebar(&colors, window, cx));
            if let Some(view) = self.panes.get(&self.focused_session_id) {
                let displayed = self.focused_session_id.clone();
                root = root.child(div().flex_1().min_w_0().h_full()
                    .capture_any_mouse_down(cx.listener(move |workspace, event: &MouseDownEvent, window, cx| {
                        // A click can arrive after a row selection but before GPUI replaces
                        // the old frame's hit targets. Keep it off the outgoing terminal.
                        if event.button == MouseButton::Left && workspace.focused_session_id != displayed {
                            workspace.focus_active_pane(window, cx);
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                    }))
                    .child(view.clone()));
            }
        }
        if self.panes.is_empty() {
            root = root.child(self.render_empty_workspace(cx));
        }
        if self.view_mode == WorkspaceViewMode::Focus {
            // The pointer target overlaps the sidebar edge while its sole visible border occupies one pixel.
            return root.child(div()
                .id("workspace-focus-sidebar-resizer")
                .absolute().top_0().left(px(self.focus_sidebar_width - 5.)).w(px(8.)).h_full()
                .occlude().cursor_col_resize()
                // The moving handle occludes the workspace under the pointer.
                // Forward small steps and lost-button events while still over it.
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                    if this.active_sidebar_drag.is_some() {
                        this.handle_mouse_move(event, window, cx);
                        cx.stop_propagation();
                    }
                }))
                .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    this.active_sidebar_drag = Some(ActiveSidebarDrag {
                        start_x: f32::from(event.position.x).round(),
                        initial_width: this.focus_sidebar_width,
                    });
                }))).into_any_element();
        }
        if self.panes.is_empty() {
            return root.into_any_element();
        }

        // Magnified pane: Electron keeps the other panes mounted under a `bg-background/55`
        // backdrop and floats the magnified pane 12px inside the workspace with an 8.4px radius
        // and its own 1px primary stroke (`position: fixed; z-index: 50`).
        if let Some(mag_id) = &self.magnified_session_id {
            if let Some(view) = self.panes.get(mag_id) {
                root = root.child(self.render_node_inner(&self.root, multi, &colors, Some(mag_id.as_str()), cx));
                root = root.child(
                    div()
                        .id("pane-magnification-backdrop")
                        .debug_selector(|| "pane-magnification-backdrop".into())
                        .absolute()
                        .inset_0()
                        .occlude()
                        .bg(colors.surface_bg.alpha(0.55)),
                );
                root = root.child(
                    div()
                        .id("pane-magnification-surface")
                        .debug_selector(|| "pane-magnification-surface".into())
                        .absolute()
                        .left(px(12.0))
                        .top(px(12.0))
                        .right(px(12.0))
                        .bottom(px(12.0))
                        .rounded(px(8.4))
                        .overflow_hidden()
                        .bg(colors.surface_bg)
                        // Electron's `pane-magnification-stroke`: 1px `hsl(var(--primary))`.
                        // Electron's computed `shadow-2xl` on the pane is clipped away by the
                        // pane's own `clip-path: inset(0 round 0.375rem)`, so the margin around
                        // the pane measures flat (241,244,248) and GPUI draws no shadow either.
                        .border_1()
                        .border_color(colors.accent)
                        .child(view.clone()),
                );
                if self.magnification_hint.is_some() {
                    let m = netcatty_ui::i18n::Messages::current(cx);
                    let mut label = format!("{}: {}",m.text("terminal.paneMagnification.hint"),m.text("terminal.layer.terminal"));
                    if let Some(shortcut) = cx.try_global::<PaneZoomShortcut>().filter(|s|!s.0.is_empty()) {
                        label.push_str(" · ");
                        label.push_str(&shortcut.0);
                    }
                    let id = mag_id.clone();
                    // Electron: `rounded border border-border/70 bg-background/90 px-2 py-1
                    // text-[10px] text-muted-foreground shadow-sm`. The fill is opaque here
                    // because GPUI paints the shadow under a translucent background, which
                    // darkens the hint body (Electron's 90% background over the pane
                    // background is the pane background itself). `text-[10px]` carries a 15px
                    // line height, so the hint is 25px tall.
                    root = root.child(div().id("pane-magnification-hint")
                        .debug_selector(||"pane-magnification-hint".into())
                        .role(gpui_kit::Role::Button).aria_label(m.text("terminal.paneMagnification.restore"))
                        .absolute().bottom(px(16.)).right(px(16.)).rounded(px(4.)).border_1()
                        .border_color(colors.border.alpha(0.7)).bg(colors.surface_bg).shadow_sm()
                        .px(px(8.)).py(px(4.)).text_size(px(10.)).line_height(px(15.)).text_color(colors.muted_fg).cursor_pointer()
                        .on_click(cx.listener(move |ws,_,_,cx|ws.set_pane_magnified(&id,false,cx))).child(label));
                }
                return root.into_any_element();
            }
        }

        let _ = hex_rgb(0x000000);
        let layout = self.layout_for_render();
        root = root.child(self.render_node(&layout, multi, &colors, cx));
        root = self.render_split_overlays(root, &layout, &colors, cx);
        root.into_any_element()
    }

    /// Workspace-level overlays: divider hit areas, the drag-to-split indicator and the
    /// pane drag ghost. Electron paints all three above the panes (`z-25` / `z-30`).
    pub(super) fn render_split_overlays(
        &self,
        root: gpui_kit::Div,
        layout: &SplitWorkspaceNode,
        colors: &TerminalChromeColors,
        cx: &Context<Self>,
    ) -> gpui_kit::Div {
        let Some(bounds) = self.workspace_bounds.get() else {
            return root;
        };
        let origin_x = f32::from(bounds.origin.x);
        let origin_y = f32::from(bounds.origin.y);
        let width = f32::from(bounds.size.width);
        let height = f32::from(bounds.size.height);
        let mut root = root;

        // Divider handles: 10px hit area centred on the boundary. Electron's 1px bar is centred
        // on the boundary too (`left-1/2 -translate-x-1/2`), so it covers the two columns `B-1`
        // and `B` at 50% each: both show `0.35 * border + 0.65 * background` (idle) and
        // `0.30 * primary + 0.70 * background` (hover), measured on evidence/qis66/*.png as
        // srgb(229,234,241) and srgb(170,201,239). The light theme paints those measured values
        // directly; other themes keep the same mix from their own tokens.
        if self.view_mode == WorkspaceViewMode::Split && self.magnified_session_id.is_none() {
            let theme = gpui_kit::component::Theme::global(cx).colors;
            let (idle, hover): (gpui_kit::Hsla, gpui_kit::Hsla) = if colors.surface_bg.l > 0.5 {
                (gpui_kit::rgb(0xE5EAF1).into(), gpui_kit::rgb(0xAAC9EF).into())
            } else {
                (theme.border.alpha(0.35), theme.primary.alpha(0.30))
            };
            for handle in layout.compute_split_handles() {
                let is_row = handle.direction == SplitDirection::Horizontal;
                let id = format!("{}-{}", handle.split_id, handle.index);
                let x = handle.rect.x * width;
                let y = handle.rect.y * height;
                let (left, top, w, h) = if is_row {
                    (x - 5.0, y, 10.0, handle.rect.h * height)
                } else {
                    (x, y - 5.0, handle.rect.w * width, 10.0)
                };
                let (first_left, first_top, second_left, second_top, line_w, line_h) = if is_row {
                    (4.0, 0.0, 5.0, 0.0, 1.0, h)
                } else {
                    (0.0, 4.0, 0.0, 5.0, w, 1.0)
                };
                let active = self.hovered_divider.as_deref() == Some(id.as_str())
                    || self
                        .active_split_drag
                        .as_ref()
                        .is_some_and(|drag| drag.split_id == handle.split_id && drag.index == handle.index);
                let split_id = handle.split_id.clone();
                let index = handle.index;
                let direction = handle.direction;
                let mut divider = div()
                    .id(SharedString::from(format!("workspace-split-divider-{id}")))
                    .debug_selector({
                        let id = id.clone();
                        move || format!("workspace-split-divider-{id}")
                    })
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(w))
                    .h(px(h))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.begin_split_drag(split_id.clone(), index, direction, event, window, cx);
                        }),
                    );
                divider = if is_row { divider.cursor_col_resize() } else { divider.cursor_row_resize() };
                let line_color = if active { hover } else { idle };
                root = root.child(
                    divider
                        .child(
                            div()
                                .absolute()
                                .left(px(first_left))
                                .top(px(first_top))
                                .w(px(line_w))
                                .h(px(line_h))
                                .bg(line_color),
                        )
                        .child(
                            div()
                                .absolute()
                                .left(px(second_left))
                                .top(px(second_top))
                                .w(px(line_w))
                                .h(px(line_h))
                                .bg(line_color),
                        ),
                );
            }
        }

        // Drop indicator: exactly half of the target pane on the hinted side
        // (Electron `bg-emerald-600/35 border border-emerald-400/70`, no rounding). The fill base
        // is nudged from emerald-600 (5,150,105) to (0,152,103) so that 35% over the terminal
        // background lands on Electron's measured srgb(157,212,197) under GPUI's premultiplied
        // rounding; the border (emerald-400 at 70% over the fill) then lands on srgb(47,212,161).
        if let Some(hint) = &self.drop_hint {
            if let Some((bx, by, bw, bh)) = self.pane_rect_px(&hint.target_session_id) {
                let (x, y, w, h) = match hint.position {
                    SplitDropPosition::Left => (bx, by, bw / 2.0, bh),
                    SplitDropPosition::Right => (bx + bw / 2.0, by, bw / 2.0, bh),
                    SplitDropPosition::Top => (bx, by, bw, bh / 2.0),
                    SplitDropPosition::Bottom => (bx, by + bh / 2.0, bw, bh / 2.0),
                };
                let target = (x - origin_x, y - origin_y, w, h);
                let from = self.indicator_slide_from(target);
                let indicator = div()
                    .id("workspace-drop-indicator")
                    .debug_selector(|| "workspace-drop-indicator".into())
                    .absolute()
                    .left(px(target.0))
                    .top(px(target.1))
                    .w(px(target.2))
                    .h(px(target.3))
                    .bg(gpui_kit::rgb(0x009867).alpha(0.35))
                    .border_1()
                    .border_color(gpui_kit::rgb(0x00D492).alpha(0.7));
                let element = match from {
                    Some(from) => {
                        let seq = self.indicator_anim_seq.get();
                        indicator
                            .with_animation(
                                SharedString::from(format!("workspace-drop-indicator-slide-{seq}")),
                                Animation::new(Duration::from_millis(150))
                                    .with_easing(cubic_bezier_easing(0.4, 0.0, 0.2, 1.0)),
                                move |div, delta| {
                                    let lerp = |a: f32, b: f32| a + (b - a) * delta;
                                    div.left(px(lerp(from.0, target.0)))
                                        .top(px(lerp(from.1, target.1)))
                                        .w(px(lerp(from.2, target.2)))
                                        .h(px(lerp(from.3, target.3)))
                                },
                            )
                            .into_any_element()
                    }
                    None => indicator.into_any_element(),
                };
                root = root.child(element);
            }
        } else {
            self.indicator_prev_rect.set(None);
            self.indicator_anim_from.set(None);
        }

        root
    }

    /// Rect a slide animation starts from when the indicator moved to `target`. Electron keeps
    /// the indicator mounted while the hint changes and lets `transition-all duration-150` move
    /// it; a hint that appears from nothing is inserted without a transition.
    pub(super) fn indicator_slide_from(&self, target: (f32, f32, f32, f32)) -> Option<(f32, f32, f32, f32)> {
        let prev = self.indicator_prev_rect.replace(Some(target));
        if prev == Some(target) {
            return self.indicator_anim_from.get();
        }
        let from = match prev {
            Some(prev) => {
                self.indicator_anim_seq.set(self.indicator_anim_seq.get() + 1);
                Some(prev)
            }
            None => None,
        };
        self.indicator_anim_from.set(from);
        from
    }
}

/// CSS `cubic-bezier(x1, y1, x2, y2)` timing function (Electron's `transition-all` default).
pub(super) fn cubic_bezier_easing(x1: f32, y1: f32, x2: f32, y2: f32) -> impl Fn(f32) -> f32 + 'static {
    move |x| {
        if x <= 0.0 {
            return 0.0;
        }
        if x >= 1.0 {
            return 1.0;
        }
        let cx = 3.0 * x1;
        let bx = 3.0 * (x2 - x1) - cx;
        let ax = 1.0 - cx - bx;
        let cy = 3.0 * y1;
        let by = 3.0 * (y2 - y1) - cy;
        let ay = 1.0 - cy - by;
        let sample = |t: f32, a: f32, b: f32, c: f32| ((a * t + b) * t + c) * t;
        let mut t = x;
        for _ in 0..8 {
            let error = sample(t, ax, bx, cx) - x;
            if error.abs() < 1e-4 {
                break;
            }
            let slope = (3.0 * ax * t + 2.0 * bx) * t + cx;
            if slope.abs() < 1e-6 {
                break;
            }
            t -= error / slope;
        }
        sample(t.clamp(0.0, 1.0), ay, by, cy)
    }
}

