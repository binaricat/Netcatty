use super::{resolve_shortcuts, sections::app_shortcut_defaults, HotkeyScheme};
use gpui_kit::{App, AppContext};
use netcatty_domain::models::AppSettings;
use netcatty_terminal::input::font_zoom::{Bindings, Zoom};

#[derive(PartialEq)]
struct QuickSwitchLabel(Option<String>);
impl gpui_kit::Global for QuickSwitchLabel {}

pub(crate) fn quick_switch_label(cx: &App) -> Option<&str> {
    cx.try_global::<QuickSwitchLabel>()?.0.as_deref()
}

pub(crate) fn publish(settings: Option<&AppSettings>, cx: &mut App) {
    // Hydration, peer-window reloads and interactive edits must publish the
    // same file shortcuts as the application and terminal bindings.
    crate::chrome::sftp::shortcuts::FileShortcuts::publish(settings, cx);
    let scheme = HotkeyScheme::from_id(
        settings
            .and_then(|s| s.extras.get("hotkeyScheme"))
            .and_then(|s| s.as_str())
            .unwrap_or_default(),
    );
    let mut zoom_label = String::new();
    let mut quick_switch = None;
    let mut keys = Vec::new();
    let mut application_keys = Vec::new();
    let mut menu_chords = Vec::new();
    let mac = scheme == HotkeyScheme::Mac;
    let shortcuts = resolve_shortcuts(settings, scheme, app_shortcut_defaults());
    crate::chrome::top_tabs::shortcuts::NumberShortcuts::publish(
        scheme,
        settings.is_some_and(|s| s.show_tab_number_badges),
        shortcuts.iter()
            .filter(|s| s.id == "switch-tab-1-9" && !s.shadowed)
            .map(|s| (s.primary, s.label)),
        cx,
    );
    for shortcut in shortcuts {
        if shortcut.id == "toggle-pane-zoom" && shortcut.primary {
            zoom_label = shortcut.label.replace(" + ", "+");
        }
        // Electron formats enabled menu labels independently from key
        // matching. Imported cross-scheme spellings still have a label.
        if shortcut.shadowed || shortcut.label.is_empty() || shortcut.label == "Disabled" {
            continue;
        }
        let raw = shortcut.label;
        menu_chords.push(netcatty_ui::prelude::NcMenuKeyBinding::new(
            shortcut.id, if mac { raw } else { "" }, if mac { "" } else { raw },
        ));
        let Some(key) = shortcut.key else { continue };
        let action = match shortcut.id {
            "increase-terminal-font-size" => Some(Zoom::Increase),
            "decrease-terminal-font-size" => Some(Zoom::Decrease),
            "reset-terminal-font-size" => Some(Zoom::Reset),
            _ => None,
        };
        if let Some(zoom) = action {
            keys.push((key.clone(), zoom));
        }
        if shortcut.id == "quick-switch" && quick_switch.is_none() {
            quick_switch = Some(raw.replace(" + ", "+"));
        }
        application_keys.push((key, shortcut.id));
    }
    let label = QuickSwitchLabel(quick_switch);
    if cx.try_global::<QuickSwitchLabel>() != Some(&label) {
        cx.set_global(label);
    }
    let shortcut = netcatty_terminal::workspace::PaneZoomShortcut(zoom_label);
    if cx.try_global::<netcatty_terminal::workspace::PaneZoomShortcut>() != Some(&shortcut) {
        cx.set_global(shortcut);
    }
    use netcatty_ui::prelude::NcHotkeyScheme;
    let next = Bindings {
        menu_scheme: match scheme {
            HotkeyScheme::Disabled => NcHotkeyScheme::Disabled,
            HotkeyScheme::Mac => NcHotkeyScheme::Mac,
            HotkeyScheme::Pc => NcHotkeyScheme::Pc,
        },
        menu_chords,
        keys,
        application_keys,
        mac_wheel: mac || (scheme == HotkeyScheme::Disabled && cfg!(target_os = "macos")),
        disabled: settings.is_some_and(|s| s.disable_terminal_font_zoom),
    };
    if cx.try_global::<Bindings>() != Some(&next) {
        cx.set_global(next);
        cx.refresh_windows();
    }
}
