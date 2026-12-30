use super::*;

mod bookmarks;
mod controls;
mod editor;
mod site_icons;

mod tabs;

const DRAWER_WIDTH: f32 = 380.0;

pub(super) fn browser_tile_columns(width: f32, drawer: bool) -> u16 {
    let drawer_width = if drawer { DRAWER_WIDTH } else { 0.0 };
    let available = (width - drawer_width - 32.0).max(0.0);
    ((available + 4.0) / 114.0).floor().max(1.0) as u16
}

pub(super) fn browser_bookmark_glyph(bookmark: &super::super::state::BrowserBookmark, muted: Hsla) -> AnyElement {
    if let Some(image) = bookmark
        .custom_image
        .as_deref()
        .and_then(browser_bookmark_image)
    {
        return netcatty_ui::preview::image_preview(image)
            .size_full()
            .object_fit(ObjectFit::Contain)
            .into_any_element();
    }
    if bookmark.glyph.is_empty() {
        return Icon::new(IconName::Globe)
            .size(px(14.))
            .text_color(muted)
            .into_any_element();
    }
    let color = crate::chrome::vault::host_icon::parse_hex_color(&bookmark.color)
        .map(|c| rgb(c).into())
        .unwrap_or(muted);
    div()
        .text_size(px(12.))
        .text_color(color)
        .overflow_hidden()
        .child(bookmark.glyph.clone())
        .into_any_element()
}

pub(super) fn browser_bookmark_image(data: &str) -> Option<std::sync::Arc<Image>> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    if data.len() > 92_000 {
        return None;
    }
    let (mime, encoded) = data.strip_prefix("data:")?.split_once(";base64,")?;
    let format = match mime {
        "image/png" => ImageFormat::Png,
        "image/jpeg" => ImageFormat::Jpeg,
        "image/webp" => ImageFormat::Webp,
        "image/gif" => ImageFormat::Gif,
        "image/x-icon" | "image/vnd.microsoft.icon" => ImageFormat::Ico,
        _ => return None,
    };
    let bytes = STANDARD.decode(encoded).ok()?;
    if bytes.is_empty() || bytes.len() > 64 * 1024 {
        return None;
    }
    Some(std::sync::Arc::new(Image::from_bytes(format, bytes)))
}

pub fn render_host_browser_panel(
    tokens: &NetcattyTokens,
    state: &HostBrowserPanelState,
    address_input: &Entity<InputState>,
    pane_width: f32,
    dispatch: SidePanelDispatcher,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let border = tokens.border;
    let hover_bg = tokens.secondary.alpha(0.70);
    let ui = to_ui_tokens(tokens);
    let active_tab = state.active_tab();
    let has_url = !state.url.trim().is_empty();
    let is_loading = active_tab.is_some_and(|t| t.loading) || state.loading;
    let connected=state.route==BrowserRouteStatus::Connected;
    // Keep live webview bounds intact, but don't squeeze the start page into a sliver.
    let drawer_only = state.bookmarks_open
        && !(connected && has_url)
        && pane_width < DRAWER_WIDTH + crate::chrome::side_panel::state::TERMINAL_SIDE_PANEL_MIN_WIDTH;
    let show_start_page = connected && !has_url && !drawer_only;
    let messages = crate::chrome::i18n::Messages::current(cx);
    let on_bm_toggle = dispatch.clone();
    let retry_route=dispatch.clone();
    let on_close_bm = dispatch.clone();
    let on_toggle_add_bm = dispatch.clone();
    let drawer_add = dispatch.clone();
    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    let import_file = dispatch.clone();
    let bookmark_editor = (state.bookmarks_open && state.add_bookmark_open)
        .then(|| editor::render(tokens, state, dispatch.clone(), window, cx));
    let site_dialog = site_icons::editor(state, tokens, dispatch.clone(), window, cx);
    let site_menu = site_icons::menu(state, tokens, dispatch.clone(), messages);
    let has_site_overlay = site_dialog.is_some() || site_menu.is_some();
    let tab_strip = tabs::render(state, tokens, pane_width, dispatch.clone(), window, cx);

    // Virtualized Speed Dial bookmarks grid, Bookmarks drawer list, and Downloads popover
    let speed_dial_grid = (show_start_page && !state.bookmarks.is_empty()).then(|| {
        bookmarks::render_speed_dial_grid(
            &state.bookmarks,
            pane_width,
            state.bookmarks_open,
            tokens,
            dispatch.clone(),
            window,
            cx,
        )
    });
    let drawer_list = (state.bookmarks_open && !state.add_bookmark_open).then(|| {
        bookmarks::render_drawer_list(
            &state.bookmarks,
            tokens,
            messages,
            dispatch.clone(),
            window,
            cx,
        )
    });
    let downloads_overlay = state
        .downloads_open
        .then(|| browser_downloads::panel(state, tokens, dispatch.clone(), window, cx));

    let bounds_slot = state.viewport_bounds.clone();
    let snapshot = state.page_snapshot.as_ref().filter(|snapshot| {
        snapshot.tab_id == state.active_tab_id && snapshot.url == state.url
    });
    let viewport_canvas = canvas(
        move |bounds, window, _cx| {
            let visible = bounds.intersect(&window.content_mask().bounds)
                .intersect(&Bounds::new(point(px(0.),px(0.)), window.viewport_size()));
            *bounds_slot.lock() = Some(visible);
        },
        |_bounds, _state, _window, _cx| {},
    )
    .size_full();

    let shortcuts = dispatch.clone();
    let close_id = state.active_tab_id.clone();
    div()
        .id("host-browser-root")
        .capture_key_down(move |event, w, cx| {
            if has_site_overlay { return; }
            let mods = event.keystroke.modifiers;
            if !(mods.platform || mods.control) || mods.alt {
                return;
            }
            let action = match event.keystroke.key.to_ascii_lowercase().as_str() {
                "l" => SidePanelAction::BrowserFocusAddress,
                "t" => SidePanelAction::BrowserNewTab,
                "w" => SidePanelAction::BrowserCloseTab(close_id.clone()),
                "r" => SidePanelAction::BrowserReload,
                _ => return,
            };
            w.prevent_default();
            cx.stop_propagation();
            shortcuts(action, w, cx);
        })
        .relative()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .w_full()
        .bg(tokens.background)
        .text_color(fg)
        .flex()
        .flex_col()
        .overflow_hidden()
        // Official `host-browser-controls` (`shrink-0 border-b border-border/50`)
        .child(
            div()
                .id("host-browser-controls")
                .w_full()
                .flex_shrink_0()
                .border_b_1()
                .border_color(border.alpha(0.50))
                .flex()
                .flex_col()
                .child(tab_strip)
                // Row 2: Back / Forward / Reload + Editable URL Input + Bookmarks / Downloads (`px-1.5 py-1`)
                .child(
                    div()
                        .w_full()
                        .px(px(6.0))
                        .py(px(4.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(2.0))
                        .child(controls::navigation(
                            "sp-browser-back",
                            IconName::ArrowLeft,
                            messages.text("terminal.browser.back"),
                            !connected || !state.can_go_back(),
                            tokens,
                            SidePanelAction::BrowserBack,
                            dispatch.clone(),
                        ))
                        .child(controls::navigation(
                            "sp-browser-fwd",
                            IconName::ArrowRight,
                            messages.text("terminal.browser.forward"),
                            !connected || !state.can_go_forward(),
                            tokens,
                            SidePanelAction::BrowserForward,
                            dispatch.clone(),
                        ))
                        .child(controls::navigation(
                            "sp-browser-reload",
                            if is_loading {
                                IconName::Square
                            } else {
                                IconName::RotateCw
                            },
                            messages.text(if is_loading { "terminal.browser.stop" } else { "terminal.browser.reload" }),
                            !connected || !has_url,
                            tokens,
                            if is_loading {
                                SidePanelAction::BrowserStop
                            } else {
                                SidePanelAction::BrowserReload
                            },
                            dispatch.clone(),
                        ))
                        // Official editable address input (`mx-1 h-7 rounded-md border-border/50 bg-background px-2 text-xs`)
                        .child(
                            div()
                                .id("hb-address-bar")
                                .mx(px(4.0))
                                .flex_1()
                                .min_w_0()
                                .h(px(28.0))
                                .px(px(0.0))
                                .rounded(px(RADIUS_MD))
                                .border_1()
                                .border_color(tokens.border.alpha(0.5))
                                .bg(tokens.secondary.alpha(0.35))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(Input::new(address_input).appearance(false)),
                                ),
                        )
                        .child(browser_downloads::action_button(
                            div()
                                .id("hb-bookmarks-toggle")
                                .debug_selector(|| "hb-bookmarks-toggle".into())
                                .w(px(28.0))
                                .h(px(28.0))
                                .flex_shrink_0()
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .when(state.bookmarks_open, |el| {
                                    el.bg(tokens.secondary.alpha(0.70)).text_color(fg)
                                })
                                .when(!state.bookmarks_open, |el| {
                                    el.text_color(muted)
                                        .hover(move |s| s.bg(hover_bg).text_color(fg))
                                })
                                .focus_visible(move |s| s.bg(hover_bg)),
                            messages.text("terminal.browser.bookmarks"),
                            SidePanelAction::BrowserToggleBookmarks,
                            on_bm_toggle,
                        )
                                .child(Icon::new(IconName::Bookmark).size(px(14.0))),
                        )
                        .child(browser_downloads::toggle(state, tokens, dispatch.clone())),
                ),
        )
        .when_some(
            state.status_notice.clone().map(|text| controls::notice(text, tokens, messages.text("common.close"), state.certificate_retry.then(|| messages.text("terminal.browser.deviceCert")), dispatch.clone())),
            |el, strip| el.child(strip),
        )
        // Main Host Browser viewport + optional Bookmarks drawer
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_row()
                .overflow_hidden()
                .child(
                    div()
                        .id("host-browser-panel")
                        .debug_selector(|| "host-browser-panel".into())
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .overflow_hidden()
                        .when(!connected && !drawer_only,|el|el.child(div().id("hb-route-state").debug_selector(||"hb-route-state".into())
                            .size_full().p(px(24.)).flex().flex_col().items_center().justify_center().gap(px(12.))
                            .text_center().text_size(px(12.)).text_color(muted)
                            .child(match state.route {
                                BrowserRouteStatus::Unsupported => {
                                    #[cfg(windows)]
                                    let runtime = "Microsoft Edge WebView2 Runtime";
                                    #[cfg(target_os = "linux")]
                                    let runtime = "WebKitGTK 4.1";
                                    #[cfg(target_os = "macos")]
                                    let runtime = "macOS 14+";
                                    messages.format("terminal.browser.unsupportedPlatform", &[("runtime", runtime)])
                                }
                                BrowserRouteStatus::Connecting => messages.text("terminal.browser.connecting").to_owned(),
                                BrowserRouteStatus::NeedsSession => messages.text("terminal.browser.sshOnly").to_owned(),
                                _ => messages.text("terminal.browser.disconnected").to_owned(),
                            })
                            .when(state.route==BrowserRouteStatus::Disconnected,|d|d.child(NcButton::new("hb-route-retry",&ui)
                                .size(NcButtonSize::Sm).variant(NcButtonVariant::Secondary).label(messages.text("terminal.browser.retry"))
                                .on_click(move|_,w,cx|retry_route(SidePanelAction::BrowserToggleSocks5,w,cx))))))
                        .when(show_start_page, |el| {
                            el.p(px(16.0))
                                .flex()
                                .flex_col()
                                .gap(px(12.0))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(8.))
                                        .text_size(px(12.0))
                                        .text_color(muted)
                                        .child(messages.text("terminal.browser.bookmarks"))
                                        .child(browser_downloads::action_button(
                                            div()
                                                .id("hb-add-app-toggle")
                                                .debug_selector(|| "hb-add-app-toggle".into())
                                                .px(px(12.0))
                                                .h(px(28.0))
                                                .rounded(px(6.0))
                                                .cursor_pointer()
                                                .hover(move |s| s.bg(hover_bg))
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(4.0))
                                                .text_color(muted)
                                                .focus_visible(move |s| s.bg(hover_bg)),
                                            messages.text("terminal.browser.addBookmark"),
                                            SidePanelAction::BrowserNewBookmark,
                                            on_toggle_add_bm,
                                        )
                                                .child(Icon::new(IconName::Plus).size(px(12.0)))
                                                .child(
                                                    messages.text("terminal.browser.addBookmark"),
                                                ),
                                        ),
                                )
                                .when(
                                    state.bookmarks.is_empty(),
                                    |inner| {
                                        inner.child(
                                            div()
                                                .py(px(32.))
                                                .line_height(px(16.))
                                                .text_center()
                                                .text_size(px(12.))
                                                .text_color(muted)
                                                .child(messages.text("terminal.browser.empty")),
                                        )
                                    },
                                )
                                .when_some(speed_dial_grid, |inner, grid| inner.child(grid))
                        })
                        .when(connected && has_url, |el| {
                            let el = el.child(viewport_canvas);
                            #[cfg(target_os = "linux")]
                            let el = el.children(crate::shell::browser_viewport(state, window, cx));
                            el.when_some(snapshot, |el, snapshot| {
                                el.child(div().id("hb-page-snapshot")
                                    .debug_selector(|| "hb-page-snapshot".into())
                                    .absolute().inset_0().overflow_hidden()
                                    .child(netcatty_ui::preview::image_preview(snapshot.image.clone())
                                        .size_full().object_fit(ObjectFit::Fill)))
                            })
                        }),
                )
                .when(state.bookmarks_open, |el| {
                    el.child(
                        div()
                            .id("hb-bookmarks-drawer")
                            .when_else(drawer_only, |el| el.w_full(), |el| el.w(px(DRAWER_WIDTH)))
                            .max_w_full()
                            .h_full()
                            .flex_shrink_0()
                            .border_l_1()
                            .border_color(border.alpha(0.50))
                            .bg(tokens.background)
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .h(px(53.0))
                                    .px(px(16.0))
                                    .flex_shrink_0()
                                    .border_b_1()
                                    .border_color(border.alpha(0.60))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(14.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(fg)
                                            .child(messages.text(
                                                if state.editing_bookmark.is_some() {
                                                    "terminal.browser.editBookmark"
                                                } else if state.add_bookmark_open {
                                                    "terminal.browser.addBookmark"
                                                } else {
                                                    "terminal.browser.bookmarks"
                                                },
                                            )),
                                    )
                                    .when(!state.add_bookmark_open, |e| {
                                        #[cfg(any(target_os = "macos", target_os = "linux", windows))]
                                        let e = e.child(
                                            NcButton::new("hb-import-bookmarks-file", &ui)
                                                .size(NcButtonSize::Sm)
                                                .variant(NcButtonVariant::Ghost)
                                                .label(if messages.locale().starts_with("zh") { "从文件导入" } else { "Import file" })
                                                .on_click(move |_, w, cx| import_file(SidePanelAction::BrowserImportBookmarksFile, w, cx)),
                                        );
                                        e.child(
                                            NcButton::new("hb-drawer-add", &ui)
                                                .size(NcButtonSize::IconXs)
                                                .variant(NcButtonVariant::Ghost)
                                                .icon(IconName::Plus)
                                                .accessibility_label(
                                                    messages.text("terminal.browser.addBookmark"),
                                                )
                                                .on_click(move |_, w, cx| {
                                                    drawer_add(
                                                        SidePanelAction::BrowserNewBookmark,
                                                        w,
                                                        cx,
                                                    )
                                                }),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id("hb-bookmarks-close")
                                            .role(Role::Button)
                                            .aria_label(messages.text("common.close"))
                                            .focusable()
                                            .tab_index(0)
                                            .focus_visible(move |s| s.bg(hover_bg).text_color(fg))
                                            .on_key_down(bookmarks::close_key)
                                            .debug_selector(|| "hb-bookmarks-close".into())
                                            .w(px(28.0))
                                            .h(px(28.0))
                                            .rounded(px(6.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .text_color(muted)
                                            .hover(move |s| s.bg(hover_bg).text_color(fg))
                                            .on_click(move |_, w, cx| {
                                                on_close_bm(
                                                    SidePanelAction::BrowserToggleBookmarks,
                                                    w,
                                                    cx,
                                                );
                                            })
                                            .child(Icon::new(IconName::X).size(px(13.0))),
                                    ),
                            )
                            .when_some(bookmark_editor, |e, editor| e.child(editor))
                            .when_some(drawer_list, |e, list| e.child(list)),
                    )
                }),
        )
        .when_some(downloads_overlay, |root, overlay| root.child(overlay))
        .when_some(site_menu, |root, menu| root.child(menu))
        .when_some(site_dialog, |root, dialog| root.child(dialog))
        .into_any_element()
}

// ---------------------------------------------------------------------------
// 3. Scripts / Snippets (`ScriptsSidePanel.tsx` 1:1 parity)
// ---------------------------------------------------------------------------
