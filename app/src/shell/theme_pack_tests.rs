use super::ui_test_support::{scroll_click as click, window};
use super::*;
use crate::chrome::settings::SettingsWindowView;
use crate::theme::{ResolvedThemeMode, ThemeModePreference};
use gpui_kit::test::TestWindowExt;
use netcatty_transport::{plugin_host::DefaultPluginHostService, traits::PluginHostService};



fn wait(ui: &mut VisualTestContext, mut ready: impl FnMut(&mut VisualTestContext) -> bool) {
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if ready(ui) {
            return;
        }
        assert!(
            std::time::Instant::now() < limit,
            "theme catalog did not arrive"
        );
        std::thread::sleep(std::time::Duration::from_millis(10))
    }
}
#[::core::prelude::v1::test]
fn original_pack_previews_only_in_settings_applies_to_windows_and_restores_after_restart() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("forest.ncpkg");
    std::fs::write(
        &file,
        include_bytes!("../../../crates/netcatty-transport/tests/fixtures/forest-theme-pack.ncpkg"),
    )
    .unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let host = DefaultPluginHostService::new(root.path().join("plugins"));
    let entry = rt.block_on(host.install_ncpkg(&file)).unwrap();
    rt.block_on(host.set_enabled(&entry.id, true)).unwrap();
    SettingsRuntime::open_in_dir(root.path().to_path_buf())
        .unwrap()
        .update_settings(|s| s.theme = "dark".into())
        .unwrap();
    let (app, shell, mut main) = window(root.path());
    let (store, h, view) = main.update(|w, cx| {
        let store = shell.read(cx).appearance.clone();
        store.update(cx, |s, cx| s.set_theme_mode(ThemeModePreference::Dark, cx));
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        let h = shell.read(cx).settings_window(cx).unwrap();
        let view = h
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<SettingsWindowView>()
                    .unwrap()
            })
            .unwrap();
        // Settings hydrates persisted preferences on opening.
        store.update(cx, |s, cx| s.set_theme_mode(ThemeModePreference::Dark, cx));
        (store, h, view)
    });
    let mut ui = VisualTestContext::from_window(h, &app);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-appearance");
    wait(&mut ui, |ui| {
        ui.debug_bounds("plugin-theme-select").is_some()
    });
    let base = ui.update(|_, cx| store.read(cx).tokens().background);
    click(&mut ui, "plugin-theme-select");
    assert!(
        ui.debug_bounds("plugin-theme-select-popover-option-1")
            .is_some(),
        "trigger={:?}, state={:?}",
        ui.debug_bounds("plugin-theme-select"),
        ui.update(|w, cx| (w.viewport_size(), view.read(cx).open_select_id.clone()))
    );
    click(&mut ui, "plugin-theme-select");
    assert!(ui
        .debug_bounds("plugin-theme-select-popover-option-1")
        .is_none());
    click(&mut ui, "plugin-theme-select");
    click(&mut ui, "plugin-theme-select-popover-option-1");
    click(&mut ui, "plugin-theme-preview");
    let green: Hsla = gpui_kit::rgb(0x101c16).into();
    ui.update(|_, cx| {
        assert_eq!(view.read(cx).tokens(cx).background, green);
        assert_eq!(store.read(cx).tokens().background, base);
    });
    ui.update(|w,_|{
        let viewport=w.viewport_size();
        assert!(w.painted_quads().iter().any(|q|{
            let size=size(px(q.bounds.size.width.0/w.scale_factor()),px(q.bounds.size.height.0/w.scale_factor()));
            size.width>=viewport.width && size.height>=viewport.height && q.background.as_solid()==Some(green)
        }),"preview must paint the settings window root");
    });
    main.update(|w,cx|{
        w.render_frame(cx);
        assert!(!w.painted_quads().iter().any(|q|q.background.as_solid()==Some(green)),"a private preview painted the main window");
    });
    click(&mut ui, "plugin-theme-cancel");
    ui.update(|_, cx| assert_eq!(view.read(cx).tokens(cx).background, base));
    click(&mut ui, "plugin-theme-preview");
    click(&mut ui, "settings-tab-application");
    ui.update(|_, cx| assert_eq!(view.read(cx).tokens(cx).background, base));
    click(&mut ui, "settings-tab-appearance");
    click(&mut ui, "plugin-theme-select");
    click(&mut ui, "plugin-theme-select-popover-option-1");
    click(&mut ui, "plugin-theme-apply");
    let chosen = ui.update(|_, cx| {
        let s = store.read(cx);
        assert_eq!(s.tokens().background, green);
        let r = s
            .plugin_packs
            .selected(ResolvedThemeMode::Dark)
            .unwrap()
            .clone();
        assert_eq!(r.digest.len(), 64);
        assert!(r.theme_id.ends_with(".dark"));
        assert_ne!(s.tokens().security_surface().background, green);
        r
    });
    click(&mut ui,"settings-tab-system");
    click(&mut ui,"sys-applock-setup-btn");
    assert!(ui.debug_bounds("applock-dialog-cancel").is_some());
    ui.update(|w,cx|{
        let protected=store.read(cx).tokens().security_surface().background;
        assert!(w.painted_quads().iter().any(|q|{
            let size=size(px(q.bounds.size.width.0/w.scale_factor()),px(q.bounds.size.height.0/w.scale_factor()));
            (size.width-px(440.)).abs()<px(1.) && size.height>px(130.) && q.background.as_solid()==Some(protected)
        }),"the password dialog must paint its fixed host palette");
    });
    click(&mut ui,"applock-dialog-cancel");
    let installed = rt.block_on(host.list_installed()).unwrap();
    ui.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.set_high_contrast(true, cx);
            assert_eq!(s.tokens().palette_id, "host-high-contrast");
            s.set_high_contrast(false, cx);
            let mut updated = installed.clone();
            updated[0].version = "0.2.0".into();
            s.set_plugin_theme_catalog(&updated, cx);
            assert_eq!(s.tokens().palette_id, "host-plugin-fallback");
            s.set_plugin_theme_catalog(&installed, cx);
            assert_eq!(s.tokens().background, green)
        })
    });
    // Another host controller can disable a package before the settings window receives its update.
    rt.block_on(host.set_enabled(&entry.id, false)).unwrap();
    ui.update(|_, cx| {
        store.update(cx, |s, cx| {
            let rev = s.plugin_packs.revision();
            assert!(s
                .apply_plugin_choice(Some(chosen.clone()), rev, cx)
                .is_err());
            assert_eq!(s.plugin_packs.revision(), rev);
        })
    });
    rt.block_on(host.set_enabled(&entry.id, true)).unwrap();
    drop(ui);
    drop(main);
    drop(app);
    let (app, shell, mut main) = window(root.path());
    let store = main.update(|_, cx| shell.read(cx).appearance.clone());
    wait(&mut main, |ui| {
        ui.update(|_, cx| store.read(cx).tokens().background == green)
    });
    let h = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut ui = VisualTestContext::from_window(h, &app);
    ui.update(|w, cx| {
        store.update(cx, |s, cx| s.set_theme_mode(ThemeModePreference::Dark, cx));
        w.render_frame(cx)
    });
    wait(&mut ui, |ui| {
        ui.update(|_, cx| store.read(cx).tokens().background == green)
    });
    ui.update(|_, cx| {
        assert_eq!(
            store
                .read(cx)
                .plugin_packs
                .selected(ResolvedThemeMode::Dark),
            Some(&chosen)
        )
    });
    click(&mut ui, "settings-tab-plugins");
    let toggle = "plugin-toggle-com.netcatty.forest-themes";
    wait(&mut ui, |ui| ui.debug_bounds(toggle).is_some());
    click(&mut ui, toggle);
    wait(&mut ui, |ui| {
        ui.update(|_, cx| store.read(cx).tokens().palette_id == "host-plugin-fallback")
    });
    click(&mut ui, toggle);
    wait(&mut ui, |ui| {
        ui.update(|_, cx| store.read(cx).tokens().background == green)
    });
    click(&mut ui, "settings-tab-appearance");
    let old_revision = ui.update(|_, cx| store.read(cx).plugin_packs.revision());
    click(&mut ui, "plugin-theme-restore");
    ui.update(|_, cx| {
        store.update(cx, |s, cx| {
            assert!(s
                .apply_plugin_choice(Some(chosen.clone()), old_revision, cx)
                .is_err());
            assert!(s.plugin_packs.selected(ResolvedThemeMode::Dark).is_none());
        })
    });
    ui.update(|_, cx| {
        let s = store.read(cx);
        assert_eq!(s.tokens().palette_id, "midnight");
        assert!(s.plugin_packs.selected(ResolvedThemeMode::Dark).is_none());
    });
    click(&mut ui, "plugin-theme-select");
    click(&mut ui, "plugin-theme-select-popover-option-1");
    click(&mut ui, "plugin-theme-apply");
    click(&mut ui, "ui-theme-swatch-aurora");
    ui.update(|_, cx| {
        let s = store.read(cx);
        assert!(s.plugin_packs.selected(ResolvedThemeMode::Dark).is_none());
        assert_eq!(s.tokens().palette_id, "aurora");
    });
    assert_eq!(
        SettingsRuntime::open_in_dir(root.path().into())
            .unwrap()
            .settings()
            .dark_ui_theme_id,
        "aurora"
    );
}

#[::core::prelude::v1::test]
fn incoming_app_themes_crossfade_cancel_midway_and_obey_reduced_motion() {
    use std::time::Duration;
    let dir=tempfile::tempdir().unwrap();
    SettingsRuntime::open_in_dir(dir.path().into()).unwrap().update_settings(|s|s.theme="dark".into()).unwrap();
    let (app,shell,mut main)=window(dir.path());
    main.update(|w,cx|{ cx.set_reduce_motion(false); w.render_frame(cx); });
    let handle=main.update(|w,cx|{shell.update(cx,|s,cx|s.open_settings(w,cx));shell.read(cx).settings_window(cx).unwrap()});
    let mut settings=VisualTestContext::from_window(handle,&app);
    settings.update(|w,cx|w.render_frame(cx));
    click(&mut settings,"settings-tab-appearance");
    let colors=|u:&mut VisualTestContext|{
        u.update(|w,cx|{w.render_frame(cx);let s=shell.read(cx);(s.theme_transition.last_painted.unwrap().background, s.appearance.read(cx).tokens().background)})
    };
    let (dark,_) = colors(&mut main);
    click(&mut settings,"appearance-theme-mode-seg-light");
    let (start,light)=colors(&mut main); assert_eq!(start,dark);assert_ne!(light,dark);
    main.cx.background_executor.advance_clock(Duration::from_millis(100));
    let (mid,_)=colors(&mut main);assert_ne!(mid,light);assert_ne!(mid,dark);
    click(&mut settings,"appearance-theme-mode-seg-dark");
    let (restarted,end)=colors(&mut main);assert_eq!(restarted,mid);assert_eq!(end,dark);
    main.cx.background_executor.advance_clock(Duration::from_millis(270));
    assert_eq!(colors(&mut main),(dark,dark));
    main.update(|_,cx|cx.set_reduce_motion(true));
    click(&mut settings,"appearance-theme-mode-seg-light");
    assert_eq!(colors(&mut main),(light,light));

    let settings_view = main.update(|_, cx| handle.update(cx, |root, _, cx| {
        root.downcast::<gpui_kit::base::Root>().unwrap().read(cx).view().clone().downcast::<SettingsWindowView>().unwrap()
    }).unwrap());
    let painted_settings = |ui: &mut VisualTestContext| ui.update(|w,cx| {
        w.render_frame(cx);
        settings_view.read(cx).tokens(cx).background
    });
    assert_eq!(painted_settings(&mut settings), light);
    main.update(|_, cx| cx.set_reduce_motion(false));
    super::ui_test_support::click(&mut main, "top-tabs-quick-controls");
    super::ui_test_support::click(&mut main, "qc-theme-dark");
    assert_eq!(colors(&mut main), (dark,dark));
    assert_eq!(painted_settings(&mut settings), light);
    settings.cx.background_executor.advance_clock(Duration::from_millis(90));
    let middle = painted_settings(&mut settings);
    assert_ne!(middle, light);
    assert_ne!(middle, dark);
    settings.cx.background_executor.advance_clock(Duration::from_millis(180));
    assert_eq!(painted_settings(&mut settings), dark);
}
