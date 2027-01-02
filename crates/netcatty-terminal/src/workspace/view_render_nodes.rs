use super::*;

impl SplitWorkspaceView {
    pub(super) fn render_node(
        &self,
        node: &SplitWorkspaceNode,
        multi_pane: bool,
        colors: &TerminalChromeColors,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.render_node_inner(node, multi_pane, colors, None, cx)
    }

    /// `skip` leaves one pane's slot empty; the magnified pane is painted separately on top of
    /// the backdrop, so its own slot underneath must not mount the same terminal view twice.
    pub(super) fn render_node_inner(
        &self,
        node: &SplitWorkspaceNode,
        multi_pane: bool,
        colors: &TerminalChromeColors,
        skip: Option<&str>,
        cx: &Context<Self>,
    ) -> AnyElement {
        match node {
            SplitWorkspaceNode::Pane { session_id, .. } => {
                if skip == Some(session_id.as_str()) {
                    return div().size_full().min_w_0().min_h_0().into_any_element();
                }
                let is_focused = *session_id == self.focused_session_id;
                let show_border = multi_pane
                    && self.focus_style == WorkspaceFocusStyle::Border
                    && is_focused
                    && self.magnified_session_id.is_none();
                let focus_id = session_id.clone();
                let debug_id = session_id.clone();
                let mut container = div()
                    .debug_selector(move || format!("workspace-terminal-pane-{debug_id}"))
                    .relative()
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .capture_any_mouse_down(cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        // A press can hit the old split before the backdrop is painted.
                        if this.magnified_session_id.as_ref().is_some_and(|id| id != &focus_id) {
                            window.prevent_default();
                            cx.stop_propagation();
                            return;
                        }
                        if !matches!(event.button, MouseButton::Left | MouseButton::Right | MouseButton::Middle) {
                            return;
                        }
                        this.set_focused(focus_id.clone(), cx);
                    }));


                if let Some(view) = self.panes.get(session_id) {
                    container = container.child(view.clone());
                }

                if multi_pane {
                    let edges = workspace_pane_edges(&self.root, session_id);
                    let marker = session_id.clone();
                    if edges.left && edges.bottom {
                        let id = marker.clone();
                        container = container.child(div()
                            .id(SharedString::from(format!("workspace-corner-bl-{id}")))
                            .debug_selector(move || format!("workspace-corner-bl-{id}"))
                            .absolute().size(px(0.)));
                    }
                    if edges.right && edges.bottom {
                        let id = marker.clone();
                        container = container.child(div()
                            .id(SharedString::from(format!("workspace-corner-br-{id}")))
                            .debug_selector(move || format!("workspace-corner-br-{id}"))
                            .absolute().size(px(0.)));
                    }
                    if show_border {
                        let id = session_id.clone();
                        let radii = cx
                            .try_global::<WorkspaceCornerRadii>()
                            .copied()
                            .unwrap_or_default();
                        let corners = focus_border_corners(edges, radii);
                        container = container.child(div().absolute().inset_0()
                            .debug_selector(move ||format!("workspace-focus-border-{id}"))
                            .child(gpui_kit::canvas(|_,_,_| (), {
                                let accent = colors.accent;
                                move |bounds,_,window,_| {
                                    window.paint_quad(gpui_kit::outline(bounds,accent,gpui_kit::BorderStyle::Solid).corner_radii(corners));
                                }
                            }).size_full()));
                    }
                }

                container.into_any_element()
            }
            SplitWorkspaceNode::Split {
                direction,
                children,
                sizes,
                ..
            } => {
                let is_row = *direction == SplitDirection::Horizontal;
                let mut container = if is_row {
                    div().size_full().min_w_0().min_h_0().flex().flex_row()
                } else {
                    div().size_full().min_w_0().min_h_0().flex().flex_col()
                };

                let share = super::tree_ops::split_share(sizes, children.len());

                for (idx, child) in children.iter().enumerate() {
                    let frac = share(idx);
                    let slot = if is_row {
                        div()
                            .h_full()
                            .w(relative(frac))
                            .min_w_0()
                            .min_h_0()
                            .overflow_hidden()
                            .child(self.render_node_inner(child, multi_pane, colors, skip, cx))
                    } else {
                        div()
                            .w_full()
                            .h(relative(frac))
                            .min_w_0()
                            .min_h_0()
                            .overflow_hidden()
                            .child(self.render_node_inner(child, multi_pane, colors, skip, cx))
                    };
                    container = container.child(slot);
                }

                container.into_any_element()
            }
        }
    }

    pub fn resolved_focus_session_order(&self) -> Vec<String> {
        let live = self.root.collect_session_ids();
        if self.focus_session_order.is_empty() {
            return live;
        }
        let mut remaining: HashSet<_> = live.iter().collect();
        let mut ordered = Vec::with_capacity(live.len());
        for sid in self.focus_session_order.iter().chain(&live) {
            if remaining.remove(sid) {
                ordered.push(sid.clone());
            }
        }
        ordered
    }

    pub(super) fn add_terminal_button(&self, id: &'static str, label: &'static str) -> gpui_kit::Stateful<gpui_kit::Div> {
        let workspace_id = self.workspace_id.clone();
        div().id(id).role(gpui_kit::Role::Button).aria_label(label)
            .focusable().tab_index(0)
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                window.dispatch_action(Box::new(RequestAppendSession { workspace_id: workspace_id.clone() }), cx);
            })
    }

    pub fn start_row_rename(&mut self, sid: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.panes.get(sid) else { return };
        let session = pane.read(cx).session.read(cx);
        let initial = session.custom_name.as_ref().unwrap_or(&session.label).clone();
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            input.set_value(initial, window, cx);
            input
        });
        let events = cx.subscribe_in(&input, window, |this, field, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur)
                && this.row_rename.as_ref().is_some_and(|edit| edit.input == *field)
            {
                this.finish_row_rename(true, cx);
            }
        });
        self.row_rename = Some(FocusRowRename {
            session_id: sid.to_owned(),
            input: input.clone(),
            _events: events,
        });
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        cx.notify();
    }

    pub(super) fn finish_row_rename(&mut self, commit: bool, cx: &mut Context<Self>) {
        let Some(edit) = self.row_rename.take() else { return };
        if let Some(pane) = self.panes.get(&edit.session_id).filter(|_| commit) {
            let raw = edit.input.read(cx).value();
            let name = raw.trim();
            if !name.is_empty() {
                pane.read(cx).session.clone().update(cx, |session, cx| {
                    session.custom_name = Some(name.to_owned());
                    session.label = name.to_owned();
                    cx.notify();
                });
            }
        }
        cx.notify();
    }

    pub(super) fn open_focus_row_menu(&mut self, sid: &str, anchor: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.set_focused(sid.to_owned(), cx);
        if let Some(row) = self.row_focus.get(sid) {
            row.handle.focus(window, cx);
        }
        window.prevent_default();
        cx.stop_propagation();
        if let Some(open) = self.on_focus_row_menu.clone() {
            let sid = sid.to_owned();
            window.defer(cx, move |w, cx| open(sid, anchor, w, cx));
        }
    }

    pub(super) fn render_focus_sidebar(
        &mut self,
        colors: &TerminalChromeColors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let workspace_id = self.workspace_id.clone();
        let chrome_sizing = netcatty_ui::chrome_sizing::GlobalUiChromeSizing::current(cx);
        let focus_title_px = chrome_sizing.focus_row_title_size();
        let focus_subtitle_px = chrome_sizing.focus_row_subtitle_size();
        let focus_icon_px = chrome_sizing.focus_row_icon_size();
        let muted = crate::themes::mix_srgb_hsla(colors.surface_fg, colors.surface_bg, 0.55);
        let separator = crate::themes::mix_srgb_hsla(colors.surface_fg, colors.surface_bg, 0.10);
        let unselected = crate::themes::mix_srgb_hsla(colors.surface_fg, colors.surface_bg, 0.75);
        let add_label = netcatty_ui::i18n::Messages::current(cx).text("terminal.layer.addTerminal");
        let split_label = netcatty_ui::i18n::Messages::current(cx).text("terminal.layer.switchToSplitView");
        let (search, _) = self.sidebar_search.as_ref().expect("focus sidebar mounted");
        let query = search.read(cx).value().trim().to_lowercase();
        if !cx.has_active_drag() {
            self.row_drag_preview = None;
        }
        let session_ids = self.resolved_focus_session_order();
        self.row_focus.retain(|id, _| self.panes.contains_key(id));
        let mut row_bounds = Vec::with_capacity(session_ids.len());
        let mut list = div()
            .id("workspace-focus-sessions")
            .track_scroll(&self.sidebar_scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .p(px(8.0));

        for sid in session_ids {
            let is_active = sid == self.focused_session_id;
            let Some(pane) = self.panes.get(&sid) else { continue };
            let session = pane.read(cx).session.read(cx);
            let label = session.tab_title(cx);
            let target = session.network_target.as_ref();
            if !query.is_empty() && ![
                Some(session.label.as_str()),
                session.custom_name.as_deref(), session.dynamic_title(),
                (session.protocol == "local").then_some("local"),
                (session.protocol == "serial").then_some(session.connection_address.as_str()),
                target.map(|t| t.username.as_str()),
                target.map(|t| t.hostname.as_str()).or(Some(session.address.as_str())),
            ].into_iter().flatten().any(|field| field.to_lowercase().contains(&query)) {
                continue;
            }
            let address = session.network_target.as_ref().map(|target| {
                format!("{}@{}", target.username, target.hostname)
            }).unwrap_or_else(|| match session.protocol.as_str() {
                "local" => format!("local@{}", session.address),
                "serial" => format!("@{}", session.connection_address),
                _ => session.address.clone(),
            });
            // TerminalFocusSidebar uses Tailwind 4 emerald/amber/red-500
            // independently of the active terminal theme and topbar palette.
            let dot = match session.display_status() {
                crate::SessionStatus::Connected => hex_rgb(0x00bc7d),
                crate::SessionStatus::Connecting | crate::SessionStatus::Reconnecting => hex_rgb(0xfe9a00),
                _ => hex_rgb(0xfb2c36),
            };
            // Local sessions have a synthesized host in TerminalFocusSidebar.
            let avatar = if session.host_id.is_some() || session.protocol == "local" {
                let avatar_px = chrome_sizing.focus_row_avatar_size().round() as u16;
                crate::distro_avatar::render_host_distro_badge_with_override(
                    session.manual_distro.as_deref().or(session.distro.as_deref()),
                    Some(&session.protocol), session.avatar_override.clone(),
                    crate::distro_avatar::AvatarSize::Custom(avatar_px),
                ).into_any_element()
            } else {
                Icon::new(IconName::Server).size(px(focus_icon_px)).text_color(muted).into_any_element()
            };
            let editing = self.row_rename.as_ref().filter(|edit| edit.session_id == sid);
            let rename_id = sid.clone();
            let details = if let Some(edit) = editing {
                div().flex_1().min_w_0().child(Input::new(&edit.input)
                    .appearance(false).bordered(false).p_0().h(px((focus_title_px + 8.0).max(20.0))).w_full().text_size(px(focus_title_px)))
            } else {
                div().min_w_0().flex_1().flex().flex_col()
                    .child(div().id(SharedString::from(format!("focus-row-title-{sid}")))
                        .text_size(px(focus_title_px)).line_height(px((focus_title_px + 4.0).round())).truncate()
                        .font_weight(if is_active { gpui_kit::FontWeight::SEMIBOLD } else { gpui_kit::FontWeight::MEDIUM })
                        .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            if event.click_count == 2 {
                                cx.stop_propagation();
                                this.start_row_rename(&rename_id, window, cx);
                            }
                        }))
                        .child(label.clone()))
                    .child(div().mt(px(2.)).text_size(px(focus_subtitle_px)).line_height(px((focus_subtitle_px + 6.0).round())).text_color(muted)
                        .truncate().child(address))
            };
            let payload = FocusRowDrag {
                workspace_id: workspace_id.clone(),
                session_id: sid.clone(),
                label: label.clone(),
            };
            let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
            row_bounds.push((sid.clone(), bounds.clone()));
            let measured = bounds.clone();
            let foreground = colors.surface_fg;
            let key_sid = sid.clone();
            let menu_sid = sid.clone();
            let preview = self.row_drag_preview.as_ref();
            let key_bounds = bounds.clone();
            let row_focus = self.row_focus.entry(sid.clone()).or_insert_with(|| {
                let handle = cx.focus_handle().tab_stop(true);
                let index = Rc::new(Cell::new(0));
                let current = index.clone();
                let focus = cx.on_focus(&handle, window, move |this, _, cx| {
                    this.sidebar_scroll.scroll_to_item(current.get());
                    cx.notify();
                });
                FocusRow { handle, index, _focus: focus }
            });
            // Filtering and drag sorting can change this row's visible index.
            row_focus.index.set(row_bounds.len() - 1);
            let handle = row_focus.handle.clone();
            let is_editing = editing.is_some();
            let hover = colors.surface_fg.opacity(if is_active { 0.15 } else { 0.10 });
            let mut row = div()
                .id(SharedString::from(format!("focus-session-{sid}")))
                .debug_selector({let sid=sid.clone();move||format!("focus-session-{sid}")})
                .role(gpui_kit::Role::Button)
                .aria_label(label.clone())
                .relative()
                .track_focus(&handle).tab_index(0)
                .focus_visible(move |style| style.shadow(vec![
                    gpui_kit::BoxShadow::new(px(0.), px(0.), foreground.opacity(0.65)).spread_radius(px(1.)),
                ]))
                .flex_shrink_0().py(px(6.)).gap(px(8.))
                .px(px(8.0))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .text_xs()
                .text_color(if is_active {
                    colors.surface_fg
                } else {
                    unselected
                })
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .on_mouse_down(MouseButton::Right, cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.open_focus_row_menu(&menu_sid, event.position, window, cx);
                }))
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    if is_editing {
                        // InputState handles ordinary Enter via PressEnter. Other
                        // chords (e.g. Alt+Enter) bubble to the row. Avoid consuming
                        // an IME candidate confirmation or acting on a stale editor.
                        let key = event.keystroke.key.as_str();
                        if matches!(key, "enter" | "escape") && this.row_rename.as_ref().is_some_and(|edit| {
                            edit.session_id == key_sid && !edit.input.read(cx).is_composing()
                        }) {
                            cx.stop_propagation();
                            window.prevent_default();
                            this.finish_row_rename(key == "enter", cx);
                        }
                        return;
                    }
                    if netcatty_ui::overlay::is_context_menu_key(&event.keystroke) {
                        if let Some(rect) = key_bounds.get() {
                            this.open_focus_row_menu(&key_sid, rect.center(), window, cx);
                        }
                    } else if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        cx.stop_propagation();
                        window.prevent_default();
                        this.set_focused(key_sid.clone(), cx);
                        this.focus_active_pane(window, cx);
                    }
                }))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.row_rename.as_ref().is_some_and(|edit| edit.session_id == sid) { return; }
                    this.set_focused(sid.clone(), cx);
                    this.focus_active_pane(window, cx);
                }))
                .child(gpui_kit::canvas(move |rect, _, _| measured.set(Some(rect)), |_, _, _, _| {})
                    .absolute().inset_0().size_full())
                .child(div().relative().flex_shrink_0().size(px(24.)).flex().items_center().justify_center()
                    .child(avatar)
                    .child(div().absolute().bottom_0().right_0().size(px(5.)).rounded_full().bg(dot)))
                .child(details);
            if let Some(preview) = preview {
                if preview.source == payload.session_id {
                    row = row.opacity(0.5);
                } else if preview.target == payload.session_id {
                    // Inset line, never a border that could move the next row.
                    let line = div().absolute().left_0().right_0().h(px(2.)).bg(foreground)
                        .debug_selector(|| "focus-row-drop-line".into());
                    row = row.child(if preview.after { line.bottom_0() } else { line.top_0() });
                }
            }
            if !is_editing {
                row = row.on_drag(payload, |drag, _, _, cx| cx.new(|_| drag.clone()));
            }
            if is_active {
                row = row.bg(colors.surface_fg.opacity(0.10));
            }
            list = list.child(row);
        }
        let row_bounds = Rc::new(row_bounds);
        let hovered = row_bounds.clone();
        let list = list.on_drag_move(cx.listener(move |this, event: &gpui_kit::DragMoveEvent<FocusRowDrag>, _, cx| {
            let drag = event.drag(cx);
            let point = event.event.position;
            let next = if drag.workspace_id == this.workspace_id && event.bounds.contains(&point) {
                focus_row_target(&hovered, &drag.session_id, point.y).map(|(id, after)| FocusRowPreview {
                    source: drag.session_id.clone(),
                    target: id.clone(),
                    after,
                })
            } else {
                None
            };
            if this.row_drag_preview != next {
                this.row_drag_preview = next;
                cx.notify();
            }
        })).on_drop(cx.listener(move |this, drag: &FocusRowDrag, window, cx| {
            let preview = this.row_drag_preview.take();
            if drag.workspace_id != this.workspace_id || !this.panes.contains_key(&drag.session_id) {
                return;
            }
            let y = window.mouse_position().y;
            let mut order = this.resolved_focus_session_order();
            order.retain(|sid| sid != &drag.session_id);
            let Some((id, after)) = focus_row_release(&row_bounds, &drag.session_id, preview.as_ref(), y) else { return };
            let Some(index) = order.iter().position(|s| s == id) else { return };
            order.insert(index + usize::from(after), drag.session_id.clone());
            this.focus_session_order = order;
            cx.notify();
        }));

        let sidebar = div()
            .w(px(self.focus_sidebar_width))
            .h_full()
            .bg(colors.host_tree_bg)
            .border_r_1()
            .border_color(separator)
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(FOCUS_SIDEBAR_HEADER_HEIGHT))
                    .px(px(6.0))
                    .gap(px(4.0))
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(separator)
                    .flex()
                    .items_center()
                    .child(div().flex_1().min_w_0().flex().items_center().gap(px(8.)).px(px(4.))
                        .text_color(muted)
                        .child(Icon::new(IconName::Search).size(px(12.)))
                        .child(div().debug_selector(||"workspace-focus-search".into())
                            .flex_1().min_w_0().text_color(colors.surface_fg)
                            .child(Input::new(search).appearance(false).bordered(false)
                                .p_0().h(px(28.)).text_size(px(12.)))))
                    .child(
                        self.add_terminal_button("workspace-focus-add-session", add_label)
                            .debug_selector(|| "workspace-focus-add-session".into())
                            .size(px(28.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(muted)
                            .cursor_pointer()
                            .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(add_label).build(w, cx))
                            .child(Icon::new(IconName::Plus).size(px(14.))),
                    )
                    .child(
                        div()
                            .id("workspace-show-split-panes")
                            .debug_selector(||"workspace-show-split-panes".into())
                            .role(gpui_kit::Role::Button).aria_label(split_label)
                            .focusable().tab_index(0)
                            .tooltip(move |w,cx|netcatty_ui::controls::text_tooltip(split_label).build(w,cx))
                            .size(px(28.)).flex_shrink_0()
                            .flex().items_center().justify_center()
                            .text_color(muted)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_view_mode(cx);
                                this.focus_active_pane(window, cx);
                            }))
                            .child(Icon::new(IconName::Columns2).size(px(14.0))),
                    ),
            )
            .child(list);
        if let Some(drop_target) = &self.focus_sidebar_drop_target {
            drop_target(sidebar, colors)
        } else {
            sidebar.into_any_element()
        }
    }
}


type FocusRowBounds = (String, Rc<Cell<Option<Bounds<Pixels>>>>);

// Mouse-up need not be preceded by a final move. Honor the displayed
// insertion line on the same row or in the container gap, but never on
// a different row or when filtering removed the previous target.
pub(super) fn focus_row_release<'a>(
    rows: &'a [FocusRowBounds],
    source: &str,
    preview: Option<&FocusRowPreview>,
    y: Pixels,
) -> Option<(&'a String, bool)> {
    if let Some(line) = preview.filter(|line| line.source == source && line.target != source) {
        let mut shown = None;
        for (id, bounds) in rows {
            let Some(rect) = bounds.get() else { continue };
            if *id == line.target {
                shown = Some((id, line.after));
            } else if id != source && y >= rect.top() && y <= rect.bottom() {
                return Some((id, y >= rect.center().y));
            }
        }
        if shown.is_some() {
            return shown;
        }
    }
    focus_row_target(rows, source, y)
}

fn focus_row_target<'a>(
    rows: &'a [FocusRowBounds],
    source: &str,
    y: Pixels,
) -> Option<(&'a String, bool)> {
    let visible = rows.iter().filter(|(sid, _)| sid != source).filter_map(|(sid, bounds)| {
        bounds.get().map(|rect| (sid, rect.center().y, rect.bottom()))
    });
    visible_drop_target(visible, y)
}

// A filtered drop targets a visible row. Preserve hidden siblings beyond that row.
pub(super) fn visible_drop_target<'a>(
    visible: impl Iterator<Item = (&'a String, Pixels, Pixels)>,
    y: Pixels,
) -> Option<(&'a String, bool)> {
    let mut previous = None;
    for (id, center, bottom) in visible {
        if y <= bottom {
            return Some((id, y >= center));
        }
        previous = Some((id, true));
    }
    previous
}
