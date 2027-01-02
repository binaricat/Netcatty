use super::*;
use crate::chrome::side_panel::state::BrowserBookmark as Tile;
use crate::chrome::side_panel::tools::{BROWSER_BM_TITLE_KEY, BROWSER_BM_URL_KEY};
use crate::chrome::side_panel::{state::BookmarkIconChoice, tools::BROWSER_BM_GLYPH_KEY};
use netcatty_domain::{BrowserBookmarkIconMode, BrowserBookmarkScope, DomainError};
use netcatty_ui::i18n::Messages;
use netcatty_domain::browser_bookmarks::{icons, limited};
mod sites;
mod site_editor;
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
mod import;

mod icon_image;
use icon_image::read_bookmark_image;

impl NetcattyShell {
    pub(super) fn choose_browser_bookmark_image(&mut self, cx: &mut Context<Self>) {
        let panel = &mut self.side_panel_state.browser;
        let Some(draft) = panel.image_draft() else { return };
        if draft.busy {
            return;
        }
        let revision = uuid::Uuid::new_v4();
        draft.revision = revision;
        let prompt = Messages::current(cx).text("terminal.browser.chooseImage");
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(files))) = picker.await else {
                return;
            };
            let Some(file) = files.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |shell, cx| {
                if shell.side_panel_state.browser.image_draft().is_some_and(|draft| draft.revision == revision) {
                    shell.read_browser_bookmark_image(file, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn read_browser_bookmark_image(
        &mut self,
        file: std::path::PathBuf,
        cx: &mut Context<Self>,
    ) {
        let panel = &mut self.side_panel_state.browser;
        let site = panel.site_icon_editor.is_some();
        let Some(draft) = panel.image_draft() else { return };
        let revision = uuid::Uuid::new_v4();
        draft.revision = revision;
        draft.busy = true;
        draft.error = None;
        let filename = file.file_name().map(|name| name.to_string_lossy().into_owned());
        panel.status_notice = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { read_bookmark_image(&file) })
                .await;
            let _ = this.update(cx, |shell, cx| {
                let panel = &mut shell.side_panel_state.browser;
                let draft = if site {
                    let Some(editor) = panel.site_icon_editor.as_mut() else {return};
                    &mut editor.draft
                } else {
                    &mut panel.bookmark_icon
                };
                if draft.mode != BookmarkIconChoice::Image || draft.revision != revision {return;}
                draft.busy = false;
                match result {
                    Ok(image) => {
                        draft.image = Some(image);
                        draft.filename = filename;
                        panel.status_notice = None;
                    }
                    Err(key) => draft.error = Some(Messages::current(cx).text(key).into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn browser_bookmark_owner(&self, cx: &App) -> Option<String> {
        // A forwarded popup can differ from the focused main-window tab.
        // Never fall back to the main-window tab here.
        if let Some(id) = self.host_browsers.forwarded.as_deref() {
            let tab = self.forwarded_browser_tab()?;
            return self.workspace_controller.sessions.get_session(id)
                .and_then(|session| session.read(cx).host_id.clone())
                .or_else(|| tab.host_id.clone())
                .or_else(|| (tab.kind == WorkTabKind::Local).then(|| "local".into()));
        }
        let id = self
            .workspace_controller
            .focused_session_id(&self.active_tab_id, cx)?;
        let session = self.workspace_controller.sessions.get_session(&id)?;
        let terminal = session.read(cx);
        terminal
            .host_id
            .clone()
            .or_else(|| self.active_work_tab().and_then(|tab| tab.host_id.clone()))
            .or_else(|| {
                terminal
                    .protocol
                    .eq_ignore_ascii_case("local")
                    .then(|| "local".into())
            })
    }

    pub(super) fn project_browser_bookmarks(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.side_panel_state.open
            || !self.side_panel_state.has_tool(SidePanelTool::HostBrowser)
        {
            return;
        }
        let started = self.host_browsers.live.take_download_starts();
        let owner = self.browser_bookmark_owner(cx);
        self.refresh_browser_bookmark_sites(owner.as_deref(), cx);
        let state = &mut self.side_panel_state.browser;
        if let (Some(profile), Some(host)) = (self.vault_runtime.as_ref(), owner.as_deref()) {
            state.downloads = host_browser::BrowserRuntime::downloads(profile.root_dir(), host);
        } else {
            state.downloads.clear();
        }
        if started && owner.is_some() && state.bookmark_owner == owner {
            state.on_download_started();
        }
        // Another session can remove a download from the same host's history.
        // A vanished row must not consume Escape or own the next outside click.
        if state.download_menu.as_ref().is_some_and(|id| {
            !state.downloads_open
                || state.bookmark_owner != owner
                || !state.downloads.iter().any(|item| &item.id == id)
        }) {
            state.download_menu = None;
        }
        if state.site_icon_menu.as_ref().is_some_and(|(id,_)|!state.tabs.iter().any(|tab|&tab.id==id)) {
            state.site_icon_menu=None;
        }
        if state.site_icon_editor.as_ref().is_some_and(|editor|!state.tabs.iter().any(|tab|tab.id==editor.tab_id && icons::origin(&tab.url)==icons::origin(&editor.url))) {
            state.site_icon_editor=None;
        }
        if state.bookmark_owner != owner {
            state.site_icon_menu = None;
            state.site_icon_editor = None;
            state.bookmark_owner = owner.clone();
            state.add_bookmark_open = false;
            state.bookmark_shared = false;
            state.editing_bookmark = None;
            state.bookmark_icon = Default::default();
            UiInputRegistry::set_value(BROWSER_BM_TITLE_KEY, "", window, cx);
            UiInputRegistry::set_value(BROWSER_BM_URL_KEY, "", window, cx);
        }
        let mut visible: Vec<_> = self
            .vault_runtime
            .as_ref()
            .and_then(|v| v.payload().browser_bookmarks.as_deref())
            .unwrap_or_default()
            .iter()
            .filter(|b| {
                b.scope == BrowserBookmarkScope::AllHosts || (owner.is_some() && b.host_id == owner)
            })
            .collect();
        // Electron sorts the combined host and shared tiles, not the stored records.
        visible.sort_by(|a, b| {
            a.order.cmp(&b.order)
                .then_with(|| netcatty_domain::collation::compare(&a.title, &b.title))
        });
        state.bookmarks = visible.into_iter()
            .map(|bookmark| sites::tile(bookmark, state.site_icon(&bookmark.url)))
            .collect();
    }

    pub(super) fn open_browser_bookmark_form(
        &mut self,
        id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hint = Messages::current(cx).text("terminal.browser.bookmarkTitlePlaceholder").to_string();
        UiInputRegistry::ensure(BROWSER_BM_TITLE_KEY, "", &hint, window, cx)
            .update(cx, |input, cx| {
                input.set_placeholder(hint, window, cx);
                input.set_validator(|value, _| value.encode_utf16().count() <= 120, cx);
            });
        UiInputRegistry::ensure(BROWSER_BM_URL_KEY, "", "https://example.com", window, cx)
            .update(cx, |input, cx| input.set_placeholder("https://example.com", window, cx));
        UiInputRegistry::ensure(BROWSER_BM_GLYPH_KEY, "", "A", window, cx)
            .update(cx, |input, cx| input.set_validator(|value, _| value.encode_utf16().count() <= 4, cx));
        let panel = &mut self.side_panel_state.browser;
        if let Some(id) = id {
            let Some(bookmark) = self
                .vault_runtime
                .as_ref()
                .and_then(|v| v.payload().browser_bookmarks.as_deref())
                .and_then(|rows| {
                    rows.iter().find(|b| {
                        b.id == id
                            && (b.scope == BrowserBookmarkScope::AllHosts
                                || (panel.bookmark_owner.is_some() && b.host_id == panel.bookmark_owner))
                    })
                })
            else {
                return;
            };
            panel.bookmark_icon = Default::default();
            sites::fill_draft(panel, &bookmark.url);
            panel.bookmark_icon.image = bookmark.icon_data_url.clone().filter(|s| icons::valid_image(s));
            panel.bookmark_icon.color = icons::color(&bookmark.color).to_owned();
            panel.bookmark_icon.mode = if panel.bookmark_icon.image.is_some() {
                BookmarkIconChoice::Image
            } else if bookmark.icon_mode == Some(BrowserBookmarkIconMode::Custom) {
                BookmarkIconChoice::Text
            } else {
                BookmarkIconChoice::Website
            };
            UiInputRegistry::set_value(BROWSER_BM_GLYPH_KEY, &limited(&bookmark.icon, 4), window, cx);
            panel.bookmark_shared = bookmark.scope == BrowserBookmarkScope::AllHosts;
            panel.editing_bookmark = Some(id.into());
            UiInputRegistry::set_value(BROWSER_BM_TITLE_KEY, &limited(&bookmark.title, 120), window, cx);
            UiInputRegistry::set_value(BROWSER_BM_URL_KEY, &bookmark.url, window, cx);
        } else {
            panel.bookmark_icon = Default::default();
            UiInputRegistry::set_value(BROWSER_BM_GLYPH_KEY, "", window, cx);
            let title = panel
                .active_tab()
                .filter(|t| !t.url.is_empty())
                .map_or("", |t| t.title.as_str());
            UiInputRegistry::set_value(BROWSER_BM_TITLE_KEY, &limited(title, 120), window, cx);
            UiInputRegistry::set_value(BROWSER_BM_URL_KEY, &panel.url, window, cx);
            panel.bookmark_shared = false;
            panel.editing_bookmark = None;
        }
        panel.bookmarks_open = true;
        panel.downloads_open = false;
        panel.add_bookmark_open = true;
        panel.status_notice = None;
        UiInputRegistry::focus(BROWSER_BM_TITLE_KEY, window, cx);
        cx.notify();
    }

    pub(super) fn change_browser_bookmark(
        &mut self,
        title_and_url: Option<(&str, &str)>,
        remove: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input_owner = window.window_handle().window_id();
        let owner = self.browser_bookmark_owner(cx);
        if owner != self.side_panel_state.browser.bookmark_owner {
            self.project_browser_bookmarks(window, cx);
            cx.notify();
            return;
        }
        let owner = owner.unwrap_or_default();
        let result = (|| {
            let add = title_and_url
                .map(|(title, url)| {
                    let mut bookmark = netcatty_domain::browser_bookmarks::new_browser_bookmark(
                        &owner,
                        self.side_panel_state.browser.bookmark_shared,
                        title,
                        url,
                        chrono::Utc::now().timestamp_millis(),
                    )?;
                    let icon = &self.side_panel_state.browser.bookmark_icon;
                    if icon.busy {
                        return Err(DomainError::Validation(
                            "Bookmark image is still loading".into(),
                        ));
                    }
                    bookmark.color = icons::color(&icon.color).into();
                    match icon.mode {
                        BookmarkIconChoice::Website => {}
                        BookmarkIconChoice::Text => {
                            bookmark.icon_mode = Some(BrowserBookmarkIconMode::Custom);
                            let raw = UiInputRegistry::value(input_owner, BROWSER_BM_GLYPH_KEY, cx);
                            // The Electron store falls back to the title only for an
                            // empty input. An explicit all-space glyph saves as ◇.
                            if !raw.is_empty() {
                                let glyph = icons::glyph(&raw);
                                bookmark.icon = if glyph.is_empty() { "◇".into() } else { glyph };
                            }
                        }
                        BookmarkIconChoice::Image => {
                            bookmark.icon_mode = Some(BrowserBookmarkIconMode::Custom);
                            bookmark.icon_data_url = Some(icon.image.clone().filter(|s| icons::valid_image(s)).ok_or_else(|| {
                                DomainError::Validation("Choose a bookmark image".into())
                            })?);
                        }
                    }
                    Ok::<_, DomainError>(bookmark)
                })
                .transpose()?;
            self.vault_runtime
                .as_mut()
                .ok_or_else(|| DomainError::Storage("Vault is unavailable".into()))?
                .change_browser_bookmarks(
                    &owner,
                    add,
                    remove,
                    self.side_panel_state.browser.editing_bookmark.as_deref(),
                )
        })();
        match result {
            Ok(()) => {
                self.side_panel_state.browser.add_bookmark_open = false;
                self.side_panel_state.browser.editing_bookmark = None;
                self.side_panel_state.browser.status_notice = None;
                UiInputRegistry::set_value(BROWSER_BM_TITLE_KEY, "", window, cx);
                UiInputRegistry::set_value(BROWSER_BM_URL_KEY, "", window, cx);
                self.project_browser_bookmarks(window, cx);
            }
            Err(error) => self.side_panel_state.browser.status_notice = Some(error.to_string()),
        }
        cx.notify();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::*;
    use crate::shell::ui_test_support::{click, window};
    use gpui_kit::test::TestWindowExt;
    use netcatty_domain::{BuiltInHostProtocol, Host};
    use std::time::{Duration, Instant};

    pub(super) fn open_host(shell: &Entity<NetcattyShell>, ui: &mut VisualTestContext, id: &str) {
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.host_browsers.simulate_local_webview = false;
                let host = Host {
                    id: id.into(),
                    label: id.into(),
                    hostname: "localhost".into(),
                    protocol: Some(netcatty_domain::HostProtocol::BuiltIn(
                        BuiltInHostProtocol::Local,
                    )),
                    ..Default::default()
                };
                if s.find_host_with_group(id).is_none() {
                    s.vault_runtime
                        .as_mut()
                        .unwrap()
                        .upsert_host(host.clone())
                        .unwrap();
                    s.insert_host_in_group(
                        crate::runtime::vault_runtime::domain_host_to_ui(&host),
                        "",
                    );
                }
                s.activate_vault_host_protocol(id.into(), HostProtocol::Local, cx);
            })
        });
        let until = Instant::now() + Duration::from_secs(12);
        loop {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if ui.debug_bounds("terminal-toolbar-Browser").is_some()
                && ui.read(|cx| shell.read(cx).browser_bookmark_owner(cx).as_deref() == Some(id))
            {
                break;
            }
            assert!(Instant::now() < until, "terminal browser entry for {id}");
            std::thread::sleep(Duration::from_millis(4));
        }
        if ui.debug_bounds("hb-bookmarks-toggle").is_none() {
            click(ui, "terminal-toolbar-Browser");
        }
        if !host_browser::NativeHostBrowser::is_native_supported() {
            use crate::chrome::side_panel::state::BrowserRouteStatus;
            assert!(ui.debug_bounds("hb-route-state").is_some());
            assert!(ui.debug_bounds("hb-add-app-toggle").is_none());
            ui.update(|_, cx| {
                shell.update(cx, |s, cx| {
                    assert_eq!(s.side_panel_state.browser.route, BrowserRouteStatus::Unsupported);
                    s.host_browsers.simulate_local_webview = true;
                    cx.notify();
                });
            });
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
        }
        assert!(ui.debug_bounds("hb-add-app-toggle").is_some());
    }

    pub(super) fn field(ui: &mut VisualTestContext, id: &'static str, value: &str) {
        ui.update(|w, cx| {
            UiInputRegistry::set_value(id, "", w, cx);
            UiInputRegistry::focus(id, w, cx);
            w.input(value, cx);
        });
    }

    #[::core::prelude::v1::test]
    fn browser_downloads_toggle_closes_on_second_click_and_outside_click() {
        let profile = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(profile.path());
        app.background_executor.allow_parking();
        open_host(&shell, &mut ui, "downloads-owner");
        click(&mut ui,"hb-bookmarks-toggle");
        assert!(ui.debug_bounds("hb-drawer-add").is_some());
        ui.update(|_,cx| shell.update(cx,|shell,cx|{
            let panel=&mut shell.side_panel_state.browser;
            panel.download_menu=Some("old-row".into());
            panel.on_download_started();
            cx.notify();
        }));
        ui.run_until_parked();
        ui.update(|w,cx|w.render_frame(cx));
        assert!(ui.debug_bounds("hb-downloads-panel").is_some());
        assert!(ui.debug_bounds("hb-drawer-add").is_none());
        assert!(ui.read(|cx|shell.read(cx).side_panel_state.browser.download_menu.is_none()));
        click(&mut ui,"hb-downloads-toggle");
        assert!(ui.debug_bounds("hb-downloads-panel").is_none());
        for _ in 0..2 {
            click(&mut ui, "hb-downloads-toggle");
            assert!(ui.debug_bounds("hb-downloads-panel").is_some());
            let panel = ui.debug_bounds("hb-downloads-panel").unwrap();
            assert!(panel.size.width <= px(380.0));
            click(&mut ui, "hb-downloads-toggle");
            assert!(ui.debug_bounds("hb-downloads-panel").is_none());
        }
        click(&mut ui, "hb-downloads-toggle");
        ui.update(|w,cx|{
            shell.update(cx, |s, cx| {
                s.side_panel_state.browser.download_menu = Some("removed-in-another-session".into());
                s.project_browser_bookmarks(w, cx);
                assert!(s.side_panel_state.browser.download_menu.is_none());
                assert!(s.side_panel_state.browser.downloads_open);
            });
            let s=shell.read(cx);
            let ws=s.workspace_controller.get_workspace(&s.active_tab_id).unwrap();
            let focus=ws.read(cx).panes.values().next().unwrap().read(cx).focus_handle.clone();
            focus.focus(w,cx);
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("escape");
        ui.run_until_parked();
        ui.update(|w,cx|w.render_frame(cx));
        assert!(ui.debug_bounds("hb-downloads-panel").is_none(),"Escape while the terminal is focused");
        click(&mut ui, "hb-downloads-toggle");
        let surface = ui.debug_bounds("hb-downloads-dismiss").unwrap();
        // The panel resize handle owns the left edge. Click the backdrop above the popup.
        let popup = ui.debug_bounds("hb-downloads-panel").unwrap();
        let target = gpui_kit::point(surface.center().x, (surface.top() + popup.top()) / 2.);
        assert!(surface.contains(&target) && !popup.contains(&target));
        ui.simulate_click(target, gpui_kit::Modifiers::default());
        ui.run_until_parked();
        ui.update(|w,cx| w.render_frame(cx));
        assert!(ui.debug_bounds("hb-downloads-panel").is_none());
    }

    #[::core::prelude::v1::test]
    fn browser_pages_history_and_close_selection_are_independent_per_terminal() {
        let profile = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(profile.path());
        app.background_executor.allow_parking();
        open_host(&shell, &mut ui, "north");
        let owner = ui.read(|cx| shell.read(cx).active_tab_id.clone());
        let enter = |ui: &mut VisualTestContext, url: &str| {
            ui.update(|w, cx| {
                let input = shell.read(cx).browser_address_input.clone();
                input.update(cx, |field, cx| field.set_value(url.to_owned(), w, cx));
                input.read(cx).focus_handle(cx).focus(w, cx);
            });
            ui.simulate_keystrokes("enter");
            ui.run_until_parked();
        };
        let state =
            |ui: &VisualTestContext| ui.read(|cx| shell.read(cx).side_panel_state.browser.clone());
        let tab_control = |prefix: &str, id: &str| -> &'static str {
            Box::leak(format!("{prefix}{id}").into_boxed_str())
        };
        enter(&mut ui, "localhost:8021/a");
        enter(&mut ui, "localhost:8021/b");
        let first = state(&ui).active_tab_id;
        click(&mut ui, "hb-new-tab");
        let middle = state(&ui).active_tab_id;
        assert_ne!(first, middle);
        assert!(!state(&ui).can_go_back());
        enter(&mut ui, "localhost:8031/c");
        click(&mut ui, "hb-new-tab");
        let last = state(&ui).active_tab_id;
        enter(&mut ui, "localhost:8041/d");
        crate::shell::ui_test_support::drag(
            &mut ui,
            tab_control("hb-tab-", &last),
            tab_control("hb-tab-", &first),
            None,
        );
        assert_eq!(
            state(&ui)
                .tabs
                .iter()
                .map(|t| t.id.as_str())
                .collect::<Vec<_>>(),
            [last.as_str(), first.as_str(), middle.as_str()]
        );
        crate::shell::ui_test_support::drag(
            &mut ui,
            tab_control("hb-tab-", &middle),
            tab_control("hb-tab-", &last),
            None,
        );

        click(&mut ui, tab_control("hb-tab-", &middle));
        click(&mut ui, tab_control("hb-tab-close-", &middle));
        assert_eq!(state(&ui).active_tab_id, last);
        click(&mut ui, tab_control("hb-tab-", &first));
        assert!(state(&ui).can_go_back());
        click(&mut ui, "sp-browser-back");
        assert_eq!(state(&ui).url, "http://localhost:8021/a");
        open_host(&shell, &mut ui, "south");
        assert_eq!(state(&ui).tabs.len(), 1);
        assert!(state(&ui).url.is_empty());
        enter(&mut ui, "localhost:8051/e");
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.set_active_tab_id(owner.clone());
                cx.notify();
                w.refresh();
            })
        });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(state(&ui).url, "http://localhost:8021/a");
        assert_eq!(state(&ui).tabs.len(), 2);
        assert!(state(&ui).can_go_forward());
        ui.update(|w, cx| {
            shell
                .read(cx)
                .browser_address_input
                .read(cx)
                .focus_handle(cx)
                .focus(w, cx)
        });
        ui.simulate_keystrokes("cmd-l");
        ui.simulate_keystrokes("cmd-t");
        ui.run_until_parked();
        assert_eq!(state(&ui).tabs.len(), 3);
        assert!(state(&ui).url.is_empty());
        ui.update(|w, cx| {
            shell
                .read(cx)
                .browser_address_input
                .read(cx)
                .focus_handle(cx)
                .focus(w, cx)
        });
        ui.simulate_keystrokes("cmd-w");
        ui.run_until_parked();
        assert_eq!(state(&ui).tabs.len(), 2);

        app.quit();
    }

    #[::core::prelude::v1::test]
    fn bookmark_icon_editor_persists_a_glyph_and_imports_a_real_picture() {
        use base64::Engine;
        let profile = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(profile.path());
        app.background_executor.allow_parking();
        open_host(&shell, &mut ui, "first");
        click(&mut ui, "hb-add-app-toggle");
        field(&mut ui, BROWSER_BM_TITLE_KEY, "设备");
        field(&mut ui, BROWSER_BM_URL_KEY, "http://dashboard.test");
        click(&mut ui, "hb-icon-text");
        field(&mut ui, BROWSER_BM_GLYPH_KEY, "北🌲京");
        click(&mut ui, "hb-color-#7c3aed");
        click(&mut ui, "hb-bm-save");
        let tile = ui.read(|cx| shell.read(cx).side_panel_state.browser.bookmarks[0].clone());
        assert_eq!(
            (tile.glyph.as_str(), tile.color.as_str()),
            ("北🌲京", "#7c3aed")
        );
        let key: &'static str = Box::leak(format!("hb-edit-{}", tile.id).into_boxed_str());
        click(&mut ui, key);
        assert_eq!(
            ui.update(|window, cx| UiInputRegistry::value(window.window_handle().window_id(), BROWSER_BM_GLYPH_KEY, cx)),
            "北🌲京"
        );
        click(&mut ui, "hb-icon-image");
        let path = profile.path().join("mark.png");
        image::RgbaImage::from_pixel(410, 205, image::Rgba([3, 40, 160, 255]))
            .save(&path)
            .unwrap();
        click(&mut ui, "hb-icon-choose");
        assert!(app.did_prompt_for_paths());
        app.simulate_path_prompt_response(|options| {
            assert!(options.files && !options.directories);
            Some(vec![path.clone()])
        });
        let end = Instant::now() + Duration::from_secs(8);
        while ui.read(|cx| {
            shell
                .read(cx)
                .side_panel_state
                .browser
                .bookmark_icon
                .image
                .is_none()
        }) {
            assert!(Instant::now() < end, "image selected and decoded");
            ui.run_until_parked();
            std::thread::sleep(Duration::from_millis(5));
        }
        click(&mut ui, "hb-bm-save");
        app.quit();
        let vault = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
        let stored = &vault.payload().browser_bookmarks.as_ref().unwrap()[0];
        assert_eq!(stored.icon_mode, Some(BrowserBookmarkIconMode::Custom));
        let encoded = stored
            .icon_data_url
            .as_ref()
            .unwrap()
            .strip_prefix("data:image/png;base64,")
            .unwrap();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .unwrap();
        let image = image::load_from_memory(&bytes).unwrap().to_rgba8();
        assert_eq!(image.dimensions(), (96, 48));
        assert_eq!(image.get_pixel(0, 0).0, [3, 40, 160, 255]);
    }

    #[::core::prelude::v1::test]
    fn bookmark_images_accept_the_original_five_formats_and_reject_invalid_files() {
        use base64::{engine::general_purpose::STANDARD, Engine};
        let tmp = tempfile::tempdir().unwrap();
        let rgba = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            12,
            5,
            image::Rgba([41, 88, 152, 255]),
        ));
        for (extension, format, mime) in [
            ("png", image::ImageFormat::Png, "image/png"),
            ("jpg", image::ImageFormat::Jpeg, "image/jpeg"),
            ("webp", image::ImageFormat::WebP, "image/webp"),
            ("gif", image::ImageFormat::Gif, "image/gif"),
            ("ico", image::ImageFormat::Ico, "image/x-icon"),
        ] {
            let path = tmp.path().join(format!("picture.{extension}"));
            if format == image::ImageFormat::Jpeg {
                rgba.to_rgb8().save_with_format(&path, format).unwrap();
            } else {
                rgba.save_with_format(&path, format).unwrap();
            }
            let saved = read_bookmark_image(&path).unwrap();
            assert_eq!(
                saved,
                format!(
                    "data:{mime};base64,{}",
                    STANDARD.encode(std::fs::read(path).unwrap())
                )
            );
        }
        let broken = tmp.path().join("broken.png");
        std::fs::write(&broken, b"invalid").unwrap();
        assert_eq!(
            read_bookmark_image(&broken),
            Err("terminal.browser.iconError.decode")
        );
        assert_eq!(
            read_bookmark_image(&tmp.path().join("empty.txt")),
            Err("terminal.browser.iconError.file-type")
        );
        std::fs::File::create(&broken)
            .unwrap()
            .set_len(5 * 1024 * 1024 + 1)
            .unwrap();
        assert_eq!(
            read_bookmark_image(&broken),
            Err("terminal.browser.iconError.file-size")
        );
    }

    #[::core::prelude::v1::test]
    fn browser_bookmarks_follow_saved_order_then_title_across_scopes() {
        let profile = tempfile::tempdir().unwrap();
        let store = netcatty_domain::FileVaultStore::with_dir(profile.path().into());
        let mut snapshot = netcatty_domain::VaultSnapshot::default();
        let bookmark = |title, shared, order| {
            let mut row = netcatty_domain::browser_bookmarks::new_browser_bookmark(
                "first", shared, title, "https://example.test/", 1,
            )
            .unwrap();
            row.order = order;
            row
        };
        snapshot.payload.browser_bookmarks = Some(vec![
            bookmark("Bravo", false, 8),
            bookmark("Zulu", true, 1),
            bookmark("alpha", true, 8),
        ]);
        store.initialize_if_absent(snapshot).unwrap();
        let (app, shell, mut ui) = window(profile.path());
        app.background_executor.allow_parking();
        open_host(&shell, &mut ui, "first");
        ui.read(|cx| {
            let rows = &shell.read(cx).side_panel_state.browser.bookmarks;
            assert_eq!(
                rows.iter().map(|b| b.title.as_str()).collect::<Vec<_>>(),
                ["Zulu", "alpha", "Bravo"]
            );
        });
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn browser_bookmark_visibility_persistence_and_validation_use_real_window_controls() {
        let profile = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(profile.path());
        app.background_executor.allow_parking();
        open_host(&shell, &mut ui, "first");
        click(&mut ui, "hb-add-app-toggle");
        field(&mut ui, BROWSER_BM_TITLE_KEY, "本机资料");
        field(&mut ui, BROWSER_BM_URL_KEY, "file:///tmp/test-bookmark");
        click(&mut ui, "hb-bm-save");
        ui.update(|window, cx| {
            let browser = &shell.read(cx).side_panel_state.browser;
            assert!(browser.add_bookmark_open && browser.status_notice.is_some());
            assert!(browser.bookmarks.is_empty());
            assert_eq!(UiInputRegistry::value(window.window_handle().window_id(), BROWSER_BM_TITLE_KEY, cx), "本机资料");
        });
        field(&mut ui, BROWSER_BM_URL_KEY, "https://docs.example.test/one");
        click(&mut ui, "hb-bm-save");
        click(&mut ui, "hb-drawer-add");
        field(&mut ui, BROWSER_BM_TITLE_KEY, "共享");
        field(&mut ui, BROWSER_BM_URL_KEY, "https://example.test/releases");
        click(&mut ui, "hb-scope-all");
        click(&mut ui, "hb-bm-save");
        let titles = |shell: &Entity<NetcattyShell>, ui: &VisualTestContext| {
            ui.read(|cx| {
                shell
                    .read(cx)
                    .side_panel_state
                    .browser
                    .bookmarks
                    .iter()
                    .map(|b| b.title.clone())
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(titles(&shell, &ui), ["本机资料", "共享"]);
        open_host(&shell, &mut ui, "second");
        assert_eq!(titles(&shell, &ui), ["共享"]);
        app.quit();
        let (app, shell, mut ui) = window(profile.path());
        app.background_executor.allow_parking();
        open_host(&shell, &mut ui, "first");
        assert_eq!(titles(&shell, &ui), ["本机资料", "共享"]);
        let id = ui.read(|cx| {
            shell.read(cx).side_panel_state.browser.bookmarks[0]
                .id
                .clone()
        });
        click(&mut ui, "hb-bookmarks-toggle");
        click(&mut ui, Box::leak(format!("hb-edit-{id}").into_boxed_str()));
        assert_eq!(
            ui.update(|window, cx| UiInputRegistry::value(window.window_handle().window_id(), BROWSER_BM_TITLE_KEY, cx)),
            "本机资料"
        );
        field(&mut ui, BROWSER_BM_TITLE_KEY, "改名并共享");
        click(&mut ui, "hb-scope-all");
        click(&mut ui, "hb-bm-save");
        assert_eq!(titles(&shell, &ui), ["改名并共享", "共享"]);
        open_host(&shell, &mut ui, "second");
        assert_eq!(titles(&shell, &ui), ["改名并共享", "共享"]);
        click(&mut ui, "hb-bookmarks-toggle");
        click(
            &mut ui,
            Box::leak(format!("hb-delete-{id}").into_boxed_str()),
        );
        assert_eq!(titles(&shell, &ui), ["共享"]);
        ui.read(|cx| {
            assert!(
                shell.read(cx).side_panel_state.browser.url.is_empty(),
                "deleting must not navigate"
            )
        });
        app.quit();
        let vault = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
        let saved = vault.payload().browser_bookmarks.as_ref().unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].scope, BrowserBookmarkScope::AllHosts);
        assert!(saved[0].host_id.is_none());
    }
}

#[cfg(all(test, feature = "ui-tests", target_os = "macos"))]
#[path = "browser_bookmarks/capture_tests.rs"]
mod capture_tests;

#[cfg(all(test, feature = "ui-tests"))]
#[path = "browser_bookmarks/editor_tests.rs"]
mod editor_tests;

#[cfg(all(test, feature = "ui-tests"))]
#[path = "browser_bookmarks/site_tests.rs"]
mod site_tests;

#[cfg(all(test, feature = "ui-tests"))]
#[path = "browser_bookmarks/viewport_tests.rs"]
mod viewport_tests;
