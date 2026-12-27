use super::*;
use crate::theme::ThemeModePreference::{Dark, Light};
use netcatty_terminal::themes::{default_dark_theme, GlobalTerminalAppearance};

#[::core::prelude::v1::test]
fn custom_colors_and_opacity_survive_palette_switch_and_restart() {
    const CHILD: &str = "NETCATTY_TEST_OPACITY_REOPEN";
    const ID: &str = "custom-opacity-restart";
    if let Some(path) = std::env::var_os(CHILD) {
        let (app, shell, mut ui) = ui_test_support::offline_window(std::path::Path::new(&path));
        ui.update(|_, cx| {
            let store = shell.read(cx).appearance.read(cx);
            assert_eq!(store.theme_mode, Dark);
            assert_eq!(store.window_opacity, 1.0);
            let theme = GlobalTerminalAppearance::current(cx).find_theme(ID).unwrap();
            assert_eq!(theme.background, "#162b43");
            assert_eq!(theme.ansi[1], "#ef634a");
            shell.update(cx, |s, cx| s.toggle_window_opacity(cx));
            assert_eq!(shell.read(cx).appearance.read(cx).window_opacity, 0.67);
        });
        app.quit();
        std::fs::write(std::path::Path::new(&path).join("reopened"), b"ok").unwrap();
        return;
    }

    let root = tempfile::tempdir().unwrap();
    {
        let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
        ui.update(|w, cx| shell.update(cx, |s, cx| {
            s.handle_overlay_action(OverlayAction::SetOpacityPreset(0.67), w, cx);
            let disk = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
            assert_eq!(disk.settings().window_opacity, 0.67);
            let mut theme = crate::theme::renderer_to_domain_theme(&default_dark_theme());
            theme.id = ID.into();
            theme.name = "Offline dusk".into();
            theme.is_custom = Some(true);
            theme.colors.background = "#162b43".into();
            theme.colors.red = "#ef634a".into();
            s.appearance.update(cx, |store, cx| store.add_custom_theme(theme, cx).unwrap());
            for mode in [Light, Dark] {
                s.handle_overlay_action(OverlayAction::SetThemeMode(mode), w, cx);
                let store = s.appearance.read(cx);
                assert_eq!(store.theme_mode, mode);
                assert_eq!(store.window_opacity_pct(), 67);
                assert_eq!(store.custom_themes()[0].colors.background, "#162b43");
            }
            s.toggle_window_opacity(cx);
            assert_eq!(s.appearance.read(cx).window_opacity, 1.);
        }));
        app.quit();
    }
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "shell::opacity_persistence_tests::custom_colors_and_opacity_survive_palette_switch_and_restart", "--test-threads=1"])
        .env(CHILD, root.path())
        .status().unwrap();
    assert!(status.success());
    assert!(root.path().join("reopened").is_file());
}
