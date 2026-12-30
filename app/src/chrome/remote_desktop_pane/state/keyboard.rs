use super::*;
use crate::runtime::rdp_vnc_runtime::{DesktopInput, LiveRemoteDesktopController};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyboardGrab {
    Local,
    Remote,
    Suspended,
}

impl KeyboardGrab {
    pub(crate) fn active(self) -> bool {
        self == Self::Remote
    }

    pub(crate) fn desired(self) -> bool {
        self != Self::Local
    }
}

#[derive(Default)]
pub(crate) struct ReleasedInputs {
    pub(crate) keys: Vec<u32>,
    pub(crate) pointer: Option<(u16, u16)>,
}

impl ReleasedInputs {
    pub(super) fn actions(self) -> Vec<RemoteDesktopAction> {
        let mut actions: Vec<_> = self
            .keys
            .into_iter()
            .map(|keysym| RemoteDesktopAction::KeyPress {
                keysym,
                pressed: false,
            })
            .collect();
        if let Some((x, y)) = self.pointer {
            actions.push(RemoteDesktopAction::PointerEvent { x, y, buttons: 0 });
        }
        actions
    }

    // Use the same FIFO as the canvas, so a queued press cannot overtake its release.
    fn enqueue(self, id: &str, rdp: bool, controller: &LiveRemoteDesktopController) {
        for key in self.keys {
            let unicode = (rdp && key & 0xff00_0000 == 0x0100_0000)
                .then(|| char::from_u32(key & 0x00ff_ffff))
                .flatten();
            let code = if unicode.is_some() { 0 } else { key };
            controller.queue_input(id, DesktopInput::Key(code, false, unicode));
        }
        if let Some((x, y)) = self.pointer {
            controller.queue_input(id, DesktopInput::Pointer(x, y, 0));
        }
    }
}

// Read the GUI thread's key state before enqueuing the associated input.
// macOS has a numeric keypad but no Num Lock toggle (as in rdpLockKeys.ts).
#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn sync_canvas_locks(id: &str, _window: &Window, cx: &mut App) -> Option<RemoteDesktopAction> {
    let ui = cx.global_mut::<RemoteDesktopUiGlobal>().sessions.get_mut(id)?;
    if !ui.is_rdp || ui.view_only {
        return None;
    }
    #[cfg(windows)]
    let (caps, num, scroll) = {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CAPITAL, VK_NUMLOCK, VK_SCROLL};
        let toggled = |key: u16| unsafe { GetKeyState(i32::from(key)) & 1 != 0 };
        (toggled(VK_CAPITAL), toggled(VK_NUMLOCK), toggled(VK_SCROLL))
    };
    #[cfg(target_os = "macos")]
    let (caps, num, scroll) = (_window.capslock().on, true, false);
    let locks = (caps, num, scroll);
    (ui.synced_locks.replace(locks) != Some(locks))
        .then_some(RemoteDesktopAction::LockKeys { caps, num, scroll })
}

// Linux GPUI exposes only Caps Lock. Synchronize replaces every lock, so
// preserve the remote states and forward individual lock key presses instead.
#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn sync_canvas_locks(_: &str, _: &Window, _: &mut App) -> Option<RemoteDesktopAction> {
    None
}

// Focus changes can hide modifier transitions from the canvas, and takeover
// releases keys before the click. Reconcile after both, before the button.
pub(crate) fn reconcile_canvas_modifiers(
    id: &str,
    modifiers: Modifiers,
    cx: &mut App,
) -> Vec<RemoteDesktopAction> {
    if !cx.has_global::<RemoteDesktopUiGlobal>() {
        return Vec::new();
    }
    cx.global_mut::<RemoteDesktopUiGlobal>()
        .sessions
        .get_mut(id)
        .map(|ui| ui.reconcile_modifiers(modifiers))
        .unwrap_or_default()
}

impl RemoteDesktopSessionUi {
    // GPUI reports aggregate flags. Keep either physical side already sent,
    // and use the left key only when the peer has neither side down.
    pub(in crate::chrome::remote_desktop_pane) fn reconcile_modifiers(
        &mut self,
        modifiers: Modifiers,
    ) -> Vec<RemoteDesktopAction> {
        let pairs = if self.is_rdp {
            use rdp_scancode::*;
            [
                (CONTROL_LEFT, CONTROL_RIGHT),
                (ALT_LEFT, ALT_RIGHT),
                (SHIFT_LEFT, SHIFT_RIGHT),
                (META_LEFT, META_RIGHT),
            ].map(|(l, r)| (u32::from(l), u32::from(r)))
        } else {
            use vnc_keymap::*;
            [
                (XK_CONTROL_L, XK_CONTROL_R),
                (XK_ALT_L, XK_ALT_R),
                (XK_SHIFT_L, XK_SHIFT_R),
                (XK_SUPER_L, XK_SUPER_R),
            ]
        };
        let held = [
            modifiers.control || (self.map_cmd_to_ctrl && modifiers.platform),
            modifiers.alt,
            modifiers.shift,
            modifiers.platform && !self.map_cmd_to_ctrl,
        ];
        let mut actions = Vec::new();
        // Drop stale keys first so they cannot modify a newly pressed key.
        for ((left, right), down) in pairs.into_iter().zip(held) {
            if !down {
                for keysym in [left, right] {
                    if self.pressed_keys.remove(&keysym) {
                        self.vnc_keydowns.retain(|_, sent| *sent != keysym);
                        actions.push(RemoteDesktopAction::KeyPress { keysym, pressed: false });
                    }
                }
            }
        }
        for ((left, right), down) in pairs.into_iter().zip(held) {
            if down && !self.pressed_keys.contains(&right) && self.pressed_keys.insert(left) {
                actions.push(RemoteDesktopAction::KeyPress { keysym: left, pressed: true });
            }
        }
        actions
    }

    // Match key-up to the symbol actually sent, even if Shift or the text
    // layout changed while the key was held. Repeat presses keep that symbol.
    pub(in crate::chrome::remote_desktop_pane) fn press_vnc_key(&mut self, key: &str, symbol: u32) -> u32 {
        let sent = *self.vnc_keydowns.entry(vnc_keymap::key_identity(key)).or_insert(symbol);
        self.pressed_keys.insert(sent);
        sent
    }

    pub(in crate::chrome::remote_desktop_pane) fn release_vnc_key(&mut self, key: &str) -> Option<u32> {
        let sent = self.vnc_keydowns.remove(&vnc_keymap::key_identity(key))?;
        self.pressed_keys.remove(&sent);
        Some(sent)
    }

    pub(super) fn drain_inputs(&mut self) -> ReleasedInputs {
        self.synced_locks = None;
        self.vnc_keydowns.clear();
        ReleasedInputs {
            keys: self.pressed_keys.drain().collect(),
            pointer: if self.buttons_mask.replace(0) != 0 {
                self.last_pointer
            } else {
                None
            },
        }
    }

    pub(crate) fn release_inputs(&mut self, transient: bool) -> ReleasedInputs {
        self.grab = if transient && self.grab.desired() && !self.view_only {
            KeyboardGrab::Suspended
        } else {
            KeyboardGrab::Local
        };
        if self.snip_drag_start.take().is_some() {
            self.snip_drag_current = None;
            self.snip_open = false;
        }
        self.drain_inputs()
    }
}

pub(crate) fn remember_pointer(id: &str, x: u16, y: u16, cx: &mut App) {
    if cx.has_global::<RemoteDesktopUiGlobal>() {
        if let Some(s) = cx
            .global_mut::<RemoteDesktopUiGlobal>()
            .sessions
            .get_mut(id)
        {
            s.last_pointer = Some((x, y));
        }
    }
}

pub(crate) fn window_input_changed(
    window: &Window,
    controller: &LiveRemoteDesktopController,
    cx: &mut App,
) {
    if !cx.has_global::<RemoteDesktopUiGlobal>() {
        return;
    }
    let owner = window.window_handle().window_id();
    let visible = window.visibility().is_visible();
    // GPUI derives macOS visibility from occlusion. Covering a window with
    // another one must not cancel the user's remote shortcut preference.
    #[cfg(all(target_os = "macos", not(test)))]
    let transient = visible
        || crate::shell::tray::native_window(window)
            .is_some_and(|native| native.isVisible() && !native.isMiniaturized());
    #[cfg(any(not(target_os = "macos"), test))]
    let transient = visible;
    for (id, state) in &mut cx.global_mut::<RemoteDesktopUiGlobal>().sessions {
        if state.owner != Some(owner) {
            continue;
        }
        if !window.is_window_active() || !visible {
            state
                .release_inputs(transient)
                .enqueue(id, state.is_rdp, controller);
        } else if state.grab == KeyboardGrab::Suspended {
            state.grab = if !state.view_only
                && controller
                    .snapshot(id)
                    .is_some_and(|s| s.status == SessionStatus::Connected)
            {
                KeyboardGrab::Remote
            } else {
                KeyboardGrab::Local
            };
        }
    }
}

pub(crate) fn release_hidden_inputs(
    owner: gpui_kit::WindowId,
    ids: &[String],
    controller: &LiveRemoteDesktopController,
    cx: &mut App,
) {
    if ids.is_empty() || !cx.has_global::<RemoteDesktopUiGlobal>() {
        return;
    }
    let sessions = &mut cx.global_mut::<RemoteDesktopUiGlobal>().sessions;
    for id in ids {
        if let Some(state) = sessions.get_mut(id).filter(|s| s.owner == Some(owner)) {
            state
                .release_inputs(false)
                .enqueue(id, state.is_rdp, controller);
        }
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn modifier_snapshots_preserve_sides_and_shared_command_control() {
    for (protocol, left, right, ctrl, alt, meta) in [
        (HostProtocol::Rdp, 0x2a, 0x36, 0x1d, 0x38, 0xe05b),
        (HostProtocol::Vnc, 0xffe1, 0xffe2, 0xffe3, 0xffe9, 0xffeb),
    ] {
        let mut ui = RemoteDesktopSessionUi::for_protocol(protocol, "", None);
        ui.map_cmd_to_ctrl = true;
        let none = Modifiers::default();
        let shift = Modifiers { shift: true, ..none };
        ui.pressed_keys.extend([right, 0x20]);
        assert!(ui.reconcile_modifiers(shift).is_empty());
        ui.pressed_keys.insert(left);
        assert!(ui.reconcile_modifiers(shift).is_empty());

        let mut edges = |flags| {
            ui.reconcile_modifiers(flags).into_iter().map(|action| match action {
                RemoteDesktopAction::KeyPress { keysym, pressed } => (keysym, pressed),
                _ => panic!("unexpected non-key action"),
            }).collect::<Vec<_>>()
        };
        let cmd = Modifiers { platform: true, ..none };
        assert_eq!(edges(cmd), [(left, false), (right, false), (ctrl, true)]);
        assert!(edges(Modifiers { control: true, ..cmd }).is_empty());
        assert!(edges(Modifiers { control: true, ..none }).is_empty());
        assert_eq!(edges(none), [(ctrl, false)]);
        ui.map_cmd_to_ctrl = false;
        ui.reconcile_modifiers(Modifiers { alt: true, ..cmd });
        assert_eq!(ui.pressed_keys, HashSet::from([0x20, alt, meta]));
        ui.reconcile_modifiers(none);
        assert_eq!(ui.pressed_keys, HashSet::from([0x20]));
    }
}
