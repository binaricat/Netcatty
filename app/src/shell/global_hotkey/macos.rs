use super::{OsGlobalHotkeyBackend, ParsedGlobalHotkey};
use std::ffi::c_void;
use std::ptr::null_mut;

type OSStatus = i32;
type EventTargetRef = *mut c_void;
type EventHandlerRef = *mut c_void;
type EventHandlerCallRef = *mut c_void;
type EventRef = *mut c_void;
type EventHotKeyRef = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct EventHotKeyID {
    signature: u32,
    id: u32,
}

const K_EVENT_CLASS_KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
const K_EVENT_HOT_KEY_PRESSED: u32 = 5;
const HOTKEY_SIGNATURE: u32 = u32::from_be_bytes(*b"NCAT");

const CMD_KEY: u32 = 1 << 8;
const SHIFT_KEY: u32 = 1 << 9;
const OPTION_KEY: u32 = 1 << 11;
const CONTROL_KEY: u32 = 1 << 12;

type EventHandlerProcPtr =
    unsafe extern "C" fn(EventHandlerCallRef, EventRef, *mut c_void) -> OSStatus;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> EventTargetRef;
    fn InstallEventHandler(
        in_target: EventTargetRef,
        in_handler: EventHandlerProcPtr,
        in_num_types: u32,
        in_list: *const EventTypeSpec,
        in_user_data: *mut c_void,
        out_ref: *mut EventHandlerRef,
    ) -> OSStatus;
    fn RemoveEventHandler(in_handler_ref: EventHandlerRef) -> OSStatus;
    fn RegisterEventHotKey(
        in_hot_key_code: u32,
        in_hot_key_modifiers: u32,
        in_hot_key_id: EventHotKeyID,
        in_target: EventTargetRef,
        in_options: u32,
        out_ref: *mut EventHotKeyRef,
    ) -> OSStatus;
    fn UnregisterEventHotKey(in_hot_key: EventHotKeyRef) -> OSStatus;
}

unsafe extern "C" fn hotkey_callback(
    _next_handler: EventHandlerCallRef,
    _event: EventRef,
    user_data: *mut c_void,
) -> OSStatus {
    if !user_data.is_null() {
        let sender = unsafe { &*(user_data as *const async_channel::Sender<()>) };
        let _ = sender.try_send(());
    }
    0
}

pub(super) fn macos_virtual_keycode(key: &str) -> Option<u32> {
    match key.to_ascii_uppercase().as_str() {
        "A" => Some(0x00),
        "S" => Some(0x01),
        "D" => Some(0x02),
        "F" => Some(0x03),
        "H" => Some(0x04),
        "G" => Some(0x05),
        "Z" => Some(0x06),
        "X" => Some(0x07),
        "C" => Some(0x08),
        "V" => Some(0x09),
        "B" => Some(0x0B),
        "Q" => Some(0x0C),
        "W" => Some(0x0D),
        "E" => Some(0x0E),
        "R" => Some(0x0F),
        "Y" => Some(0x10),
        "T" => Some(0x11),
        "1" => Some(0x12),
        "2" => Some(0x13),
        "3" => Some(0x14),
        "4" => Some(0x15),
        "6" => Some(0x16),
        "5" => Some(0x17),
        "=" => Some(0x18),
        "9" => Some(0x19),
        "7" => Some(0x1A),
        "-" => Some(0x1B),
        "8" => Some(0x1C),
        "0" => Some(0x1D),
        "]" => Some(0x1E),
        "O" => Some(0x1F),
        "U" => Some(0x20),
        "[" => Some(0x21),
        "I" => Some(0x22),
        "P" => Some(0x23),
        "RETURN" => Some(0x24),
        "L" => Some(0x25),
        "J" => Some(0x26),
        "'" => Some(0x27),
        "K" => Some(0x28),
        ";" => Some(0x29),
        "\\" => Some(0x2A),
        "," => Some(0x2B),
        "/" => Some(0x2C),
        "N" => Some(0x2D),
        "M" => Some(0x2E),
        "." => Some(0x2F),
        "TAB" => Some(0x30),
        "SPACE" => Some(0x31),
        "`" => Some(0x32),
        "BACKSPACE" => Some(0x33),
        "ESCAPE" => Some(0x35),
        // HIToolbox/Events.h: extended keyboard keys accepted by the recorder.
        "F17" => Some(0x40),
        "F18" => Some(0x4F),
        "F19" => Some(0x50),
        "F20" => Some(0x5A),
        "F13" => Some(0x69),
        "F16" => Some(0x6A),
        "F14" => Some(0x6B),
        "F15" => Some(0x71),
        "INSERT" => Some(0x72),
        "HOME" => Some(0x73),
        "PAGEUP" => Some(0x74),
        "END" => Some(0x77),
        "PAGEDOWN" => Some(0x79),
        "F5" => Some(0x60),
        "F6" => Some(0x61),
        "F7" => Some(0x62),
        "F3" => Some(0x63),
        "F8" => Some(0x64),
        "F9" => Some(0x65),
        "F11" => Some(0x67),
        "F10" => Some(0x6D),
        "F12" => Some(0x6F),
        "DELETE" => Some(0x75),
        "F4" => Some(0x76),
        "F2" => Some(0x78),
        "F1" => Some(0x7A),
        "LEFT" => Some(0x7B),
        "RIGHT" => Some(0x7C),
        "DOWN" => Some(0x7D),
        "UP" => Some(0x7E),
        _ => None,
    }
}

pub(super) struct MacCarbonHotkeyBackend {
    sender: Box<async_channel::Sender<()>>,
    handler_ref: EventHandlerRef,
    hotkey_ref: EventHotKeyRef,
    active_chord: Option<(u32, u32)>,
    next_id: u32,
}

// Carbon EventHandlerRef / EventHotKeyRef are only touched from the main UI thread.
unsafe impl Send for MacCarbonHotkeyBackend {}

impl MacCarbonHotkeyBackend {
    pub(super) fn new(sender: async_channel::Sender<()>) -> Self {
        Self {
            sender: Box::new(sender),
            handler_ref: null_mut(),
            hotkey_ref: null_mut(),
            active_chord: None,
            next_id: 1,
        }
    }
}

impl OsGlobalHotkeyBackend for MacCarbonHotkeyBackend {
    fn supports_atomic_replace(&self) -> bool {
        true
    }

    fn is_live(&self) -> bool {
        !self.hotkey_ref.is_null()
    }

    fn register(&mut self, parsed: &ParsedGlobalHotkey) -> Result<(), String> {
        let keycode = macos_virtual_keycode(&parsed.key)
            .ok_or_else(|| format!("Unsupported hotkey key: {}", parsed.key))?;
        let mut mods = 0u32;
        if parsed.modifiers.cmd_or_ctrl || parsed.modifiers.super_key {
            mods |= CMD_KEY;
        }
        if parsed.modifiers.ctrl {
            mods |= CONTROL_KEY;
        }
        if parsed.modifiers.alt {
            mods |= OPTION_KEY;
        }
        if parsed.modifiers.shift {
            mods |= SHIFT_KEY;
        }
        if !self.hotkey_ref.is_null() && self.active_chord == Some((keycode, mods)) {
            return Ok(());
        }
        unsafe {
            let target = GetApplicationEventTarget();
            if target.is_null() {
                return Err("Application event target unavailable".into());
            }
            let installed_here = if self.handler_ref.is_null() {
                let spec = EventTypeSpec {
                    event_class: K_EVENT_CLASS_KEYBOARD,
                    event_kind: K_EVENT_HOT_KEY_PRESSED,
                };
                let user_data = (&*self.sender as *const async_channel::Sender<()>) as *mut c_void;
                let mut handler_ref: EventHandlerRef = null_mut();
                let install_status = InstallEventHandler(
                    target,
                    hotkey_callback,
                    1,
                    &spec,
                    user_data,
                    &mut handler_ref,
                );
                if install_status != 0 {
                    return Err(format!("InstallEventHandler failed ({install_status})"));
                }
                self.handler_ref = handler_ref;
                true
            } else {
                false
            };

            let id = self.next_id;
            self.next_id = self.next_id.wrapping_add(1).max(1);
            let mut new_hotkey_ref: EventHotKeyRef = null_mut();
            let hk_id = EventHotKeyID {
                signature: HOTKEY_SIGNATURE,
                id,
            };
            let reg_status = RegisterEventHotKey(
                keycode,
                mods,
                hk_id,
                target,
                0,
                &mut new_hotkey_ref,
            );
            if reg_status != 0 {
                if installed_here && self.hotkey_ref.is_null() {
                    RemoveEventHandler(self.handler_ref);
                    self.handler_ref = null_mut();
                }
                return Err("Hotkey may be in use by another application".into());
            }
            let old_hotkey_ref = self.hotkey_ref;
            self.hotkey_ref = new_hotkey_ref;
            self.active_chord = Some((keycode, mods));
            if !old_hotkey_ref.is_null() {
                UnregisterEventHotKey(old_hotkey_ref);
            }
        }
        Ok(())
    }

    fn unregister(&mut self) {
        unsafe {
            if !self.hotkey_ref.is_null() {
                UnregisterEventHotKey(self.hotkey_ref);
                self.hotkey_ref = null_mut();
            }
            self.active_chord = None;
            if !self.handler_ref.is_null() {
                RemoveEventHandler(self.handler_ref);
                self.handler_ref = null_mut();
            }
        }
    }
}

impl Drop for MacCarbonHotkeyBackend {
    fn drop(&mut self) {
        self.unregister();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::global_hotkey::{GlobalHotkeyManager, GlobalHotkeyStatus};

    #[test]
    fn carbon_hotkey_atomic_replace_preserves_live_binding_and_cleans_up() {
        let (tx, _rx) = async_channel::unbounded();
        let mut mgr = GlobalHotkeyManager::with_backend(Box::new(MacCarbonHotkeyBackend::new(tx)));

        let first = mgr.register("⌘ + ⌃ + ⌥ + Shift + F18");
        assert!(first.success && first.enabled, "{first:?}");
        let expected_first = GlobalHotkeyStatus {
            enabled: true,
            hotkey: Some("⌘ + ⌃ + ⌥ + Shift + F18".into()),
            accelerator: Some("CommandOrControl+Control+Alt+Shift+F18".into()),
        };
        assert_eq!(mgr.status(), expected_first);

        // Re-registering the same chord succeeds without dropping the live binding.
        let repeat = mgr.register("⌘ + ⌃ + ⌥ + Shift + F18");
        assert!(repeat.success && repeat.enabled, "{repeat:?}");
        assert_eq!(mgr.status(), expected_first);

        // Failed replacement preserves the existing live binding.
        let invalid = mgr.register("⌘ + F21");
        assert!(!invalid.success && invalid.enabled, "{invalid:?}");
        assert_eq!(mgr.status(), expected_first);

        // Atomic replacement to a new chord succeeds and drops the old one.
        let replaced = mgr.register("⌘ + ⌃ + ⌥ + Shift + F19");
        assert!(replaced.success && replaced.enabled, "{replaced:?}");
        assert_eq!(
            mgr.status().accelerator.as_deref(),
            Some("CommandOrControl+Control+Alt+Shift+F19")
        );

        let disabled = mgr.register("Disabled");
        assert!(disabled.success && !disabled.enabled, "{disabled:?}");
        assert!(!mgr.status().enabled);
    }
}
