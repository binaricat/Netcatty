use super::*;
use crate::input::MousePreferences;

pub(super) enum RightPress {
    Application {
        click: Option<(Point<Pixels>, &'static str)>,
    },
    Pending {
        at: Point<Pixels>,
        _timer: gpui_kit::Task<()>,
    },
}

fn moved(at: Point<Pixels>, to: Point<Pixels>) -> bool {
    f32::from(to.x - at.x).hypot(f32::from(to.y - at.y)) > 8.
}

impl TerminalView {
    fn mouse_preferences(&self, cx: &gpui_kit::App) -> MousePreferences {
        cx.try_global::<MousePreferences>()
            .cloned()
            .unwrap_or_else(|| {
                let config = &self.session.read(cx).config;
                MousePreferences {
                    fullscreen_menu: config.show_context_menu_over_fullscreen_apps,
                    copy_on_select: config.copy_on_select,
                    ..Default::default()
                }
            })
    }

    pub(super) fn header_pointer_surface(bar: gpui_kit::Div, cx: &Context<Self>) -> gpui_kit::Div {
        // The host title, empty header space and pane controls belong to the terminal
        // surface. Only the nested toolbar customization trigger consumes its own press.
        bar.on_mouse_down(MouseButton::Right, cx.listener(|view, event, window, cx| {
            let tracking = view.session.read(cx).engine.mode().intersects(TermMode::MOUSE_MODE);
            if !view.pointer_down(event, tracking, window, cx) {
                // A header press did not send a PTY mouse-down.
                view.right_press = None;
            }
            cx.stop_propagation();
        }))
        .on_mouse_move(cx.listener(|view, event, _, _| view.cancel_moved_press(event)))
        .on_mouse_up(MouseButton::Right, cx.listener(|view, event, window, cx| {
            if matches!(view.right_press, Some(RightPress::Application { .. })) {
                view.pointer_up_outside(event, window, cx);
            } else {
                view.pointer_up(event, window, cx);
            }
            cx.stop_propagation();
        }))
    }

    pub(super) fn copies_pointer_selection(&self, cx: &gpui_kit::App) -> bool {
        self.mouse_preferences(cx).copy_on_select
    }

    pub(super) fn open_canvas_menu(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        self.context_menu = Some((TerminalContextMenuKind::Canvas, at));
        if let Some(callback) = &self.callbacks.on_context_menu {
            callback(session.session_id.clone(), at);
        }
        cx.notify();
    }

    fn right_action(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        match self.mouse_preferences(cx).right {
            "paste" => self.handle_chrome_action(TerminalChromeAction::PasteClipboard, window, cx),
            // useTerminalContextActions.onSelectWord calls xterm.selectAll().
            "select-word" => {
                self.handle_chrome_action(TerminalChromeAction::SelectAll, window, cx);
            }
            _ => self.open_canvas_menu(at, cx),
        }
    }

    pub(super) fn pointer_down(
        &mut self,
        event: &MouseDownEvent,
        mouse_tracking: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.button == MouseButton::Right
            || matches!(self.right_press, Some(RightPress::Pending { .. }))
        {
            self.right_press = None;
        }
        if event.button == MouseButton::Middle {
            self.middle_pressed = true;
            return true;
        }
        if event.button != MouseButton::Right {
            return false;
        }
        let settings = self.mouse_preferences(cx);
        let force_menu = settings.fullscreen_menu && settings.right == "context-menu";
        let connected = self.session.read(cx).status == SessionStatus::Connected;
        if mouse_tracking && connected && !event.modifiers.shift && !force_menu {
            self.right_press = Some(RightPress::Application {
                click: matches!(settings.right, "paste" | "select-word")
                    .then_some((event.position, settings.right)),
            });
            return false;
        }
        let at = event.position;
        // xterm's macOS rightClickSelectsWord runs on a local contextmenu.
        // Keep it out of header clicks, history previews and paste gestures.
        #[cfg(target_os = "macos")]
        if (event.modifiers.shift || settings.right == "context-menu")
            && self.history_preview.is_none()
        {
            let m = *self.metrics.lock();
            let (col, row) = m.pixel_to_cell(at);
            let bounds = m.cell_bounds(col, row);
            if m.bounds.contains(&at) && bounds.contains(&at) {
                let x = col + usize::from(at.x > bounds.center().x);
                let session = self.session.read(cx);
                let changed = (self.selection_hover == Some((col, row))
                    && session.engine.select_hovered_link(col, row, Some(x)))
                    || session.engine.select_context_word(x, row);
                if changed && settings.copy_on_select {
                    self.schedule_auto_copy(cx);
                }
            }
        }
        if event.modifiers.shift || force_menu {
            self.open_canvas_menu(at, cx);
        } else if settings.long_press
            && settings.right != "context-menu"
            && event.modifiers == Default::default()
        {
            let timer = cx
                .background_executor()
                .timer(std::time::Duration::from_millis(500));
            let task = cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |view, cx| {
                    if view.right_press.take().is_some() {
                        if view.local_long_press_allowed(cx) {
                            view.open_canvas_menu(at, cx);
                        } else {
                            cx.notify();
                        }
                    }
                });
            });
            self.right_press = Some(RightPress::Pending { at, _timer: task });
            cx.notify();
        } else {
            self.right_action(at, window, cx);
        }
        true
    }

    /// xterm onBinary carries CSI M reports directly to this session. SGR
    /// and application cursor sequences follow onData (including broadcast).
    pub(super) fn send_pointer_input(&mut self, data: Bytes, binary: bool, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        if data.is_empty() || session.status != SessionStatus::Connected {
            return;
        }
        if binary {
            session.sink.send_binary_mouse(data);
        } else {
            self.session.update(cx, |s, cx| {
                if s.engine.has_selection() {
                    s.engine.clear_selection();
                }
                s.send_input(data, cx);
            });
        }
    }

    pub(super) fn reports_button(&self, button: MouseButton) -> bool {
        match button {
            MouseButton::Left => self.left_reported,
            MouseButton::Right => matches!(self.right_press, Some(RightPress::Application { .. })),
            _ => false,
        }
    }

    fn report_position(&self, pos: Point<Pixels>, cx: &gpui_kit::App) -> (MouseEncoding, usize, usize) {
        let encoding = self.session.read(cx).engine.mouse_encoding();
        let m = self.application_metrics();
        let (x, y) = if encoding == MouseEncoding::Pixels {
            // xterm reports logical pixels relative to the character grid, not
            // device pixels, window coordinates or the timestamp gutter.
            let pixel = |distance: Pixels, span: Pixels| {
                distance.as_f32().min(span.as_f32() - 1.).max(0.) as usize
            };
            (
                pixel(pos.x - m.origin.x - m.gutter_width, m.cell_width * m.cols as f32),
                pixel(pos.y - m.origin.y, m.line_height * m.rows as f32),
            )
        } else {
            m.pixel_to_cell(pos)
        };
        (encoding, x, y)
    }

    pub(super) fn report_button(&mut self, button: TermMouseButton, pressed: bool,
        pos: Point<Pixels>, mods: gpui_kit::Modifiers, cx: &mut Context<Self>) {
        let mods = if self.session.read(cx).engine.x10_mouse() {
            if !pressed || matches!(button, TermMouseButton::WheelUp | TermMouseButton::WheelDown) {
                return;
            }
            gpui_kit::Modifiers::default()
        } else {
            mods
        };
        let (encoding, x, y) = self.report_position(pos, cx);
        self.last_mouse_motion = None;
        let data = encoding.button(button, pressed, x, y, mods);
        self.send_pointer_input(data, encoding == MouseEncoding::Legacy, cx);
    }

    pub(super) fn forward_mouse_motion(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let mode = self.session.read(cx).engine.mode();
        let pressed = event.pressed_button;
        if !mode.contains(TermMode::MOUSE_MOTION)
            && !(mode.contains(TermMode::MOUSE_DRAG) && pressed.is_some())
        {
            return;
        }
        let button = match pressed {
            Some(MouseButton::Left) if self.left_reported => Some(TermMouseButton::Left),
            Some(MouseButton::Right)
                if matches!(self.right_press, Some(RightPress::Application { .. })) =>
            {
                Some(TermMouseButton::Right)
            }
            None => None,
            _ => return,
        };
        let (encoding, col, row) = self.report_position(event.position, cx);
        let motion = (encoding, col, row, pressed, event.modifiers);
        if self.last_mouse_motion == Some(motion) {
            return;
        }
        self.last_mouse_motion = Some(motion);
        let data = encoding.motion(button, col, row, event.modifiers);
        self.send_pointer_input(data, encoding == MouseEncoding::Legacy, cx);
    }

    pub(super) fn cancel_moved_press(&mut self, event: &MouseMoveEvent) {
        if let Some(RightPress::Application { click: Some((at, _)) }) = &self.right_press {
            if event.pressed_button != Some(MouseButton::Right) || moved(*at, event.position) {
                self.right_press = Some(RightPress::Application { click: None });
            }
        }
        if let Some(RightPress::Pending { at, .. }) = &self.right_press {
            if event.pressed_button != Some(MouseButton::Right) || moved(*at, event.position) {
                self.right_press = None;
            }
        }
    }

    pub(super) fn pointer_up_outside(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.right_press, Some(RightPress::Application { .. })) {
            self.right_press = Some(RightPress::Application { click: None });
            self.handle_mouse_up(event, window, cx);
        } else if self.right_press.take().is_some() {
            cx.notify();
        }
    }

    // The application can take mouse ownership between down and up (or timeout).
    fn local_long_press_allowed(&self, cx: &gpui_kit::App) -> bool {
        let session = self.session.read(cx);
        let tracking = session.engine.mode().intersects(TermMode::MOUSE_MODE);
        let prefs = self.mouse_preferences(cx);
        prefs.long_press
            && prefs.right != "context-menu"
            && (!tracking || session.status != SessionStatus::Connected)
    }

    pub(super) fn pointer_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.button == MouseButton::Middle {
            if std::mem::take(&mut self.middle_pressed) {
                match self.mouse_preferences(cx).middle {
                    "context-menu" => self.open_canvas_menu(event.position, cx),
                    "paste" => {
                        self.handle_chrome_action(TerminalChromeAction::PasteClipboard, window, cx)
                    }
                    _ => {}
                }
            }
            return true;
        }
        if event.button == MouseButton::Right {
            match self.right_press.take() {
                Some(RightPress::Application { click }) => {
                    cx.notify();
                    // xterm reports both edges to the TUI. Electron's separate
                    // contextmenu capture also runs the configured local action.
                    let s = self.session.read(cx);
                    let mode = s.engine.mode();
                    if !mode.intersects(TermMode::MOUSE_MODE) || s.status != SessionStatus::Connected {
                        return true;
                    }
                    self.report_button(TermMouseButton::Right, false, event.position, event.modifiers, cx);
                    if let Some((at, action)) = click {
                        if self.history_preview.is_none() && !event.modifiers.shift && !moved(at, event.position)
                            && self.mouse_preferences(cx).right == action
                            && !self.has_ui_blocking_overlay()
                            && self.session.read(cx).active_prompt.is_none()
                        {
                            self.right_action(at, window, cx);
                        }
                    }
                }
                Some(RightPress::Pending { at, .. }) => {
                    cx.notify();
                    if self.local_long_press_allowed(cx) {
                        self.right_action(at, window, cx);
                    }
                }
                None => {}
            }
            return true;
        }
        false
    }
}
