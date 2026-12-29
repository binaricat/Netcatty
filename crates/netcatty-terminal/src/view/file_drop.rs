use super::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::{rgb, ExternalPaths, FontWeight, Hsla, StatefulInteractiveElement};
use netcatty_domain::protocol::TerminalDropMode;

impl TerminalView {
    pub(super) fn receive_dropped_paths(
        &mut self,
        files: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        if files.0.is_empty() {
            return;
        }
        let s = self.session.read(cx);
        let session = s.session_id.clone();
        let local = s.file_drop_policy.mode == TerminalDropMode::LocalPaths;
        let error = if s.status != SessionStatus::Connected {
            Some("terminal.dragDrop.notConnected")
        } else if local {
            if self
                .session
                .update(cx, |s, cx| s.insert_dropped_paths(&files.0, cx))
            {
                window.focus(&self.focus_handle, cx);
                return;
            }
            Some("terminal.dragDrop.errorMessage")
        } else {
            None
        };
        if let Some(callback) = &self.callbacks.on_file_drop {
            callback(&session, &files.0, error, window, cx);
        }
    }
}

pub(super) fn overlay(
    mode: TerminalDropMode,
    colors: &crate::themes::TerminalChromeColors,
    cx: &Context<TerminalView>,
) -> impl IntoElement {
    let m = netcatty_ui::i18n::Messages::current(cx);
    let local = mode == TerminalDropMode::LocalPaths;
    let title = if local {
        "terminal.dragDrop.localTitle"
    } else {
        "terminal.dragDrop.remoteTitle"
    };
    let detail = match mode {
        TerminalDropMode::LocalPaths => "terminal.dragDrop.localMessage",
        TerminalDropMode::Zmodem => "terminal.dragDrop.remoteZmodemMessage",
        TerminalDropMode::RemoteFiles => "terminal.dragDrop.remoteSftpMessage",
    };
    let blue: Hsla = rgb(0x2563eb).into();
    div()
        .id("terminal-file-drop-overlay")
        .absolute()
        .inset_0()
        .invisible()
        .group_drag_over::<ExternalPaths>("terminal-file-drop", |s| s.visible())
        .flex()
        .items_center()
        .justify_center()
        .bg(blue.alpha(0.20))
        .border(px(4.))
        .border_dashed()
        .border_color(rgb(0x60a5fa))
        .child(
            div()
                .p(px(24.))
                .rounded(px(8.))
                .bg(colors.surface_bg.alpha(0.90))
                .border_1()
                .border_color(colors.border)
                .shadow_lg()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(18.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.surface_fg)
                        .child(m.text(title)),
                )
                .child(
                    div()
                        .text_size(px(14.))
                        .text_color(colors.muted_fg)
                        .child(m.text(detail)),
                ),
        )
}

fn byte_label(bytes: u64) -> String {
    if bytes == 0 {
        return "0 B".into();
    }
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut n = bytes as f64;
    let mut unit = 0;
    while n >= 1024.0 && unit + 1 < units.len() {
        n /= 1024.0;
        unit += 1;
    }
    format!("{n:.1} {}", units[unit])
}

pub(super) fn progress(
    upload: crate::engine::FileUpload,
    colors: &crate::themes::TerminalChromeColors,
    cx: &Context<TerminalView>,
) -> impl IntoElement {
    let m = netcatty_ui::i18n::Messages::current(cx);
    let percent = if upload.total == 0 {
        0
    } else {
        (upload.sent as f64 / upload.total as f64 * 100.0)
            .round()
            .min(100.0) as u64
    };
    let mut name = if upload.name.is_empty() {
        m.text(if upload.finalizing {
            "zmodem.waitingForRemote"
        } else if upload.downloading {
            "zmodem.downloading"
        } else {
            "zmodem.uploading"
        })
        .to_owned()
    } else {
        upload.name
    };
    if upload.count > 0 {
        name.push_str(&format!(" ({}/{})", upload.position, upload.count));
    }
    let details = if upload.finalizing {
        m.text("zmodem.waitingForRemote").to_owned()
    } else {
        let mut text = format!("{} / {}", byte_label(upload.sent), byte_label(upload.total));
        if upload.bytes_per_second > 0 {
            text.push_str(&format!(" · {}/s", byte_label(upload.bytes_per_second)));
        }
        text
    };
    let fg = colors.surface_fg;
    div()
        .id("terminal-file-upload-progress")
        .absolute()
        .bottom(px(12.))
        .right(px(12.))
        .min_w(px(240.))
        .max_w(px(360.))
        .rounded(px(8.))
        .border_1()
        .border_color(colors.border)
        .bg(colors.surface_bg.alpha(0.90))
        .px(px(12.))
        .py(px(8.))
        .shadow_lg()
        .flex()
        .items_center()
        .gap(px(10.))
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
            cx.stop_propagation()
        })
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(
            Icon::new(if upload.downloading { IconName::ArrowDownToLine } else { IconName::ArrowUpFromLine })
                .size(px(16.))
                .text_color(fg.alpha(0.60)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .mb(px(4.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .truncate()
                                .text_color(fg)
                                .child(name),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(10.))
                                .text_color(fg.alpha(0.60))
                                .child(format!("{percent}%")),
                        ),
                )
                .child(
                    div()
                        .h(px(4.))
                        .rounded(px(4.))
                        .overflow_hidden()
                        .bg(fg.alpha(0.10))
                        .child(
                            div()
                                .h_full()
                                .rounded(px(4.))
                                .w(gpui_kit::relative(percent as f32 / 100.))
                                .bg(rgb(if upload.downloading { 0x22c55e } else { 0x3b82f6 })),
                        ),
                )
                .child(
                    div()
                        .mt(px(2.))
                        .text_size(px(10.))
                        .text_color(fg.alpha(0.50))
                        .child(details),
                ),
        )
        .child(
            div()
                .id("cancel-terminal-file-upload")
                .debug_selector(|| "terminal-file-upload-cancel".into())
                .cursor_pointer()
                .p(px(4.))
                .rounded(px(4.))
                .hover(|s| s.bg(gpui_kit::white().alpha(0.10)))
                .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(m.text("zmodem.cancelTransfer")).build(w, cx))
                .child(
                    Icon::new(IconName::X)
                        .size(px(14.))
                        .text_color(fg.alpha(0.60)),
                )
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    (upload.cancel)();
                }),
        )
}

pub(super) fn overwrite_dialog<T, R>(
    prompt: crate::engine::ZmodemOverwritePrompt,
    apply_to_rest: bool,
    viewport_width: Pixels,
    overwrite_focus: &FocusHandle,
    colors: &crate::themes::TerminalChromeColors,
    on_toggle_apply_to_rest: T,
    on_respond: R,
    cx: &Context<TerminalView>,
) -> gpui_kit::AnyElement
where
    T: Fn(&mut Window, &mut gpui_kit::App) + 'static,
    R: Fn(crate::engine::ZmodemOverwriteAction, bool, &mut Window, &mut gpui_kit::App)
        + Clone
        + 'static,
{
    use crate::engine::ZmodemOverwriteAction;
    let m = netcatty_ui::i18n::Messages::current(cx);
    let hover_bg = colors.toolbar_btn_hover;
    let mut backdrop = crate::themes::hex_rgb(0x000000);
    backdrop.a = 0.45;
    let on_esc = on_respond.clone();
    let on_backdrop = on_respond.clone();
    let on_cancel = on_respond.clone();
    let on_skip = on_respond.clone();
    let on_overwrite = on_respond;

    let card = div()
        .id("zmodem-overwrite-dialog")
        .debug_selector(|| "zmodem-overwrite-dialog".into())
        .track_focus(overwrite_focus)
        .role(gpui_kit::Role::Dialog)
        .aria_label(m.text("zmodem.overwrite.title"))
        .w(px(512.0).min((viewport_width - px(32.0)).max(px(1.0))))
        .rounded(px(12.0))
        .border_1()
        .border_color(colors.border)
        .bg(colors.side_panel_bg)
        .shadow_lg()
        .p(px(24.0))
        .flex()
        .flex_col()
        .gap(px(16.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
        .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_up(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_mouse_up(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .on_key_down(move |ev, window, cx| {
            if ev.keystroke.key.eq_ignore_ascii_case("escape") {
                window.prevent_default();
                cx.stop_propagation();
                on_esc(ZmodemOverwriteAction::Cancel, false, window, cx);
            }
        })
        .child(
            div()
                .text_size(px(16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colors.surface_fg)
                .child(m.text("zmodem.overwrite.title")),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .text_sm()
                .text_color(colors.muted_fg)
                .child(prompt.filename),
        )
        .child(
            div()
                .id("zmodem-overwrite-apply-all")
                .debug_selector(|| "zmodem-overwrite-apply-all".into())
                .role(gpui_kit::Role::CheckBox)
                .aria_toggled(apply_to_rest.into())
                .aria_label(m.text("zmodem.overwrite.applyToRest"))
                .flex()
                .items_center()
                .gap(px(8.0))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    on_toggle_apply_to_rest(window, cx);
                })
                .child(
                    div()
                        .size(px(16.0))
                        .flex_shrink_0()
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(if apply_to_rest {
                            colors.accent
                        } else {
                            colors.border
                        })
                        .bg(if apply_to_rest {
                            colors.accent
                        } else {
                            colors.surface_bg
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(crate::themes::hex_rgb(0xffffff))
                        .when(apply_to_rest, |box_el| {
                            box_el.child(Icon::new(IconName::Check).size(px(11.0)))
                        }),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(colors.surface_fg)
                        .child(m.text("zmodem.overwrite.applyToRest")),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap(px(8.0))
                .pt(px(4.0))
                .child(
                    div()
                        .id("zmodem-overwrite-cancel")
                        .debug_selector(|| "zmodem-overwrite-cancel".into())
                        .role(gpui_kit::Role::Button)
                        .aria_label(m.text("zmodem.overwrite.cancel"))
                        .h(px(32.0))
                        .px(px(12.0))
                        .rounded(px(6.4))
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.muted_fg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_bg))
                        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            on_cancel(ZmodemOverwriteAction::Cancel, apply_to_rest, window, cx);
                        })
                        .child(m.text("zmodem.overwrite.cancel")),
                )
                .child(
                    div()
                        .id("zmodem-overwrite-skip")
                        .debug_selector(|| "zmodem-overwrite-skip".into())
                        .role(gpui_kit::Role::Button)
                        .aria_label(m.text("zmodem.overwrite.skip"))
                        .h(px(32.0))
                        .px(px(12.0))
                        .rounded(px(6.4))
                        .border_1()
                        .border_color(colors.border)
                        .bg(colors.surface_bg.opacity(0.50))
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.surface_fg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_bg))
                        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            on_skip(ZmodemOverwriteAction::Skip, apply_to_rest, window, cx);
                        })
                        .child(m.text("zmodem.overwrite.skip")),
                )
                .child(
                    div()
                        .id("zmodem-overwrite-confirm")
                        .debug_selector(|| "zmodem-overwrite-confirm".into())
                        .role(gpui_kit::Role::Button)
                        .aria_label(m.text("zmodem.overwrite.overwrite"))
                        .h(px(32.0))
                        .px(px(12.0))
                        .rounded(px(6.4))
                        .bg(colors.accent)
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(crate::themes::hex_rgb(0xffffff))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.opacity(0.90))
                        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            on_overwrite(
                                ZmodemOverwriteAction::Overwrite,
                                apply_to_rest,
                                window,
                                cx,
                            );
                        })
                        .child(m.text("zmodem.overwrite.overwrite")),
                ),
        );

    gpui_kit::deferred(
        div()
            .id("zmodem-overwrite-backdrop")
            .debug_selector(|| "zmodem-overwrite-backdrop".into())
            .absolute()
            .inset_0()
            .occlude()
            .bg(backdrop)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_backdrop(ZmodemOverwriteAction::Cancel, false, window, cx);
            })
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_up(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_mouse_up(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(card),
    )
    .with_priority(20)
    .into_any_element()
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::*;
    use crate::backend::RecordingByteSink;
    use crate::engine::{FileUpload, ZmodemOverwriteAction, ZmodemOverwritePrompt};
    use crate::TerminalConfig;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{open_window, point, TestAppContext, VisualTestContext, WindowOptions};
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    fn click_point(ui: &mut VisualTestContext, position: gpui_kit::Point<Pixels>, click_count: usize) {
        let handle = ui.update(|window, _| window.window_handle());
        ui.simulate_event(MouseMoveEvent {
            position,
            ..Default::default()
        });
        ui.simulate_event(MouseDownEvent {
            position,
            button: MouseButton::Left,
            click_count,
            ..Default::default()
        });
        ui.simulate_event(MouseUpEvent {
            position,
            button: MouseButton::Left,
            click_count,
            ..Default::default()
        });
        let _ = ui.cx.update_window(handle, |_, w, cx| w.render_frame(cx));
    }

    fn click_selector(ui: &mut VisualTestContext, id: &'static str) {
        let center = ui
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing selector {id}"))
            .center();
        click_point(ui, center, 1);
    }

    #[::core::prelude::v1::test]
    fn zmodem_overwrite_dialog_checkbox_buttons_backdrop_esc_and_grid_isolation() {
        let test = TestAppContext::single();
        let sink = RecordingByteSink::new();
        let (handle, session, view) = test.update(|cx| {
            gpui_kit::init(cx);
            let session = cx.new(|cx| {
                TerminalSessionEntity::new(
                    "zmodem-ui-test",
                    "Local",
                    "Local",
                    "local",
                    sink.clone(),
                    None,
                    None,
                    TerminalConfig::default(),
                    cx,
                )
            });
            session.update(cx, |s, _| {
                s.status = SessionStatus::Connected;
                s.engine.feed_bytes(b"prompt-word-one prompt-word-two\r\n");
            });
            let (handle, view) = open_window(WindowOptions::default(), cx, |window, cx| {
                let v = cx.new(|cx| TerminalView::new(session.clone(), Default::default(), cx));
                v.read(cx).focus_handle.clone().focus(window, cx);
                v
            })
            .unwrap();
            (handle, session, view)
        });
        let mut ui = VisualTestContext::from_window(handle, &test);
        ui.update(|w, cx| w.render_frame(cx));

        let responses: Rc<RefCell<Vec<(ZmodemOverwriteAction, bool)>>> = Default::default();
        let set_prompt = |ui: &mut VisualTestContext, name: &str, out: &Rc<RefCell<Vec<(ZmodemOverwriteAction, bool)>>>| {
            let out = Rc::clone(out);
            let name = name.to_owned();
            ui.update(|w, cx| {
                session.update(cx, |s, cx| {
                    s.zmodem_overwrite = Some(ZmodemOverwritePrompt {
                        filename: name,
                        respond: Rc::new(move |action, apply| {
                            out.borrow_mut().push((action, apply));
                        }),
                    });
                    cx.notify();
                });
                w.render_frame(cx);
            });
        };

        // 1. Checkbox toggles apply_to_rest and resets when a new prompt arrives (even same filename).
        set_prompt(&mut ui, "duplicate.txt", &responses);
        assert!(ui.debug_bounds("zmodem-overwrite-dialog").is_some());
        assert!(!ui.read(|cx| view.read(cx).overwrite_apply_to_rest));
        click_selector(&mut ui, "zmodem-overwrite-apply-all");
        assert!(ui.read(|cx| view.read(cx).overwrite_apply_to_rest));

        set_prompt(&mut ui, "duplicate.txt", &responses);
        assert!(
            !ui.read(|cx| view.read(cx).overwrite_apply_to_rest),
            "apply_to_rest must reset on new prompt even with identical filename"
        );

        // 2. Confirm (Overwrite) with apply_to_rest = true, verify click does not hit terminal grid.
        click_selector(&mut ui, "zmodem-overwrite-apply-all");
        assert!(ui.read(|cx| view.read(cx).overwrite_apply_to_rest));
        let confirm_center = ui.debug_bounds("zmodem-overwrite-confirm").unwrap().center();
        click_point(&mut ui, confirm_center, 2);
        assert_eq!(*responses.borrow(), vec![(ZmodemOverwriteAction::Overwrite, true)]);
        assert!(ui.debug_bounds("zmodem-overwrite-dialog").is_none());
        ui.read(|cx| {
            assert!(session.read(cx).zmodem_overwrite.is_none());
            assert!(view.read(cx).select_started.is_none());
            assert!(session.read(cx).engine.copy_selection(false).is_none());
        });

        // 3. Skip with apply_to_rest = true.
        responses.borrow_mut().clear();
        set_prompt(&mut ui, "skip.txt", &responses);
        click_selector(&mut ui, "zmodem-overwrite-apply-all");
        let skip_center = ui.debug_bounds("zmodem-overwrite-skip").unwrap().center();
        click_point(&mut ui, skip_center, 2);
        assert_eq!(*responses.borrow(), vec![(ZmodemOverwriteAction::Skip, true)]);
        assert!(ui.debug_bounds("zmodem-overwrite-dialog").is_none());

        // 4. Cancel button with apply_to_rest = true.
        responses.borrow_mut().clear();
        set_prompt(&mut ui, "cancel.txt", &responses);
        click_selector(&mut ui, "zmodem-overwrite-apply-all");
        let cancel_center = ui.debug_bounds("zmodem-overwrite-cancel").unwrap().center();
        click_point(&mut ui, cancel_center, 2);
        assert_eq!(*responses.borrow(), vec![(ZmodemOverwriteAction::Cancel, true)]);
        assert!(ui.debug_bounds("zmodem-overwrite-dialog").is_none());

        // 5. Backdrop click responds (Cancel, false) even if apply_to_rest was checked, without hitting grid.
        responses.borrow_mut().clear();
        set_prompt(&mut ui, "backdrop.txt", &responses);
        click_selector(&mut ui, "zmodem-overwrite-apply-all");
        assert!(ui.read(|cx| view.read(cx).overwrite_apply_to_rest));
        let backdrop = ui.debug_bounds("zmodem-overwrite-backdrop").unwrap();
        let dialog = ui.debug_bounds("zmodem-overwrite-dialog").unwrap();
        let outside = point(backdrop.left() + px(8.0), backdrop.top() + px(8.0));
        assert!(!dialog.contains(&outside));
        click_point(&mut ui, outside, 2);
        assert_eq!(*responses.borrow(), vec![(ZmodemOverwriteAction::Cancel, false)]);
        assert!(ui.debug_bounds("zmodem-overwrite-dialog").is_none());
        ui.read(|cx| {
            assert!(view.read(cx).select_started.is_none());
            assert!(session.read(cx).engine.copy_selection(false).is_none());
        });

        // 6. Esc key responds (Cancel, false) even when apply_to_rest is checked.
        responses.borrow_mut().clear();
        set_prompt(&mut ui, "escape.txt", &responses);
        click_selector(&mut ui, "zmodem-overwrite-apply-all");
        assert!(ui.read(|cx| view.read(cx).overwrite_apply_to_rest));
        ui.simulate_keystrokes("escape");
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(*responses.borrow(), vec![(ZmodemOverwriteAction::Cancel, false)]);
        assert!(ui.debug_bounds("zmodem-overwrite-dialog").is_none());
        assert!(sink.written_utf8().is_empty());
    }

    #[::core::prelude::v1::test]
    fn enter_reconnect_is_blocked_while_file_upload_or_zmodem_overwrite_is_active() {
        let test = TestAppContext::single();
        let reconnects = Arc::new(AtomicUsize::new(0));
        let reconnects_cb = Arc::clone(&reconnects);
        let (handle, session, view) = test.update(|cx| {
            gpui_kit::init(cx);
            let session = cx.new(|cx| {
                TerminalSessionEntity::new(
                    "zmodem-reconnect-guard",
                    "SSH",
                    "127.0.0.1:22",
                    "ssh",
                    RecordingByteSink::new(),
                    None,
                    None,
                    TerminalConfig::default(),
                    cx,
                )
            });
            session.update(cx, |s, _| {
                s.status = SessionStatus::Disconnected;
            });
            let callbacks = TerminalViewCallbacks {
                on_enter_reconnect: Some(Arc::new(move |_| {
                    reconnects_cb.fetch_add(1, Ordering::SeqCst);
                })),
                ..Default::default()
            };
            let (handle, view) = open_window(WindowOptions::default(), cx, |window, cx| {
                let v = cx.new(|cx| TerminalView::new(session.clone(), callbacks, cx));
                v.read(cx).focus_handle.clone().focus(window, cx);
                v
            })
            .unwrap();
            (handle, session, view)
        });
        let mut ui = VisualTestContext::from_window(handle, &test);
        ui.update(|w, cx| w.render_frame(cx));

        // 1. Blocked while file_upload is active.
        ui.update(|w, cx| {
            session.update(cx, |s, cx| {
                s.file_upload = Some(FileUpload {
                    downloading: false,
                    name: "up.bin".into(),
                    sent: 0,
                    total: 100,
                    position: 1,
                    count: 1,
                    bytes_per_second: 0,
                    finalizing: false,
                    cancel: Rc::new(|| {}),
                });
                assert!(!s.can_reconnect_on_enter());
                cx.notify();
            });
            view.read(cx).focus_handle.clone().focus(w, cx);
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("enter");
        assert_eq!(reconnects.load(Ordering::SeqCst), 0);

        // 2. Blocked while zmodem_overwrite is active (both modal focus and canvas focus).
        ui.update(|w, cx| {
            session.update(cx, |s, cx| {
                s.file_upload = None;
                s.zmodem_overwrite = Some(ZmodemOverwritePrompt {
                    filename: "conflict.bin".into(),
                    respond: Rc::new(|_, _| {}),
                });
                assert!(!s.can_reconnect_on_enter());
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("enter");
        assert_eq!(reconnects.load(Ordering::SeqCst), 0);
        ui.update(|w, cx| {
            view.read(cx).focus_handle.clone().focus(w, cx);
        });
        ui.simulate_keystrokes("enter");
        assert_eq!(reconnects.load(Ordering::SeqCst), 0);

        // 3. Allowed once both file_upload and zmodem_overwrite clear.
        ui.update(|w, cx| {
            session.update(cx, |s, cx| {
                s.zmodem_overwrite = None;
                assert!(s.can_reconnect_on_enter());
                cx.notify();
            });
            view.read(cx).focus_handle.clone().focus(w, cx);
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("enter");
        assert_eq!(reconnects.load(Ordering::SeqCst), 1);
    }
}
