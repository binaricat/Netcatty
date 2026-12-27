//! Render the real browser panel without creating a browser, session or vault.
use super::*;
use crate::chrome::side_panel::{
    state::{BrowserRouteStatus, HostBrowserPanelState},
    tools::render_host_browser_panel,
};
use gpui_kit::test::TestWindowExt;
use gpui_kit::HeadlessAppContext;

struct BookmarkFixture {
    appearance: Entity<crate::theme::AppearanceStore>,
    browser: HostBrowserPanelState,
}

impl Render for BookmarkFixture {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let address = UiInputRegistry::ensure("fixture-address", "", "Web address", w, cx);
        let tokens = self.appearance.read(cx).tokens();
        let family = self.appearance.read(cx).effective_ui_font_family();
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(tokens.background)
            .text_color(tokens.foreground)
            .font(crate::theme::ui_font(family))
            .child(render_host_browser_panel(
                &tokens,
                &self.browser,
                &address,
                f32::from(w.viewport_size().width),
                std::rc::Rc::new(|_, _, _| {}),
                w,
                cx,
            ))
    }
}

#[::core::prelude::v1::test]
#[ignore = "macOS Metal renderer, set NETCATTY_BOOKMARK_CAPTURE"]
fn browser_bookmark_parity_capture() {
    capture(&[
        ("bookmark", BookmarkIconChoice::Website),
        ("bookmark-text", BookmarkIconChoice::Text),
        ("bookmark-image", BookmarkIconChoice::Image),
        ("site-menu", BookmarkIconChoice::Website),
        ("site-text", BookmarkIconChoice::Text),
        ("site-image", BookmarkIconChoice::Image),
        ("download-empty", BookmarkIconChoice::Website),
        ("download", BookmarkIconChoice::Website),
        ("download-menu", BookmarkIconChoice::Website),
    ]);
}

/// The PNGs are injected captures of a local HTML document rendered by Electron
/// at both viewport widths. This checks panel layout, not live WebKit rendering.
#[::core::prelude::v1::test]
#[ignore = "macOS Metal renderer, set NETCATTY_BOOKMARK_CAPTURE with page-{760,380}.png"]
fn browser_page_parity_capture() {
    capture(&[
        ("page-tabs", BookmarkIconChoice::Website),
        ("page-bookmarks", BookmarkIconChoice::Website),
        ("page-download", BookmarkIconChoice::Website),
        ("page-site", BookmarkIconChoice::Text),
    ]);
}

#[::core::prelude::v1::test]
#[ignore = "macOS Metal renderer, set NETCATTY_BOOKMARK_CAPTURE"]
fn browser_home_parity_capture() {
    capture(&[
        ("home-empty", BookmarkIconChoice::Website),
        ("home-tiles", BookmarkIconChoice::Website),
        ("home-drawer", BookmarkIconChoice::Website),
        ("home-error", BookmarkIconChoice::Website),
    ]);
}

#[::core::prelude::v1::test]
#[ignore = "macOS Metal renderer, set NETCATTY_BOOKMARK_CAPTURE"]
fn browser_home_narrow_parity_capture() {
    capture_at_width(&[("home-narrow", BookmarkIconChoice::Website)], 380.);
}

fn capture(scenes: &[(&str, BookmarkIconChoice)]) {
    capture_at_width(scenes, 760.);
}

fn capture_at_width(scenes: &[(&str, BookmarkIconChoice)], width: f32) {
    let out = std::path::PathBuf::from(std::env::var_os("NETCATTY_BOOKMARK_CAPTURE").unwrap());
    std::fs::create_dir_all(&out).unwrap();
    let root = tempfile::tempdir().unwrap();
    let mut app = HeadlessAppContext::with_platform(
        std::sync::Arc::new(gpui_apple::AppleTextSystem::new()),
        std::sync::Arc::new(crate::assets::AppAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    app.allow_parking();
    let (handle, fixture) = app.update(|cx| {
        cx.set_global(ui_test_support::OfflineHome(root.path().to_owned()));
        gpui_kit::init(cx);
        crate::assets::register_startup_fonts(cx);
        UiInputRegistry::init(cx);
        TokioRuntime::init(cx);
        cx.set_reduce_motion(true);
        let appearance = crate::theme::init_appearance(cx);
        appearance.update(cx, |s, cx| s.set_ui_language("en", cx));
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(width), px(900.)),
                ))),
                ..Default::default()
            },
            cx,
            |_, cx| {
                cx.new(|_| BookmarkFixture {
                    appearance,
                    browser: HostBrowserPanelState {
                        route: BrowserRouteStatus::Connected,
                        bookmarks_open: true,
                        add_bookmark_open: true,
                        ..Default::default()
                    },
                })
            },
        )
        .unwrap()
    });
    let handle: AnyWindowHandle = handle.into();
    for &(name, mode) in scenes {
        app.update_window(handle, |_, w, cx| {
            fixture.update(cx, |view, cx| {
                if name.starts_with("home-") {
                    view.browser=home_panel(name);
                    w.blur(cx);
                    cx.notify();
                    return;
                }
                if name.starts_with("page-") || name.starts_with("site-") || name.starts_with("download") {
                    use crate::chrome::side_panel::{
                        state::{BookmarkIconDraft, BookmarkSites, SiteIconEditor},
                        tools::BROWSER_SITE_GLYPH_KEY,
                    };
                    let panel = &mut view.browser;
                    let url = "https://docs.example.org:8443/guide";
                    panel.bookmarks_open = false;
                    panel.add_bookmark_open = false;
                    panel.url = url.into();
                    panel.tabs[0].url = url.into();
                    panel.tabs[0].title = "Team docs".into();
                    let id = panel.active_tab_id.clone();
                    let icon = icons::SiteIcon {
                        host_id: "lab".into(),
                        origin: icons::origin(url).unwrap(),
                        mode: "custom".into(),
                        glyph: "D".into(),
                        color: "#247969".into(),
                        ..Default::default()
                    };
                    panel.bookmark_owner = Some("lab".into());
                    panel.bookmark_sites = Some(BookmarkSites {
                        epoch: 0,
                        request: uuid::Uuid::new_v4(),
                        root: Default::default(),
                        host: "lab".into(),
                        icons: std::sync::Arc::new([(icon.origin.clone(), icon)].into()),
                    });
                    panel.site_icon_menu =
                        (name == "site-menu").then(|| (id.clone(), point(px(102.), px(24.))));
                    panel.site_icon_editor =
                        (mode != BookmarkIconChoice::Website).then(|| SiteIconEditor {
                            tab_id: id,
                            url: url.into(),
                            draft: BookmarkIconDraft {
                                mode,
                                ..Default::default()
                            },
                            saving: false,
                        });
                    if name.starts_with("page-") {
                        inject_page(panel, name, &out);
                    }
                    panel.downloads_open=name.starts_with("download") || name == "page-download";
                    if panel.downloads_open && name!="download-empty"{
                        panel.downloads=serde_json::from_str(r#"[{"filename":"Package.zip","status":"progressing","received":1310720,"total":4194304,"missing":false,"id":"dl0","savePath":""},{"filename":"Team notes.pdf","status":"completed","received":63488,"total":63488,"missing":false,"id":"dl1","savePath":""},{"filename":"Archive.tar","status":"completed","received":4096,"total":4096,"missing":true,"id":"dl2","savePath":""},{"filename":"Data.csv","status":"cancelled","received":52,"total":0,"missing":false,"id":"dl3","savePath":""}]"#).unwrap();
                    }
                    panel.download_menu=(name=="download-menu").then(||"dl1".into());
                    UiInputRegistry::set_value("fixture-address", url, w, cx);
                    UiInputRegistry::ensure(BROWSER_SITE_GLYPH_KEY, "", "A", w, cx);
                    UiInputRegistry::set_value(BROWSER_SITE_GLYPH_KEY, "D", w, cx);
                    w.blur(cx);
                    cx.notify();
                    return;
                }
                UiInputRegistry::ensure(BROWSER_BM_GLYPH_KEY, "", "A", w, cx);
                view.browser.bookmark_icon.mode = mode;
                if mode == BookmarkIconChoice::Website {
                    UiInputRegistry::focus(BROWSER_BM_TITLE_KEY, w, cx);
                } else {
                    w.blur(cx);
                    for (key, value) in [
                        (BROWSER_BM_TITLE_KEY, "Team docs"),
                        (BROWSER_BM_URL_KEY, "https://docs.example.org:8443/guide"),
                        (BROWSER_BM_GLYPH_KEY, "D"),
                    ] {
                        UiInputRegistry::set_value(key, value, w, cx);
                    }
                }
                cx.notify();
            });
        })
        .unwrap();
        for _ in 0..5 {
            app.run_until_parked();
            app.update_window(handle, |_, w, cx| {
                w.simulate_next_frame(cx);
                w.render_frame(cx);
            })
            .unwrap();
        }
        app.capture_screenshot(handle)
            .unwrap()
            .save(out.join(format!("g-{name}.png")))
            .unwrap();
    }
}

fn inject_page(panel: &mut HostBrowserPanelState, name: &str, out: &std::path::Path) {
    use crate::chrome::side_panel::state::{BrowserBookmark, BrowserPageSnapshot};
    panel.tabs.truncate(1);
    if name == "page-tabs" {
        let first = panel.tabs[0].clone();
        for i in 1..=11 {
            let mut tab = first.clone();
            tab.id = format!("x{}", i - 1);
            tab.title = format!("Reference {i}");
            tab.url = format!("https://lab.example.org/{i}");
            panel.tabs.push(tab);
        }
    }
    panel.bookmarks_open = name == "page-bookmarks";
    panel.bookmarks = [
        ("Team docs", "D", "#247969"),
        ("Issue tracker", "I", "#83508c"),
        ("Build status", "B", "#325881"),
        ("Release notes", "R", "#945231"),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (title, glyph, color))| BrowserBookmark {
        id: format!("b{i}"),
        title: title.into(),
        url: if i == 0 {
            panel.url.clone()
        } else {
            format!("https://lab.example.org/{i}")
        },
        glyph: glyph.into(),
        color: color.into(),
        custom_image: None,
        site_icon_data_url: None,
        site_icon_glyph: None,
        site_icon_color: None,
    })
    .collect();
    let width = if panel.bookmarks_open { 380 } else { 760 };
    let bytes = std::fs::read(out.join(format!("page-{width}.png"))).unwrap();
    panel.page_snapshot = Some(BrowserPageSnapshot {
        tab_id: panel.active_tab_id.clone(),
        url: panel.url.clone(),
        image: std::sync::Arc::new(gpui_kit::Image::from_bytes(
            gpui_kit::ImageFormat::Png,
            bytes,
        )),
    });
}

fn home_panel(name: &str) -> HostBrowserPanelState {
    use crate::chrome::side_panel::state::BrowserBookmark;
    let mut panel = HostBrowserPanelState {
        route: BrowserRouteStatus::Connected,
        bookmarks_open: name == "home-drawer",
        status_notice: (name == "home-error")
            .then(|| "Only HTTP and HTTPS URLs are supported.".into()),
        ..Default::default()
    };
    if matches!(name, "home-tiles" | "home-narrow") {
        panel.bookmarks = [
            "Team docs",
            "Issue tracker",
            "Build status",
            "Release notes",
            "Metrics",
            "Service directory",
            "Support",
            "Staging",
            "Console",
            "Runbooks",
            "Engineering handbook",
            "Alerts",
            "On call",
            "Calendar",
        ]
        .into_iter()
        .enumerate()
        .map(|(i, title)| BrowserBookmark {
            id: format!("b{i}"),
            title: title.into(),
            url: format!("https://lab.example.org/{i}"),
            glyph: title[..1].into(),
            color: ["#247969", "#83508c", "#325881", "#945231"][i % 4].into(),
            custom_image: None,
            site_icon_data_url: None,
            site_icon_glyph: None,
            site_icon_color: None,
        })
        .collect();
    }
    panel
}
