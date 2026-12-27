use super::{OsGlobalHotkeyBackend, ParsedGlobalHotkey};
use async_channel::Sender;
use std::{cell::RefCell, collections::HashMap, thread};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Input::KeyboardAndMouse::*,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{WM_HOTKEY, WM_NCDESTROY},
    },
};

fn binding(parsed: &ParsedGlobalHotkey) -> Option<(u32, u32)> {
    let m = parsed.modifiers;
    let mut flags = MOD_NOREPEAT;
    if m.ctrl || m.cmd_or_ctrl {
        flags |= MOD_CONTROL;
    }
    if m.alt {
        flags |= MOD_ALT;
    }
    if m.shift {
        flags |= MOD_SHIFT;
    }
    if m.super_key {
        flags |= MOD_WIN;
    }
    let vk = match parsed.key.as_str() {
        "`" => VK_OEM_3,
        "-" => VK_OEM_MINUS,
        "=" => VK_OEM_PLUS,
        "[" => VK_OEM_4,
        "]" => VK_OEM_6,
        "\\" => VK_OEM_5,
        ";" => VK_OEM_1,
        "'" => VK_OEM_7,
        "," => VK_OEM_COMMA,
        "." => VK_OEM_PERIOD,
        "/" => VK_OEM_2,
        "Space" => VK_SPACE,
        "Return" => VK_RETURN,
        "Tab" => VK_TAB,
        "Backspace" => VK_BACK,
        "Escape" => VK_ESCAPE,
        "Delete" => VK_DELETE,
        "Insert" => VK_INSERT,
        "Up" => VK_UP,
        "Down" => VK_DOWN,
        "Left" => VK_LEFT,
        "Right" => VK_RIGHT,
        "Home" => VK_HOME,
        "End" => VK_END,
        "PageUp" => VK_PRIOR,
        "PageDown" => VK_NEXT,
        s if s.len() == 1 && s.as_bytes()[0].is_ascii_alphanumeric() => {
            s.as_bytes()[0].to_ascii_uppercase() as u16
        }
        s => match s.strip_prefix('F')?.parse::<u16>().ok()? {
            n @ (1..=11 | 13..=24) => VK_F1 + n - 1, // F12 is reserved for the debugger.
            _ => return None,
        },
    };
    Some((flags, vk.into()))
}

// The main window owns the callback even when the tray icon is disabled.
// Never pass a pointer to the movable backend through the subclass.
thread_local! {
    static SENDERS: RefCell<HashMap<(HWND, usize), Option<Sender<()>>>> = RefCell::default();
}

fn detach(hwnd: HWND, id: usize, destroying: bool) -> Result<(), String> {
    if !SENDERS.with_borrow(|map| map.contains_key(&(hwnd, id))) {
        return Ok(());
    }
    unsafe {
        if UnregisterHotKey(hwnd, id as i32) == 0 && !destroying {
            return Err(format!(
                "UnregisterHotKey: {}",
                std::io::Error::last_os_error()
            ));
        }
        RemoveWindowSubclass(hwnd, Some(dispatch), id);
    }
    SENDERS.with_borrow_mut(|map| map.remove(&(hwnd, id)));
    Ok(())
}

unsafe extern "system" fn dispatch(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    if msg == WM_HOTKEY && wp == id {
        if let Some(tx) = SENDERS.with_borrow(|map| map.get(&(hwnd, id)).cloned().flatten()) {
            let _ = tx.try_send(());
        }
        return 0;
    }
    if msg == WM_NCDESTROY {
        let _ = detach(hwnd, id, true);
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

pub(super) struct Backend {
    hwnd: usize,
    owner: thread::ThreadId,
    sender: Sender<()>,
    active: Option<(usize, (u32, u32))>,
    pending_cleanup: Option<usize>,
}

impl Backend {
    pub(super) fn new(hwnd: Option<HWND>, sender: Sender<()>) -> Self {
        Self {
            hwnd: hwnd.unwrap_or_default() as usize,
            owner: thread::current().id(),
            sender,
            active: None,
            pending_cleanup: None,
        }
    }

    fn retry_cleanup(&mut self) -> Result<(), String> {
        if let Some(id) = self.pending_cleanup {
            detach(self.hwnd as HWND, id, false)?;
            self.pending_cleanup = None;
        }
        Ok(())
    }
}

impl OsGlobalHotkeyBackend for Backend {
    fn supports_atomic_replace(&self) -> bool {
        true
    }

    fn is_live(&self) -> bool {
        self.active.is_some_and(|(id, _)| {
            SENDERS.with_borrow(|map| map.contains_key(&(self.hwnd as HWND, id)))
        })
    }

    fn register(&mut self, parsed: &ParsedGlobalHotkey) -> Result<(), String> {
        if self.hwnd == 0 || self.owner != thread::current().id() {
            return Err("Global hotkey requires the main window thread".into());
        }
        let (flags, vk) =
            binding(parsed).ok_or_else(|| format!("Unsupported Windows hotkey: {}", parsed.key))?;
        self.retry_cleanup()?;
        if let Some((_, current)) = self.active {
            if !self.is_live() {
                return Err("Global hotkey window was destroyed".into());
            }
            if current == (flags, vk) {
                return Ok(());
            }
        }
        let hwnd = self.hwnd as HWND;
        // Rotate application IDs so a queued message cannot trigger the next binding.
        thread_local! { static NEXT: std::cell::Cell<usize> = const { std::cell::Cell::new(0x4000) }; }
        let id = NEXT.with(|next| {
            loop {
                let id = next.get();
                next.set(if id == 0xbfff { 0x4000 } else { id + 1 });
                if !SENDERS.with_borrow(|map| map.contains_key(&(hwnd, id))) {
                    break id;
                }
            }
        });
        unsafe {
            if SetWindowSubclass(hwnd, Some(dispatch), id, 0) == 0 {
                return Err("Could not attach global hotkey to main window".into());
            }
            if RegisterHotKey(hwnd, id as i32, flags, vk) == 0 {
                let error = std::io::Error::last_os_error();
                RemoveWindowSubclass(hwnd, Some(dispatch), id);
                return Err(format!("RegisterHotKey: {error}"));
            }
        }
        // Keep the candidate silent until the old registration has been released.
        SENDERS.with_borrow_mut(|map| map.insert((hwnd, id), None));
        if let Some((old, _)) = self.active {
            if let Err(error) = detach(hwnd, old, false) {
                self.pending_cleanup = Some(id);
                if let Err(rollback) = self.retry_cleanup() {
                    return Err(format!("{error}; rollback: {rollback}"));
                }
                return Err(error);
            }
        }
        SENDERS.with_borrow_mut(|map| map.insert((hwnd, id), Some(self.sender.clone())));
        self.active = Some((id, (flags, vk)));
        Ok(())
    }

    fn try_unregister(&mut self) -> Result<(), String> {
        if self.owner != thread::current().id() {
            return Err("Global hotkey requires the main window thread".into());
        }
        self.retry_cleanup()?;
        if let Some((id, _)) = self.active {
            detach(self.hwnd as HWND, id, false)?;
            self.active = None;
        }
        Ok(())
    }

    fn unregister(&mut self) {
        let _ = self.try_unregister();
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        self.unregister();
    }
}

#[test]
fn windows_accelerators() {
    let parse = |s| binding(&super::parse_global_hotkey(s).unwrap());
    assert_eq!(parse("Ctrl + `"), Some((0x4002, 0xc0)));
    assert_eq!(parse("Ctrl + a"), parse("CommandOrControl + A"));
    assert_eq!(parse("Cmd + Alt + Shift + f24"), Some((0x4007, 0x87)));
    assert_eq!(parse("Win + a"), Some((0x4008, 0x41)));
    assert_eq!(parse("Ctrl + F12"), None);
    assert_eq!(parse("Alt + F25"), None);
}
