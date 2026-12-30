use super::ui_test_support::{scroll_click, window};
use super::*;
use crate::app_icon::{ActiveIcon, GROUPS};
use crate::chrome::settings::SettingsWindowView;

#[::core::prelude::v1::test]
fn all_icon_choices_show_the_official_groups_and_restore_the_last_selection() {
    use gpui_kit::test::TestWindowExt;
    let dir = tempfile::tempdir().unwrap();
    SettingsRuntime::open_in_dir(dir.path().into())
        .unwrap()
        .update_settings(|prefs| {
            prefs.extras.insert(
                "appearancePrefs".into(),
                serde_json::json!({"appIconVariant":"whiteNavy"}),
            );
        })
        .unwrap();
    let (app, shell, mut main) = window(dir.path());
    let (settings, view) = main.update(|w, cx| {
        assert_eq!(cx.global::<ActiveIcon>().0, "white-navy");
        shell.update(cx, |shell, cx| shell.open_settings(w, cx));
        let settings = shell.read(cx).settings_window(cx).unwrap();
        let view = settings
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
        (settings, view)
    });
    let mut ui = VisualTestContext::from_window(settings, &app);
    ui.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut ui, "settings-tab-appearance");
    let elements = [
        "app-icon-variant-original",
        "app-icon-variant-bright",
        "app-icon-variant-dark",
        "app-icon-variant-colorful",
        "app-icon-variant-high-contrast",
        "app-icon-variant-white-navy",
        "app-icon-variant-white-sky",
        "app-icon-variant-white-rose",
        "app-icon-variant-white-emerald",
        "app-icon-variant-white-amber",
        "app-icon-variant-white-violet",
        "app-icon-variant-rainbow",
    ];
    for (element, variant) in elements
        .into_iter()
        .zip(GROUPS.iter().flat_map(|(_, group)| *group))
    {
        let bounds = ui.debug_bounds(element).unwrap();
        assert_eq!(bounds.size, size(px(44.), px(44.)));
        let bytes = crate::assets::AppAssets
            .load(variant.thumbnail)
            .unwrap()
            .unwrap();
        let preview = image::load_from_memory(&bytes).unwrap();
        assert_eq!((preview.width(), preview.height()), (128, 128), "{}", variant.id);
        assert_eq!(image::load_from_memory(variant.platform_bytes).unwrap().width(), 1024);
        scroll_click(&mut ui, element);
        ui.update(|_, cx| {
            assert_eq!(view.read(cx).state.app_icon_variant, variant.id);
            assert_eq!(cx.global::<ActiveIcon>().0, variant.id);
        });
        let prefs = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        assert_eq!(
            prefs.settings().extras["appearancePrefs"]["appIconVariant"],
            variant.id
        );
    }
    app.quit();
    let (again, _, mut main) = window(dir.path());
    main.update(|_, cx| assert_eq!(cx.global::<ActiveIcon>().0, "rainbow"));
    again.quit();
    assert_eq!(crate::app_icon::resolve("unknown").id, "original");
}
