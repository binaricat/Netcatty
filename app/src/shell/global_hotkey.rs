//! Global show/hide ("Quake mode") OS hotkey bridge.
//!
//! 1:1 port of official `electron/bridges/globalShortcutBridge.cjs:951-1087`.

use gpui_kit::{App, Global};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalHotkeyStatus {
    pub enabled: bool,
    pub hotkey: Option<String>,
    pub accelerator: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalHotkeyRegisterResult {
    pub success: bool,
    pub enabled: bool,
    pub accelerator: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HotkeyModifiers {
    pub cmd_or_ctrl: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub super_key: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedGlobalHotkey {
    pub accelerator: String,
    pub modifiers: HotkeyModifiers,
    pub key: String,
}

/// Official `toElectronAccelerator(hotkeyStr)` (`globalShortcutBridge.cjs:951-998`).
pub fn to_electron_accelerator(hotkey_str: &str) -> Option<String> {
    let trimmed = hotkey_str.trim();
    if trimmed.is_empty() || trimmed == "Disabled" {
        return None;
    }
    let parts: Vec<String> = trimmed
        .split('+')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|part| match part {
            "⌘" | "Cmd" | "Command" | "CommandOrControl" => "CommandOrControl".to_owned(),
            "⌃" | "Ctrl" | "Control" => "Control".to_owned(),
            "⌥" | "Alt" | "Option" => "Alt".to_owned(),
            "Shift" | "⇧" => "Shift".to_owned(),
            "Win" | "Super" | "Meta" => "Super".to_owned(),
            "↑" | "Up" => "Up".to_owned(),
            "↓" | "Down" => "Down".to_owned(),
            "←" | "Left" => "Left".to_owned(),
            "→" | "Right" => "Right".to_owned(),
            "↵" | "Enter" | "Return" => "Return".to_owned(),
            "⇥" | "Tab" => "Tab".to_owned(),
            "⌫" | "Backspace" => "Backspace".to_owned(),
            "Del" | "Delete" => "Delete".to_owned(),
            "Esc" | "Escape" => "Escape".to_owned(),
            "Space" => "Space".to_owned(),
            "`" | "~" => "`".to_owned(),
            other => {
                if (other.starts_with('f') || other.starts_with('F'))
                    && other.len() >= 2
                    && other[1..].chars().all(|c| c.is_ascii_digit())
                {
                    other.to_ascii_uppercase()
                } else {
                    other.to_owned()
                }
            }
        })
        .collect();
    if parts.is_empty() {
        return None;
    }
    Some(parts.join("+"))
}

/// Parse an accelerator into modifier flags + main key token for native OS registration.
pub fn parse_global_hotkey(hotkey_str: &str) -> Option<ParsedGlobalHotkey> {
    let accelerator = to_electron_accelerator(hotkey_str)?;
    let mut modifiers = HotkeyModifiers {
        cmd_or_ctrl: false,
        ctrl: false,
        alt: false,
        shift: false,
        super_key: false,
    };
    let mut key: Option<String> = None;
    for token in accelerator.split('+') {
        match token {
            "CommandOrControl" => modifiers.cmd_or_ctrl = true,
            "Control" => modifiers.ctrl = true,
            "Alt" => modifiers.alt = true,
            "Shift" => modifiers.shift = true,
            "Super" => modifiers.super_key = true,
            other => {
                if key.is_some() {
                    return None;
                }
                key = Some(other.to_owned());
            }
        }
    }
    let key = key?;
    Some(ParsedGlobalHotkey {
        accelerator,
        modifiers,
        key,
    })
}

/// Official `toggleWindowVisibility()` ("Quake mode") state transition (`globalShortcutBridge.cjs:1003-1026`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToggleWindowDecision {
    RestoreAndFocus,
    HideRespectingMacFullscreen,
    Focus,
    ShowAndFocus,
}

pub fn decide_toggle_window_visibility(
    is_minimized: bool,
    is_visible: bool,
    is_focused: bool,
) -> ToggleWindowDecision {
    if is_minimized {
        ToggleWindowDecision::RestoreAndFocus
    } else if is_visible {
        if is_focused {
            ToggleWindowDecision::HideRespectingMacFullscreen
        } else {
            ToggleWindowDecision::Focus
        }
    } else {
        ToggleWindowDecision::ShowAndFocus
    }
}

/// Native OS hotkey backend trait (Carbon `HIToolbox` on macOS; mockable in unit tests).
pub trait OsGlobalHotkeyBackend: Send {
    fn register(&mut self, parsed: &ParsedGlobalHotkey) -> Result<(), String>;
    fn unregister(&mut self);

    // Only backends that preserve the previous registration on failure opt in.
    fn supports_atomic_replace(&self) -> bool { false }
    fn is_live(&self) -> bool { true }
    fn try_unregister(&mut self) -> Result<(), String> {
        self.unregister();
        Ok(())
    }
}

#[cfg(target_os = "macos")]
#[path = "global_hotkey/macos.rs"]
mod macos_carbon;

#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub(crate) mod linux_x11 {
    use super::{OsGlobalHotkeyBackend, ParsedGlobalHotkey};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use x11rb::connection::Connection;
    use x11rb::protocol::Event;
    use x11rb::protocol::xproto::{ConnectionExt, GrabMode, ModMask};

    /// Map a `ParsedGlobalHotkey` to `(X11 keysym, X11 ModMask bits)`.
    pub(crate) fn x11_keysym_and_modifiers(parsed: &ParsedGlobalHotkey) -> Option<(u32, u16)> {
        let mut mask: u16 = 0;
        if parsed.modifiers.cmd_or_ctrl || parsed.modifiers.ctrl {
            mask |= u16::from(ModMask::CONTROL);
        }
        if parsed.modifiers.shift {
            mask |= u16::from(ModMask::SHIFT);
        }
        if parsed.modifiers.alt {
            mask |= u16::from(ModMask::M1);
        }
        if parsed.modifiers.super_key {
            mask |= u16::from(ModMask::M4);
        }
        let keysym: u32 = match parsed.key.as_str() {
            "Space" => 0x0020,
            "Tab" => 0xff09,
            "Return" | "Enter" => 0xff0d,
            "Escape" => 0xff1b,
            "Backspace" => 0xff08,
            "Delete" => 0xffff,
            "Insert" => 0xff63,
            "Up" => 0xff52,
            "Down" => 0xff54,
            "Left" => 0xff51,
            "Right" => 0xff53,
            "Home" => 0xff50,
            "End" => 0xff57,
            "PageUp" => 0xff55,
            "PageDown" => 0xff56,
            "`" | "Grave" => 0x0060,
            "-" | "Minus" => 0x002d,
            "=" | "Equal" => 0x003d,
            "[" => 0x005b,
            "]" => 0x005d,
            "\\" => 0x005c,
            ";" => 0x003b,
            "'" => 0x0027,
            "," => 0x002c,
            "." => 0x002e,
            "/" => 0x002f,
            // XK_F1 through XK_F24 are consecutive. A bare F is still a letter.
            other if other.starts_with('F') && other.len() > 1 => {
                let n = other[1..].parse::<u32>().ok()?;
                if !(1..=24).contains(&n) {
                    return None;
                }
                0xffbe + n - 1
            }
            other if other.len() == 1 => {
                let ch = other.chars().next()?;
                if ch.is_ascii_alphabetic() {
                    ch.to_ascii_lowercase() as u32
                } else if ch.is_ascii_digit() {
                    ch as u32
                } else {
                    return None;
                }
            }
            _ => return None,
        };
        Some((keysym, mask))
    }

    pub struct LinuxX11HotkeyBackend {
        tx: async_channel::Sender<()>,
        stop: Option<Arc<AtomicBool>>,
        thread: Option<std::thread::JoinHandle<()>>,
        grabbed: Option<(u8, u16)>,
    }

    impl LinuxX11HotkeyBackend {
        pub fn new(tx: async_channel::Sender<()>) -> Self {
            Self {
                tx,
                stop: None,
                thread: None,
                grabbed: None,
            }
        }
    }

    fn resolve_keycode<C: Connection>(conn: &C, keysym: u32) -> Result<u8, String> {
        let min_kc = conn.setup().min_keycode;
        let max_kc = conn.setup().max_keycode;
        let count = max_kc.saturating_sub(min_kc).saturating_add(1);
        let reply = conn
            .get_keyboard_mapping(min_kc, count)
            .map_err(|e| format!("X11 keyboard mapping request failed: {e}"))?
            .reply()
            .map_err(|e| format!("X11 keyboard mapping reply failed: {e}"))?;
        let per = reply.keysyms_per_keycode as usize;
        if per == 0 {
            return Err("X11 keyboard mapping returned zero keysyms per keycode".into());
        }
        for (idx, chunk) in reply.keysyms.chunks(per).enumerate() {
            if chunk.iter().any(|&ks| ks == keysym) {
                return Ok(min_kc.saturating_add(idx as u8));
            }
        }
        Err(format!("No X11 keycode mapped for keysym 0x{keysym:x}"))
    }

    const LOCK_MASKS: [u16; 4] = [
        0,
        2,      // Lock (CapsLock)
        16,     // Mod2 (NumLock)
        2 | 16, // Lock | Mod2
    ];

    impl OsGlobalHotkeyBackend for LinuxX11HotkeyBackend {
        fn is_live(&self) -> bool {
            self.grabbed.is_some()
        }

        fn register(&mut self, parsed: &ParsedGlobalHotkey) -> Result<(), String> {
            self.unregister();
            let (keysym, base_mask) = x11_keysym_and_modifiers(parsed)
                .ok_or_else(|| format!("Unsupported Linux X11 hotkey: {}", parsed.accelerator))?;
            let (conn, screen_num) = x11rb::connect(None).map_err(|e| {
                format!("Global hotkeys require an active X11 display ($DISPLAY unavailable: {e})")
            })?;
            let root = conn.setup().roots[screen_num].root;
            let keycode = resolve_keycode(&conn, keysym)?;

            for extra in LOCK_MASKS {
                let mask = ModMask::from(base_mask | extra);
                conn.grab_key(false, root, mask, keycode, GrabMode::ASYNC, GrabMode::ASYNC)
                    .map_err(|e| format!("X11 grab_key failed: {e}"))?
                    .check()
                    .map_err(|e| format!("Global hotkey already in use or rejected by X11: {e}"))?;
            }
            conn.flush()
                .map_err(|e| format!("X11 flush failed: {e}"))?;

            let stop = Arc::new(AtomicBool::new(false));
            let stop_c = Arc::clone(&stop);
            let tx = self.tx.clone();
            let handle = std::thread::spawn(move || {
                while !stop_c.load(Ordering::Acquire) {
                    match conn.poll_for_event() {
                        Ok(Some(Event::KeyPress(ev))) => {
                            if ev.detail == keycode {
                                let _ = tx.try_send(());
                            }
                        }
                        Ok(Some(_)) => {}
                        Ok(None) => std::thread::sleep(std::time::Duration::from_millis(25)),
                        Err(_) => break,
                    }
                }
                for extra in LOCK_MASKS {
                    let mask = ModMask::from(base_mask | extra);
                    let _ = conn.ungrab_key(keycode, root, mask);
                }
                let _ = conn.flush();
            });

            self.stop = Some(stop);
            self.thread = Some(handle);
            self.grabbed = Some((keycode, base_mask));
            Ok(())
        }

        fn unregister(&mut self) {
            if let Some(stop) = self.stop.take() {
                stop.store(true, Ordering::Release);
            }
            if let Some(handle) = self.thread.take() {
                let _ = handle.join();
            }
            self.grabbed = None;
        }
    }

    impl Drop for LinuxX11HotkeyBackend {
        fn drop(&mut self) {
            self.unregister();
        }
    }
}

#[cfg(all(not(any(windows, target_os = "macos")), any(test, not(target_os = "linux"))))]
struct NoopHotkeyBackend;

#[cfg(all(not(any(windows, target_os = "macos")), any(test, not(target_os = "linux"))))]
impl OsGlobalHotkeyBackend for NoopHotkeyBackend {
    fn is_live(&self) -> bool {
        false
    }

    fn register(&mut self, _parsed: &ParsedGlobalHotkey) -> Result<(), String> {
        Err("Global hotkeys are not supported on this platform".into())
    }

    fn unregister(&mut self) {}
}

pub struct GlobalHotkeyManager {
    enabled: bool,
    current_hotkey: Option<String>,
    current_accelerator: Option<String>,
    backend: Box<dyn OsGlobalHotkeyBackend>,
}

impl Global for GlobalHotkeyManager {}

impl GlobalHotkeyManager {
    pub fn with_backend(backend: Box<dyn OsGlobalHotkeyBackend>) -> Self {
        Self {
            enabled: false,
            current_hotkey: None,
            current_accelerator: None,
            backend,
        }
    }

    pub fn status(&self) -> GlobalHotkeyStatus {
        if !self.backend.is_live() {
            return GlobalHotkeyStatus { enabled: false, hotkey: None, accelerator: None };
        }
        GlobalHotkeyStatus {
            enabled: self.enabled,
            hotkey: self.current_hotkey.clone(),
            accelerator: self.current_accelerator.clone(),
        }
    }

    pub fn register(&mut self, hotkey_str: &str) -> GlobalHotkeyRegisterResult {
        let trimmed = hotkey_str.trim();
        let disable = trimmed.is_empty() || trimmed == "Disabled";
        if disable || !self.backend.supports_atomic_replace() {
            if let Err(err) = self.clear() {
                return self.failure(err);
            }
        }
        if disable {
            return GlobalHotkeyRegisterResult {
                success: true,
                enabled: false,
                accelerator: None,
                error: None,
            };
        }
        let Some(parsed) = parse_global_hotkey(trimmed) else {
            return self.failure("Invalid hotkey format".into());
        };
        match self.backend.register(&parsed) {
            Ok(()) => {
                self.enabled = true;
                self.current_hotkey = Some(trimmed.to_owned());
                self.current_accelerator = Some(parsed.accelerator.clone());
                GlobalHotkeyRegisterResult {
                    success: true,
                    enabled: true,
                    accelerator: Some(parsed.accelerator),
                    error: None,
                }
            }
            Err(err) => self.failure(err),
        }
    }

    fn failure(&self, error: String) -> GlobalHotkeyRegisterResult {
        let status = self.status();
        GlobalHotkeyRegisterResult {
            success: false,
            enabled: status.enabled,
            accelerator: status.accelerator,
            error: Some(error),
        }
    }

    fn clear(&mut self) -> Result<(), String> {
        if self.enabled || self.current_hotkey.is_some() {
            self.backend.try_unregister()?;
        }
        self.enabled = false;
        self.current_hotkey = None;
        self.current_accelerator = None;
        Ok(())
    }

    pub fn unregister(&mut self) {
        let _ = self.clear();
    }
}

pub const DEFAULT_GLOBAL_HOTKEY: &str = if cfg!(target_os = "macos") { "⌃ + `" } else { "Ctrl + `" };

/// Install the process-wide OS global hotkey listener wired to `tray::toggle_window_visibility`.
pub fn install(
    initial_hotkey: Option<&str>,
    #[cfg(windows)] hwnd: Option<windows_sys::Win32::Foundation::HWND>,
    cx: &mut App,
) {
    let (tx, rx) = async_channel::unbounded::<()>();
    #[cfg(target_os = "macos")]
    let backend: Box<dyn OsGlobalHotkeyBackend> =
        Box::new(macos_carbon::MacCarbonHotkeyBackend::new(tx));
    #[cfg(windows)]
    let backend: Box<dyn OsGlobalHotkeyBackend> = Box::new(windows::Backend::new(hwnd, tx));
    #[cfg(target_os = "linux")]
    let backend: Box<dyn OsGlobalHotkeyBackend> =
        Box::new(linux_x11::LinuxX11HotkeyBackend::new(tx));
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    let backend: Box<dyn OsGlobalHotkeyBackend> = {
        let _ = tx;
        Box::new(NoopHotkeyBackend)
    };
    let mut manager = GlobalHotkeyManager::with_backend(backend);
    if let Some(hotkey) = initial_hotkey {
        let _ = manager.register(hotkey);
    }
    cx.set_global(manager);
    cx.spawn(async move |cx| {
        while rx.recv().await.is_ok() {
            cx.update(crate::shell::tray::toggle_window_visibility);
        }
    })
    .detach();
}

pub fn sync_from_settings(enabled: bool, hotkey: Option<&str>, cx: &mut App) -> GlobalHotkeyRegisterResult {
    if !cx.has_global::<GlobalHotkeyManager>() {
        return GlobalHotkeyRegisterResult {
            success: false,
            enabled: false,
            accelerator: None,
            error: Some("Global hotkey manager not initialized".into()),
        };
    }
    let manager = cx.global_mut::<GlobalHotkeyManager>();
    if !enabled {
        return manager.register("Disabled");
    }
    let desired = hotkey
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "Disabled")
        .unwrap_or(DEFAULT_GLOBAL_HOTKEY);
    // Windows retries pending rollback cleanup before deduplicating the live key.
    if !manager.backend.supports_atomic_replace()
        && manager.enabled && manager.backend.is_live()
        && manager.current_hotkey.as_deref() == Some(desired)
    {
        return GlobalHotkeyRegisterResult {
            success: true,
            enabled: true,
            accelerator: manager.current_accelerator.clone(),
            error: None,
        };
    }
    manager.register(desired)
}

pub fn cleanup(cx: &mut App) {
    if cx.has_global::<GlobalHotkeyManager>() {
        cx.global_mut::<GlobalHotkeyManager>().unregister();
    }
}

#[cfg(test)]
mod key_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_replacement_and_disable_keep_the_live_binding() {
        struct PreservingBackend;
        impl OsGlobalHotkeyBackend for PreservingBackend {
            fn supports_atomic_replace(&self) -> bool { true }
            fn register(&mut self, parsed: &ParsedGlobalHotkey) -> Result<(), String> {
                if parsed.key == "F8" { Ok(()) } else { Err("busy".into()) }
            }
            fn unregister(&mut self) { panic!("unexpected release") }
            fn try_unregister(&mut self) -> Result<(), String> { Err("release failed".into()) }
        }
        let mut manager = GlobalHotkeyManager::with_backend(Box::new(PreservingBackend));
        assert!(manager.register("Ctrl + F8").success);
        let old = manager.status();
        for (key, error) in [("Ctrl + F9", "busy"), ("Disabled", "release failed")] {
            let result = manager.register(key);
            assert!(!result.success && result.enabled);
            assert_eq!(result.error.as_deref(), Some(error));
            assert_eq!(result.accelerator, old.accelerator);
            assert_eq!(manager.status(), old);
        }
    }

    struct MockBackend {
        registered: Vec<String>,
        unregistered_count: usize,
        fail_with: Option<String>,
    }

    impl OsGlobalHotkeyBackend for MockBackend {
        fn register(&mut self, parsed: &ParsedGlobalHotkey) -> Result<(), String> {
            if let Some(err) = self.fail_with.clone() {
                return Err(err);
            }
            self.registered.push(parsed.accelerator.clone());
            Ok(())
        }

        fn unregister(&mut self) {
            self.unregistered_count += 1;
        }
    }

    #[test]
    fn to_electron_accelerator_and_register_lifecycle_match_official_tests() {
        assert_eq!(to_electron_accelerator(""), None);
        assert_eq!(to_electron_accelerator("Disabled"), None);
        assert_eq!(
            to_electron_accelerator("⌘ + Space").as_deref(),
            Some("CommandOrControl+Space")
        );
        assert_eq!(
            to_electron_accelerator("⌃ + Shift + `").as_deref(),
            Some("Control+Shift+`")
        );
        assert_eq!(
            to_electron_accelerator("⌥ + ↑").as_deref(),
            Some("Alt+Up")
        );
        assert_eq!(
            to_electron_accelerator("Ctrl + f12").as_deref(),
            Some("Control+F12")
        );
        assert_eq!(
            to_electron_accelerator("Win + ↵").as_deref(),
            Some("Super+Return")
        );

        let backend = MockBackend {
            registered: Vec::new(),
            unregistered_count: 0,
            fail_with: None,
        };
        let mut mgr = GlobalHotkeyManager::with_backend(Box::new(backend));
        let res = mgr.register("⌘ + Space");
        assert!(res.success && res.enabled);
        assert_eq!(res.accelerator.as_deref(), Some("CommandOrControl+Space"));
        assert_eq!(
            mgr.status(),
            GlobalHotkeyStatus {
                enabled: true,
                hotkey: Some("⌘ + Space".into()),
                accelerator: Some("CommandOrControl+Space".into()),
            }
        );

        let dis = mgr.register("Disabled");
        assert!(dis.success && !dis.enabled);
        assert_eq!(mgr.status().enabled, false);

        // Failure case preserves disabled status
        let fail_backend = MockBackend {
            registered: Vec::new(),
            unregistered_count: 0,
            fail_with: Some("Hotkey may be in use by another application".into()),
        };
        let mut fail_mgr = GlobalHotkeyManager::with_backend(Box::new(fail_backend));
        let err = fail_mgr.register("Ctrl + Shift + Space");
        assert!(!err.success && !err.enabled);
        assert!(err.error.as_deref().unwrap().contains("in use"));
    }

    #[test]
    fn quake_mode_toggle_window_visibility_decision_matrix_matches_official_tests() {
        // Minimized wins even if is_visible reports true
        assert_eq!(
            decide_toggle_window_visibility(true, true, true),
            ToggleWindowDecision::RestoreAndFocus
        );
        assert_eq!(
            decide_toggle_window_visibility(true, false, false),
            ToggleWindowDecision::RestoreAndFocus
        );
        // Visible + focused -> hide respecting macOS fullscreen
        assert_eq!(
            decide_toggle_window_visibility(false, true, true),
            ToggleWindowDecision::HideRespectingMacFullscreen
        );
        // Visible + unfocused -> bring to front / focus
        assert_eq!(
            decide_toggle_window_visibility(false, true, false),
            ToggleWindowDecision::Focus
        );
        // Hidden -> show and focus
        assert_eq!(
            decide_toggle_window_visibility(false, false, false),
            ToggleWindowDecision::ShowAndFocus
        );
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    #[test]
    fn noop_backend_reports_unsupported_and_not_live() {
        let mut manager = GlobalHotkeyManager::with_backend(Box::new(NoopHotkeyBackend));
        let res = manager.register("Ctrl + F8");
        assert!(!res.success);
        assert!(!res.enabled);
        assert!(res.error.as_deref().is_some_and(|e| e.contains("not supported")));
        let status = manager.status();
        assert!(!status.enabled);
        assert!(status.hotkey.is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn win02_linux_x11_keysym_and_modifier_mapping() {
        use x11rb::protocol::xproto::ModMask;
        let parsed = parse_global_hotkey("Ctrl + Shift + `").unwrap();
        let (ks, mask) = linux_x11::x11_keysym_and_modifiers(&parsed).unwrap();
        assert_eq!(ks, 0x0060);
        assert_eq!(
            mask,
            u16::from(ModMask::CONTROL) | u16::from(ModMask::SHIFT)
        );

        let f8 = parse_global_hotkey("Alt + F8").unwrap();
        let (ks_f8, mask_f8) = linux_x11::x11_keysym_and_modifiers(&f8).unwrap();
        assert_eq!(ks_f8, 0xffc5);
        assert_eq!(mask_f8, u16::from(ModMask::M1));

        let k = parse_global_hotkey("Ctrl + K").unwrap();
        let (ks_k, mask_k) = linux_x11::x11_keysym_and_modifiers(&k).unwrap();
        assert_eq!(ks_k, b'k' as u32);
        assert_eq!(mask_k, u16::from(ModMask::CONTROL));
    }
}
