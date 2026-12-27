//! Live terminal pane chrome overlays (`04c-057` companion RDP/VNC actions,
//! `04b-118` / `10e2-153` interactive script recording indicator bar).

use super::*;

impl TerminalView {
    /// Render the floating SSH companion RDP/VNC quick-action pill (`04c-057`) when
    /// this SSH-family pane has companion RDP and/or VNC configured.
    pub(super) fn render_companion_desktop_overlay(
        &self,
        protocol: &str,
        status: SessionStatus,
        show_host_info_bar: bool,
        colors: &crate::themes::TerminalChromeColors,
        cx: &Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        if self.standalone_popup || status != SessionStatus::Connected {
            return None;
        }
        let s = self.session.read(cx);
        let props = crate::chrome::CompanionDesktopActionsProps {
            protocol,
            companion_rdp: s.companion_rdp,
            companion_vnc: s.companion_vnc,
            show_host_info_bar,
        };
        let sid = s.session_id.clone();
        let on_open = self.callbacks.on_open_companion_desktop.clone();
        crate::chrome::render_ssh_companion_desktop_actions(props, colors, move |proto, window, cx| {
            if let Some(cb) = &on_open {
                cb(&sid, proto, window, cx);
            }
        })
    }

    /// Render the floating script recording indicator bar with Pause/Resume and Stop controls
    /// (`04b-118`, `10e2-153`), honoring both local `session.script_recording` state and
    /// host `ToolbarPreference` recording state.
    pub(super) fn render_script_recording_overlay(
        &self,
        colors: &crate::themes::TerminalChromeColors,
        cx: &Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        if self.standalone_popup {
            return None;
        }
        let (sid, mut state) = {
            let s = self.session.read(cx);
            (s.session_id.clone(), s.script_recording.clone())
        };
        let host_recording = cx
            .try_global::<crate::backend::ToolbarPreference>()
            .is_some_and(|prefs| (prefs.recording)(&sid, cx));
        if !state.active && host_recording {
            state.active = true;
        }
        if !state.active {
            return None;
        }
        let view_entity = cx.entity();
        let on_action_cb = self.callbacks.on_script_recording_action.clone();
        let pill = crate::chrome::render_script_recording_indicator(
            &state,
            colors,
            move |action, window, cx| {
                match action {
                    crate::chrome::ScriptRecordingBarAction::TogglePause => {
                        view_entity.update(cx, |this, cx| {
                            this.session.update(cx, |s, cx| {
                                if !s.script_recording.active {
                                    s.script_recording.active = true;
                                }
                                s.toggle_script_recording_pause(cx);
                            });
                            cx.notify();
                        });
                    }
                    crate::chrome::ScriptRecordingBarAction::Stop => {
                        view_entity.update(cx, |this, cx| {
                            this.session.update(cx, |s, cx| {
                                let _ = s.stop_script_recording(cx);
                            });
                            cx.notify();
                        });
                        if let Some(prefs) = cx.try_global::<crate::backend::ToolbarPreference>() {
                            let stop = prefs.stop_recording.clone();
                            stop(&sid, window, cx);
                        }
                    }
                }
                if let Some(cb) = &on_action_cb {
                    cb(&sid, action, window, cx);
                }
            },
        )?;

        Some(
            div()
                .absolute()
                .bottom(px(12.0))
                .right(px(12.0))
                .child(pill)
                .into_any_element(),
        )
    }
}
