//! TrayPanel.tsx: one auxiliary panel backed by the live main window.
use super::*;
use crate::chrome::i18n::Messages;
#[cfg(any(test, windows, target_os = "macos"))]
use gpui_kit::{assets::IconName, component::Icon};
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
mod linux_menu;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub(crate) use macos::native_window;
#[cfg(target_os = "macos")]
mod editor_quit;
#[cfg(target_os = "macos")]
mod reopen;
#[cfg(any(test, windows, target_os = "macos"))]
mod placement;
pub(super) mod transfer_quit;
#[cfg(windows)]
mod windows;
enum TrayEvent {
    #[cfg(target_os = "macos")]
    Quit,
    #[cfg(target_os = "linux")]
    Menu(linux::Choice),
    #[cfg(any(test, windows, target_os = "macos"))]
    Panel(Location),
    #[cfg(any(windows, all(target_os = "macos", not(test))))]
    Main,
    #[cfg(all(target_os = "macos", not(test)))]
    Hidden,
}

#[derive(Clone, Copy)]
#[cfg(any(test, windows, target_os = "macos"))]
struct Location {
    bounds: Bounds<Pixels>,
    display: Option<DisplayId>,
}

struct Tray {
    main: AnyWindowHandle,
    owner: WeakEntity<NetcattyShell>,
    #[cfg(any(test, windows, target_os = "macos"))]
    appearance: Entity<AppearanceStore>,
    panel: Option<AnyWindowHandle>,
    close_to_tray: bool,
    icon_requested: bool,
    #[cfg(target_os = "macos")]
    pending_hide: Option<gpui_kit::Task<()>>,
    #[cfg(target_os = "macos")]
    editor_quit: Option<Subscription>,
    events: async_channel::Sender<TrayEvent>,
    #[cfg(target_os = "macos")]
    icon: Option<macos::StatusItem>,
    #[cfg(windows)]
    icon: Option<windows::StatusItem>,
    #[cfg(target_os = "linux")]
    icon: Option<linux::StatusItem>,
    #[cfg(target_os = "linux")]
    _menu_updates: Subscription,
}
impl Global for Tray {}

pub(crate) fn install(main: AnyWindowHandle, owner: Entity<NetcattyShell>, cx: &mut App) {
    let (events, receive) = async_channel::unbounded();
    #[cfg(all(target_os = "macos", not(test)))]
    editor_quit::install(events.clone());
    let preferences = owner
        .read(cx)
        .settings_runtime
        .as_ref()
        .and_then(|r| r.settings().extras.get("systemPrefs"))
        .and_then(|v| v.as_object());
    let close_to_tray = preferences
        .and_then(|p| p.get("closeToTray"))
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let visible = preferences
        .and_then(|p| p.get("showTrayIcon"))
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let hotkey_enabled = preferences
        .and_then(|p| p.get("globalHotkeyEnabled"))
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let initial_hotkey = hotkey_enabled.then(|| {
        preferences
            .and_then(|p| p.get("globalHotkey"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(crate::shell::global_hotkey::DEFAULT_GLOBAL_HOTKEY)
            .to_owned()
    });
    crate::shell::global_hotkey::install(
        initial_hotkey.as_deref(),
        #[cfg(windows)]
        main.update(cx, |_, w, _| win_handle(w)).ok().flatten(),
        cx,
    );
    #[cfg(target_os = "linux")]
    let menu_updates = cx.observe(&owner, |_, cx| linux_menu::refresh(cx));
    cx.set_global(Tray {
        main,
        owner: owner.downgrade(),
        #[cfg(any(test, windows, target_os = "macos"))]
        appearance: owner.read(cx).appearance.clone(),
        panel: None,
        close_to_tray,
        icon_requested: visible,
        #[cfg(target_os = "macos")]
        pending_hide: None,
        #[cfg(target_os = "macos")]
        editor_quit: None,
        events,
        icon: None,
        #[cfg(target_os = "linux")]
        _menu_updates: menu_updates,
    });
    bind_primary(main, &owner, cx);
    set_visible(visible, cx);
    #[cfg(target_os = "linux")]
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(1))
                .await;
            let res = main.update(cx, |_, _, cx| {
                if cx.try_global::<Tray>().is_some_and(|t| t.icon_requested) {
                    linux_menu::refresh(cx);
                }
            });
            if res.is_err() {
                break;
            }
        }
    })
    .detach();
    cx.spawn(async move |cx| {
        while let Ok(event) = receive.recv().await {
            match event {
                #[cfg(target_os = "macos")]
                TrayEvent::Quit => {
                    if cx.update(transfer_quit::mac_ready) {
                        editor_quit::finish();
                    }
                }
                #[cfg(any(test, windows, target_os = "macos"))]
                TrayEvent::Panel(location) => cx.update(|cx| toggle(location, cx)),
                #[cfg(target_os = "linux")]
                TrayEvent::Menu(choice) => cx.update(|cx| linux_menu::act(choice, cx)),
                #[cfg(any(windows, all(target_os = "macos", not(test))))]
                TrayEvent::Main => cx.update(show_main),
                #[cfg(all(target_os = "macos", not(test)))]
                TrayEvent::Hidden => cx.update(reopen::lock_hidden),
            }
        }
    })
    .detach();
}

fn bind_primary(main: AnyWindowHandle, owner: &Entity<NetcattyShell>, cx: &mut App) {
    let tray = cx.global_mut::<Tray>();
    tray.main = main;
    tray.owner = owner.downgrade();
    register_main_window(main, owner.downgrade(), super::ShellWindowRole::Primary, cx);
    let _ = main.update(cx, |_, w, cx| {
        w.on_window_should_close(cx, should_close_main);
    });
}

/// Ordered MRU registry of all live main (`Primary` + `SessionPeer`) shell windows (`WIN-01`).
#[derive(Default)]
pub(crate) struct MainWindowRegistry {
    entries: Vec<(AnyWindowHandle, WeakEntity<NetcattyShell>, super::ShellWindowRole)>,
}

impl Global for MainWindowRegistry {}

impl MainWindowRegistry {
    fn prune(&mut self, live: &[AnyWindowHandle]) {
        self.entries
            .retain(|(handle, weak, _)| live.contains(handle) && weak.upgrade().is_some());
    }

    fn upsert(
        &mut self,
        handle: AnyWindowHandle,
        shell: WeakEntity<NetcattyShell>,
        role: super::ShellWindowRole,
    ) {
        self.entries.retain(|(h, _, _)| *h != handle);
        self.entries.insert(0, (handle, shell, role));
    }

    fn bump(&mut self, handle: AnyWindowHandle) {
        if let Some(pos) = self.entries.iter().position(|(h, _, _)| *h == handle) {
            let entry = self.entries.remove(pos);
            self.entries.insert(0, entry);
        }
    }
}

pub(super) fn register_main_window(
    handle: AnyWindowHandle,
    shell: WeakEntity<NetcattyShell>,
    role: super::ShellWindowRole,
    cx: &mut App,
) {
    let live = cx.windows();
    if !cx.has_global::<MainWindowRegistry>() {
        cx.set_global(MainWindowRegistry::default());
    }
    cx.update_global::<MainWindowRegistry, _>(|reg, _| {
        reg.prune(&live);
        reg.upsert(handle, shell, role);
    });
}

#[allow(dead_code)]
pub(crate) fn focus_main_window(handle: AnyWindowHandle, cx: &mut App) {
    let live = cx.windows();
    if cx.has_global::<MainWindowRegistry>() {
        cx.update_global::<MainWindowRegistry, _>(|reg, _| {
            reg.prune(&live);
            reg.bump(handle);
        });
    }
}

/// Returns `true` if ANY live `Primary` or `SessionPeer` window has unsaved editors (`WIN-01`).
pub(crate) fn any_window_has_unsaved_editors(cx: &App) -> bool {
    let live = cx.windows();
    if let Some(reg) = cx.try_global::<MainWindowRegistry>() {
        for (handle, weak, _) in &reg.entries {
            if !live.contains(handle) {
                continue;
            }
            if let Some(shell) = weak.upgrade() {
                if shell.read(cx).editor_blocks_close() {
                    return true;
                }
            }
        }
    }
    primary_shell(cx).is_some_and(|shell| shell.read(cx).editor_blocks_close())
}

/// Unlike interactive quit, installation must never pause transfers implicitly.
pub(crate) fn update_exit_ready(settings: AnyWindowHandle, cx: &mut App) -> bool {
    let mut found = false;
    let windows = cx.windows();
    if !windows.contains(&settings) { return false; }
    for handle in windows {
        if handle == settings { continue; }
        let Ok(Some(view)) = handle.update(cx, |_, w, cx| {
            Some(w.root::<gpui_kit::base::Root>().flatten()?.read(cx).view().clone())
        }) else { return false; };
        let Ok(owner) = view.downcast::<NetcattyShell>() else {
            return false;
        };
        let shell = owner.read(cx);
        if shell.editor_blocks_close() || shell.app_locked || shell.is_quitting
            || shell.sftp_state.close_pause.is_some() || shell.sftp_state.active_transfers_count() != 0 {
            return false;
        }
        found = true;
    }
    found
}

pub(super) fn primary_shell(cx: &App) -> Option<Entity<NetcattyShell>> {
    let tray = cx.try_global::<Tray>()?;
    cx.windows().contains(&tray.main).then(|| tray.owner.upgrade()).flatten()
}

fn guard_chat_copies(owner: &Entity<NetcattyShell>, w: &mut Window, cx: &mut App) -> bool {
    use crate::chrome::side_panel::ai_chat::recovery;
    let shell = owner.read(cx);
    let dir = shell.vault_runtime.as_ref().map(VaultRuntime::root_dir);
    let Some(queue) = recovery::pending(dir, cx) else { return false };
    if !shell.app_locked {
        recovery::prompt(queue, w, cx);
    }
    true
}

/// A session window only owns its own sessions and editors. The tray tracks the primary.
pub(crate) fn should_close_shell(window: &mut Window, cx: &mut App) -> bool {
    let shell = window.root::<gpui_kit::base::Root>().flatten()
        .and_then(|root| root.read(cx).view().clone().downcast::<NetcattyShell>().ok());
    if let Some(shell) = shell.filter(|shell| shell.read(cx).window_role == super::ShellWindowRole::SessionPeer) {
        let allowed = shell.update(cx, |peer, cx| peer.allow_content_close(window.window_handle(), cx));
        if allowed { finish_shell_close(&shell, cx); }
        return allowed;
    }
    should_close_main(window, cx)
}

pub(crate) fn should_close_main(w: &mut Window, cx: &mut App) -> bool {
    let Some(owner) = cx.try_global::<Tray>().and_then(|t| t.owner.upgrade()) else {
        return !hide_on_close(w, cx);
    };
    // Hiding keeps the source and all writers alive. If the tray is not
    // available, continue through the same guards as a session window.
    if !owner.read(cx).is_quitting && cx.global::<Tray>().close_to_tray && hide_on_close(w, cx) {
        return false;
    }
    if !owner.update(cx, |s, cx| s.allow_content_close(w.window_handle(), cx)) {
        return false;
    }
    if guard_chat_copies(&owner, w, cx) { return false; }

    #[cfg(target_os = "macos")]
    {
        let tray = cx.global_mut::<Tray>();
        tray.pending_hide = None;
        if let Some(panel) = tray.panel.take() {
            let _ = panel.update(cx, |_, w, _| w.remove_window());
        }
    }
    finish_shell_close(&owner, cx);
    true
}

fn finish_shell_close(owner: &Entity<NetcattyShell>, cx: &mut App) {
    // Persist the primary snapshot before releasing exactly this shell's sessions.
    let editor_win = owner.update(cx, |s, cx| {
        s.finish_command_history(cx);
        s.flush_sidebar_note_draft(cx);
        s.persist_session_tabs(cx);
        s.is_quitting = true;
        s.sftp_controller.interrupt_window_transfers();
        s.workspace_controller.close_all(cx);
        s.finish_desktop_logs_on_close();
        s.close_all_terminal_popups(cx);
        crate::chrome::settings::close_settings_window(
            s.settings_profile(), cx.entity_id(), s.window_role == super::ShellWindowRole::Primary, cx,
        );
        s.editor_window.take()
    });
    if let Some(handle) = editor_win {
        let _ = handle.update(cx, |_, ew, _| ew.remove_window());
    }
}

/// Official Quake-mode global hotkey toggle (`globalShortcutBridge.cjs:1003-1026`, `11d1-064`).
pub(crate) fn toggle_window_visibility(cx: &mut App) {
    use crate::shell::global_hotkey::{ToggleWindowDecision, decide_toggle_window_visibility};

    // Electron toggles an existing window only. Dock and tray Open can create one.
    #[cfg(target_os = "macos")]
    let Some((main, _)) = reopen::live_main(cx) else { return };
    #[cfg(not(target_os = "macos"))]
    let Some(main) = cx.try_global::<Tray>().map(|t| t.main) else {
        return;
    };
    #[cfg(not(target_os = "macos"))]
    let owner = cx.try_global::<Tray>().and_then(|t| t.owner.upgrade());
    let _ = main.update(cx, |_, w, cx| {
        #[cfg(target_os = "macos")]
        let (is_minimized, is_visible, is_focused) = {
            if let Some(native) = macos::native_window(w) {
                (
                    native.isMiniaturized(),
                    native.isVisible(),
                    w.is_window_active() || native.isKeyWindow(),
                )
            } else {
                (false, true, w.is_window_active())
            }
        };
        #[cfg(windows)]
        let (is_minimized, is_visible, is_focused) = {
            let Some(hwnd) = win_handle(w) else { return };
            windows::visibility::window_state(hwnd)
        };
        #[cfg(not(any(target_os = "macos", windows)))]
        let (is_minimized, is_visible, is_focused) = (false, true, w.is_window_active());

        match decide_toggle_window_visibility(is_minimized, is_visible, is_focused) {
            ToggleWindowDecision::RestoreAndFocus
            | ToggleWindowDecision::Focus
            | ToggleWindowDecision::ShowAndFocus => {
                focus_window(w, cx);
            }
            ToggleWindowDecision::HideRespectingMacFullscreen => {
                #[cfg(target_os = "macos")]
                {
                    hide_main(w, cx, HideSource::GlobalHotkey);
                }
                #[cfg(not(target_os = "macos"))]
                {
                    let _ = set_window_visible(w, false);
                    if let Some(ref owner) = owner {
                        owner.update(cx, |s, cx| s.lock_on_background_hide(cx));
                    }
                }
            }
        }
    });
}

pub(crate) fn set_close_to_tray(enabled: bool, cx: &mut App) {
    if cx.try_global::<Tray>().is_some() {
        let tray = cx.global_mut::<Tray>();
        tray.close_to_tray = enabled;
        #[cfg(target_os = "macos")]
        if !enabled {
            tray.pending_hide = None;
        }
    }
}

pub(crate) fn show_main(cx: &mut App) {
    #[cfg(target_os = "macos")]
    let Some(main) = reopen::ensure_main(cx, |appearance, cx| {
        crate::open_main_window(appearance, false, cx)
    }) else { return };
    #[cfg(not(target_os = "macos"))]
    let Some(main) = cx.try_global::<Tray>().map(|t| t.main) else { return };
    let _ = main.update(cx, |_, w, cx| focus_window(w, cx));
}

fn focus_window(w: &mut Window, cx: &mut App) {
    #[cfg(target_os = "macos")]
    {
        cx.global_mut::<Tray>().pending_hide = None;
        if let Some(native) = macos::native_window(w) {
            if native.isMiniaturized() {
                native.deminiaturize(None);
            }
        }
    }
    #[cfg(any(windows, target_os = "linux"))]
    set_window_visible(w, true);
    cx.activate(true);
    w.activate_window();
}

#[cfg(target_os = "macos")]
fn hide_on_close(w: &mut Window, cx: &mut App) -> bool {
    hide_main(w, cx, HideSource::Close)
}

#[cfg(target_os = "macos")]
enum HideSource {
    Close,
    GlobalHotkey,
}

#[cfg(target_os = "macos")]
impl HideSource {
    fn allowed(self, close_to_tray: bool, icon_failed: bool) -> bool {
        matches!(self, Self::GlobalHotkey) || (close_to_tray && !icon_failed)
    }
}

#[cfg(all(test, target_os = "macos"))]
#[core::prelude::v1::test]
fn global_hotkey_can_exit_fullscreen_and_hide_without_close_to_tray() {
    for enabled in [false, true] {
        for failed in [false, true] {
            assert!(HideSource::GlobalHotkey.allowed(enabled, failed));
            assert_eq!(HideSource::Close.allowed(enabled, failed), enabled && !failed);
        }
    }
}

#[cfg(target_os = "macos")]
fn hide_main(w: &mut Window, cx: &mut App, source: HideSource) -> bool {
    let Some(tray) = cx.try_global::<Tray>() else {
        return false;
    };
    let icon_failed = tray.icon.is_none() && tray.icon_requested;
    if !source.allowed(tray.close_to_tray, icon_failed) {
        return false;
    }
    let main = w.window_handle();
    let Some(owner) = cx.try_global::<MainWindowRegistry>().and_then(|reg| {
        reg.entries.iter().find(|(handle, _, _)| *handle == main)?.1.upgrade()
    }) else {
        return false;
    };
    let Some(native) = macos::native_window(w) else {
        return false;
    };
    if let Some(settings) = owner
        .read(cx)
        .settings_window(cx)
        .filter(|_| HideSource::Close.allowed(tray.close_to_tray, icon_failed))
    {
        let _ = settings.update(cx, |_, w, _| {
            if let Some(native) = macos::native_window(w) {
                native.orderOut(None);
            }
        });
    }
    if cx.global::<Tray>().pending_hide.is_some() {
        return true;
    }
    if w.is_fullscreen() {
        let exit = macos::ExitObserver::new(&native);
        w.toggle_fullscreen();
        let task = cx.spawn(async move |cx| {
            let left = exit.receive.recv();
            let watchdog = cx
                .background_executor()
                .timer(std::time::Duration::from_secs(5));
            futures::pin_mut!(left, watchdog);
            let _ = futures::future::select(left, watchdog).await;
            cx.background_executor()
                .timer(std::time::Duration::from_millis(300))
                .await;
            let _ = main.update(cx, |_, w, cx| {
                if let Some(native) = macos::native_window(w) {
                    native.orderOut(None);
                    owner.update(cx, |s, cx| s.lock_on_background_hide(cx));
                }
                cx.global_mut::<Tray>()
                    .pending_hide
                    .take()
                    .map(|task| task.detach());
            });
        });
        cx.global_mut::<Tray>().pending_hide = Some(task);
    } else {
        native.orderOut(None);
        owner.update(cx, |s, cx| s.lock_on_background_hide(cx));
    }
    true
}

#[cfg(windows)]
fn win_handle(w: &Window) -> Option<windows_sys::Win32::Foundation::HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(w).ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get() as _),
        _ => None,
    }
}

#[cfg(windows)]
pub(crate) fn set_window_visible(w: &Window, visible: bool) -> bool {
    win_handle(w).is_some_and(|hwnd| windows::visibility::set_visible(hwnd, visible))
}

#[cfg(any(windows, target_os = "linux"))]
fn hide_on_close(w: &mut Window, cx: &mut App) -> bool {
    let Some(tray) = cx.try_global::<Tray>() else {
        return false;
    };
    #[cfg(windows)]
    let available = tray.icon.is_some();
    #[cfg(target_os = "linux")]
    let available = tray.icon.as_ref().is_some_and(|i| i.online());
    if !tray.close_to_tray || (tray.icon_requested && !available) {
        return false;
    }
    let Some(owner) = tray.owner.upgrade() else {
        return false;
    };
    if !set_window_visible(w, false) {
        return false;
    }
    if let Some(settings) = owner.read(cx).settings_window(cx) {
        let _ = settings.update(cx, |_, w, _| set_window_visible(w, false));
    }
    owner.update(cx, |s, cx| s.lock_on_background_hide(cx));
    true
}

#[cfg(windows)]
pub(crate) fn update_icon(variant: &'static crate::app_icon::Variant, cx: &App) {
    if let Some(icon) = cx.try_global::<Tray>().and_then(|t| t.icon.as_ref()) {
        icon.set_variant((variant.id != "original").then_some(variant.platform_bytes));
    }
}

#[cfg(windows)]
fn windows_item(cx: &mut App) -> Option<windows::StatusItem> {
    let tray = cx.global::<Tray>();
    let send = tray.events.clone();
    let hwnd = tray.main.update(cx, |_, w, _| win_handle(w)).ok()??;
    let variant = crate::app_icon::resolve(
        cx.try_global::<crate::app_icon::ActiveIcon>()
            .map_or("original", |i| i.0),
    );
    windows::StatusItem::new(
        hwnd,
        (variant.id != "original").then_some(variant.platform_bytes),
        move |event| {
            let action = match event {
                windows::Event::Main => TrayEvent::Main,
                windows::Event::Panel {
                    monitor,
                    anchor,
                    work,
                    scale,
                } => {
                    let rect = |r: windows_sys::Win32::Foundation::RECT| {
                        Bounds::new(
                            point(px(r.left as f32 / scale), px(r.top as f32 / scale)),
                            size(
                                px((r.right - r.left) as f32 / scale),
                                px((r.bottom - r.top) as f32 / scale),
                            ),
                        )
                    };
                    TrayEvent::Panel(Location {
                        bounds: placement::place(rect(anchor), rect(work)),
                        display: Some(DisplayId::new(monitor)),
                    })
                }
            };
            let _ = send.try_send(action);
        },
    )
}

/// Check the installed recovery route, not the saved tray preference.
pub(crate) fn can_restore_hidden(cx: &App) -> bool {
    let Some(tray) = cx.try_global::<Tray>() else { return false };
    if tray.owner.upgrade().is_none() || !cx.windows().contains(&tray.main) {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        // install() binds the Dock reopen delegate before publishing Tray.
        tray.icon.is_some() || (!cfg!(test) && reopen::live_main(cx).is_some())
    }
    #[cfg(windows)]
    { tray.icon.is_some() }
    #[cfg(target_os = "linux")]
    { tray.icon.as_ref().is_some_and(|i| i.online()) }
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    false
}

pub(crate) fn set_visible(visible: bool, cx: &mut App) {
    let Some(tray) = cx.try_global::<Tray>() else {
        return;
    };
    if !visible {
        if let Some(handle) = tray.panel {
            let _ = handle.update(cx, |_, w, _| w.remove_window());
        }
    }
    let tray = cx.global_mut::<Tray>();
    tray.icon_requested = visible;
    #[cfg(target_os = "macos")]
    if visible {
        if tray.icon.is_none() {
            tray.icon = macos::StatusItem::new(tray.events.clone());
        }
    } else {
        tray.icon = None;
    }
    #[cfg(windows)]
    if visible {
        if tray.icon.is_none() {
            let item = windows_item(cx);
            cx.global_mut::<Tray>().icon = item;
        }
    } else {
        tray.icon = None;
    }
    #[cfg(target_os = "linux")]
    if !visible {
        tray.icon = None;
    } else if tray.icon.is_none() {
        let send = tray.events.clone();
        let item = linux::StatusItem::new(
            &TokioRuntime::handle(cx),
            linux_menu::snapshot(cx),
            move |choice| {
                let _ = send.try_send(TrayEvent::Menu(choice));
            },
        );
        cx.global_mut::<Tray>().icon = Some(item);
    }
}

#[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
pub(crate) fn observed_panel(cx: &mut App) -> AnyWindowHandle {
    cx.global::<Tray>().panel.expect("status item did not open the panel")
}

#[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
pub(crate) fn probe_panel(cx: &mut App) -> AnyWindowHandle {
    let bounds = Bounds::centered(None, size(px(360.), px(520.)), cx);
    toggle(Location { bounds, display: None }, cx);
    cx.global::<Tray>().panel.unwrap()
}

#[cfg(any(test, windows, target_os = "macos"))]
fn toggle(location: Location, cx: &mut App) {
    if let Some(handle) = cx.global_mut::<Tray>().panel.take() {
        if handle.update(cx, |_, w, _| w.remove_window()).is_ok() {
            return;
        }
    }
    let tray = cx.global::<Tray>();
    #[cfg(target_os = "macos")]
    let (main, owner) = reopen::live_main(cx)
        .map(|(main, owner)| (main, Some(owner)))
        .unwrap_or((tray.main, None));
    #[cfg(not(target_os = "macos"))]
    let (main, owner) = (tray.main, tray.owner.upgrade());
    let options = WindowOptions {
        titlebar: None,
        kind: WindowKind::PopUp,
        display_id: location.display,
        window_bounds: Some(WindowBounds::Windowed(location.bounds)),
        is_resizable: false,
        is_movable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Blurred,
        ..Default::default()
    };
    match gpui_kit::open_window(options, cx, |w, cx| {
        cx.new(|cx| {
            let lock = owner.as_ref().map(|owner| SecondaryWindowLock::new(
                owner.clone(),
                owner.read(cx).lock_screen_snapshot(cx),
                w,
                cx,
            ));
            let focus = cx.focus_handle();
            focus.focus(w, cx);
            Panel {
                main,
                owner: owner.as_ref().map(Entity::downgrade),
                lock,
                focus,
                collapsed: HashSet::new(),
                _refresh: owner.as_ref().map(|_| cx.spawn(async move |panel, cx| {
                    loop {
                        cx.background_executor()
                            .timer(std::time::Duration::from_secs(1))
                            .await;
                        if panel.update(cx, |_, cx| cx.notify()).is_err() {
                            break;
                        }
                    }
                })),
                _owner: owner.as_ref().map(|owner| cx.observe(owner, |_, _, cx| cx.notify())),
                _blur: cx.observe_window_activation(w, |_, w, _| {
                    if !w.is_window_active() {
                        w.remove_window();
                    }
                }),
            }
        })
    }) {
        Ok((handle, _)) => cx.global_mut::<Tray>().panel = Some(handle),
        Err(error) => {
            toast_error(error.to_string(), None);
        }
    }
}

#[cfg(any(test, windows, target_os = "macos"))]
struct Panel {
    main: AnyWindowHandle,
    owner: Option<WeakEntity<NetcattyShell>>,
    lock: Option<SecondaryWindowLock>,
    focus: FocusHandle,
    collapsed: HashSet<String>,
    _refresh: Option<gpui_kit::Task<()>>,
    _owner: Option<Subscription>,
    _blur: Subscription,
}

#[derive(Clone)]
#[cfg(any(test, windows, target_os = "macos"))]
enum Action {
    Main,
    Close,
    Quit,
    Group(String),
    Jump(String, String),
    End(String, String),
    Forward(String, bool),
    VerifyHost {
        request: uuid::Uuid,
        accept: bool,
        save: bool,
    },
}

pub(super) fn jump(
    owner: &Entity<NetcattyShell>,
    main: AnyWindowHandle,
    tab: String,
    session: String,
    cx: &mut App,
) {
    #[cfg(target_os = "macos")]
    {
        cx.global_mut::<Tray>().pending_hide = None;
    }
    let _ = main.update(cx, |_, main, cx| {
        owner.update(cx, |s, cx| {
            if s.app_locked || !s.tabs.iter().any(|t| t.id == tab) {
                return;
            }
            if s.catty_opened_sessions.is_silent(&tab) || s.terminal_popups.is_moved_tab(&tab) {
                s.open_attached_popup(&tab, &session, main, cx);
                return;
            }
            s.set_active_tab_id(tab.clone());
            if let Some(workspace) = s.workspace_controller.get_workspace(&tab) {
                workspace.update(cx, |v, cx| {
                    if v.has_session(&session) {
                        v.wake(cx);
                        v.set_focused(session, cx);
                        v.focus_active_pane(main, cx);
                    }
                });
            }
            focus_window(main, cx);
            cx.notify();
        })
    });
}

fn toggle_forward(owner: &Entity<NetcattyShell>, id: String, start: bool, cx: &mut App) {
    owner.update(cx, |shell,cx| shell.request_tray_forward(id,start,cx));
}

impl NetcattyShell {
    fn request_tray_forward(&mut self, id: String, start: bool, cx: &mut Context<Self>) {
        if !self.vault_subpages.port_forwarding.rules.iter().any(|rule| rule.id == id) { return; }
        if self.app_locked {
            self.pending_tray_forwards.retain(|(previous,_)| previous != &id);
            self.pending_tray_forwards.push((id,start));
            return;
        }
        // Honor the operation chosen in the tray even if a second window already changed the rule.
        if start { self.start_forward(&id,cx); }
        else if self.vault_subpages.port_forwarding.stoppable(&id) { self.stop_forward(&id,false,cx); }
    }

    pub(super) fn apply_deferred_tray_forwards(&mut self, cx: &mut Context<Self>) {
        if self.app_locked { return; }
        for (id,start) in std::mem::take(&mut self.pending_tray_forwards) {
            self.request_tray_forward(id,start,cx);
        }
    }
}

#[cfg(any(test, windows, target_os = "macos"))]
impl Panel {
    fn act(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = self.owner.as_ref().and_then(WeakEntity::upgrade) else {
            w.remove_window();
            match action {
                Action::Main => cx.defer(show_main),
                Action::Quit if !any_window_has_unsaved_editors(cx) => cx.defer(transfer_quit::from_tray),
                _ => {}
            }
            return;
        };
        match action {
            Action::Close => w.remove_window(),
            Action::Main => {
                w.remove_window();
                cx.defer(show_main);
            }
            _ if owner.read(cx).app_locked => {}
            Action::Group(id) => {
                if !self.collapsed.remove(&id) {
                    self.collapsed.insert(id);
                }
                cx.notify();
            }
            Action::Jump(tab, session) => {
                w.remove_window();
                jump(&owner, self.main, tab, session, cx);
            }
            Action::End(tab, session) => {
                owner.update(cx, |s, cx| {
                    let workspace = s.workspace_controller.get_workspace(&tab);
                    if let Some(ws) = workspace {
                        if !ws.read(cx).has_session(&session) {
                            return;
                        }
                        s.close_terminal_pane(&tab, &session, cx);
                        return;
                    }
                    s.close_tab(&tab, cx);
                    cx.notify();
                });
            }
            Action::VerifyHost {
                request,
                accept,
                save,
            } => {
                owner.update(cx, |s, cx| {
                    s.port_auth.apply(SftpAction::ResolveHostKeyVerification {
                        request,
                        accept,
                        save,
                    });
                    cx.notify();
                });
            }
            Action::Forward(id,start) => {
                toggle_forward(&owner, id, start, cx);
            }
            Action::Quit => {
                #[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
                crate::upgrade_startup::probe::event("quit-click");
                let blocked = owner.update(cx, |s, cx| {
                    let blocked = s.editor_state.check_dirty_editors_for_quit(Messages::current(cx));
                    if blocked {
                        s.flush_editor_actions(cx);
                    }
                    blocked
                });
                if blocked {
                    self.act(Action::Main, w, cx);
                } else if !guard_chat_copies(&owner, w, cx) {
                    cx.defer(transfer_quit::from_tray);
                }
            }
        }
    }

    fn button(
        &self,
        id: String,
        label: String,
        action: Action,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let selector = id.clone();
        div()
            .id(SharedString::from(id))
            .debug_selector(move || selector)
            .role(Role::Button)
            .aria_label(label)
            .tab_index(0)
            .cursor_pointer()
            .on_click(cx.listener(move |p, _, w, cx| {
                cx.stop_propagation();
                p.act(action.clone(), w, cx);
            }))
    }
}

#[cfg(any(test, windows, target_os = "macos"))]
mod panel;

#[cfg(all(test, feature = "ui-tests", unix))]
mod tests;

#[cfg(target_os = "linux")]
pub(crate) fn set_window_visible(w: &Window, visible: bool) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use x11rb::{connection::Connection, protocol::xproto::ConnectionExt};
    let Ok(handle) = HasWindowHandle::window_handle(w) else {
        return false;
    };
    let id = match handle.as_raw() {
        RawWindowHandle::Xcb(h) => h.window.get(),
        RawWindowHandle::Xlib(h) => h.window as u32,
        _ => return false,
    };
    let Ok((connection, _)) = x11rb::connect(None) else {
        return false;
    };
    let sent = if visible {
        connection.map_window(id)
    } else {
        connection.unmap_window(id)
    };
    sent.is_ok_and(|cookie| cookie.check().is_ok()) && connection.flush().is_ok()
}

#[cfg(all(test, feature = "ui-tests", unix))]
mod close_tests;
