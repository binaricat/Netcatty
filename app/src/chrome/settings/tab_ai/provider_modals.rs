use super::*;

const PICKER_SEARCH: &str = "settings.ai.add_modal.search";

pub(super) fn open_picker(window: &mut Window, cx: &mut Context<SettingsWindowView>) {
    with_ai_store(cx.entity_id(), |store| {
        store.add_modal_open = true;
        store.add_modal_tab = ProviderPickerTab::All;
    });
    // Input registry setters only update an existing field. Build it before
    // focusing on the very first open, with this window's current locale.
    let messages = netcatty_ui::i18n::Messages::current(cx);
    UiInputRegistry::remove_prefix(window.window_handle().window_id(), PICKER_SEARCH, cx);
    UiInputRegistry::ensure(
        PICKER_SEARCH,
        "",
        messages.text("ai.providers.modal.searchPlaceholder"),
        window,
        cx,
    );
    UiInputRegistry::focus(PICKER_SEARCH, window, cx);
    cx.notify();
}

fn close_picker(
    view: &mut SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    with_ai_store(cx.entity_id(), |store| store.add_modal_open = false);
    window.focus(&view.focus_handle, cx);
    cx.notify();
}

pub(super) fn close_provider_editor(view: &mut SettingsWindowView, w: &mut Window, cx: &mut Context<SettingsWindowView>) {
    let trigger = with_ai_store(cx.entity_id(), |store| {
        let editor = store.editor.take()?;
        Some(if store.new_provider.take().is_some() {
            "ai-add-provider".to_owned()
        } else {
            format!("ai-prov-edit-{}", editor.provider_id)
        })
    });
    if let Some(id) = trigger {
        UiInputRegistry::remove_prefix(view.input_owner, "settings.ai.provider.", cx);
        view.select_trigger(&id, cx).focus(w, cx);
        cx.notify();
    }
}

pub(in crate::chrome::settings) fn picker_search_key(
    view: &mut SettingsWindowView,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> bool {
    if with_ai_store(cx.entity_id(), |store| store.remove_confirm.is_some()) {
        if event.keystroke.key == "escape" {
            with_ai_store(cx.entity_id(), |store| store.remove_confirm = None);
            window.focus(&view.focus_handle, cx);
            cx.stop_propagation();
            cx.notify();
        }
        return true;
    }
    if view.state.ai_sub_tab == AiSubTab::Providers && with_ai_store(cx.entity_id(), |s| s.editor.is_some()) {
        if event.keystroke.key == "escape" && view.open_select_id.is_none() {
            use gpui_kit::component::WindowExt as _;
            if window.focused_input(cx).is_some_and(|field| {
                field.as_input().is_some_and(|input| input.read(cx).is_composing())
            }) {
                return true;
            }
            let nested = with_ai_store(cx.entity_id(), |s| {
                let editor = s.editor.as_mut().unwrap();
                if editor.discovery.is_open {
                    editor.discovery.is_open = false;
                    true
                } else {
                    std::mem::take(&mut editor.show_icon_picker)
                }
            });
            if !nested { close_provider_editor(view, window, cx); }
            cx.stop_propagation();
            cx.notify();
        }
        return true;
    }
    if !with_ai_store(cx.entity_id(), |store| store.add_modal_open) {
        return false;
    }
    let key = &event.keystroke.key;
    let mods = event.keystroke.modifiers;
    if (mods.platform || mods.control) && key.eq_ignore_ascii_case("f") {
        UiInputRegistry::focus(PICKER_SEARCH, window, cx);
    } else if key == "escape" {
        let input = UiInputRegistry::input(view.input_owner, PICKER_SEARCH, cx);
        if let Some(field) = input.filter(|f| f.focus_handle(cx).is_focused(window)) {
            if field.read(cx).is_composing() {
                return true;
            }
            if !field.read(cx).value().is_empty() {
                UiInputRegistry::set_value(PICKER_SEARCH, "", window, cx);
                cx.stop_propagation();
                cx.notify();
                return true;
            }
        }
        close_picker(view, window, cx);
    } else {
        return true;
    }
    cx.stop_propagation();
    window.prevent_default();
    true
}

#[cfg(test)]
impl SettingsWindowView {
    pub(crate) fn capture_provider_picker(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        open_picker(window, cx);
        UiInputRegistry::set_value(PICKER_SEARCH, query, window, cx);
    }
    pub(crate) fn capture_provider_end(&self, delta: Pixels, cx: &mut Context<Self>) {
        let scroll = with_ai_store(cx.entity_id(), |s| s.editor_scroll.clone());
        scroll.set_offset(point(px(0.), (scroll.offset().y + delta).clamp(-scroll.max_offset().y, px(0.))));
        cx.notify();
    }
    pub(crate) fn capture_provider_editor(&mut self, headers: bool, w: &mut Window, cx: &mut Context<Self>) {
        let sample = ProviderConfig::from_preset("sample".to_owned(), AiProviderId::Custom);
        with_ai_store(cx.entity_id(), |store| {
            store.hydrated = true;
            store.providers = vec![sample.clone()];
        });
        open_provider_config_editor(self, &sample, w, cx);
        if headers {
            with_ai_store(cx.entity_id(), |s| s.editor.as_mut().unwrap().header_rows.push(HeaderRow {
                name: String::new(), value: String::new(),
            }));
        }
    }
    pub(crate) fn close_provider_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        close_picker(self, window, cx);
    }
}

pub(super) fn render_add_provider_modal(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    let input_owner = window.window_handle().window_id();
    let messages = crate::chrome::i18n::Messages::current(cx);
    let entity_id = cx.entity_id();
    let (is_open, active_tab, configured_ids) = with_ai_store(entity_id, |store| {
        let configured: HashSet<String> =
            store.providers.iter().map(|p| p.sponsor_key().to_owned()).collect();
        (store.add_modal_open, store.add_modal_tab, configured)
    });
    if !is_open {
        return None;
    }

    let tokens = view.tokens(cx).security_surface();
    let ui = to_ui_tokens(&tokens);
    let search_state = UiInputRegistry::ensure(
        "settings.ai.add_modal.search",
        "",
        messages.text("ai.providers.modal.searchPlaceholder"),
        window,
        &mut *cx,
    );
    let query = UiInputRegistry::value(input_owner, "settings.ai.add_modal.search", &*cx);
    let is_searching = !query.trim().is_empty();
    let matching = filter_provider_catalog(&query, messages);
    let counts = count_provider_catalog_by_tab(&matching);
    let scoped: Vec<ProviderCatalogEntry> = match active_tab.category() {
        None => matching,
        Some(cat) => matching.into_iter().filter(|e| e.category == cat).collect(),
    };
    let sections = group_provider_catalog(&scoped);
    let amber = hsl(38.0, 92.0, 50.0);
    let emerald = hsl(158.0, 64.0, 46.0);

    let viewport = window.viewport_size();
    let narrow = viewport.width < px(640.);
    use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
    let grid_scroll = window.use_keyed_state("ai-provider-grid-scroll", cx,
        |_, _| ScrollHandle::new()).read(cx).clone();
    let has_overflow = grid_scroll.max_offset().y > px(0.);
    let thumb: Hsla = if ui.is_dark { tokens.muted_foreground.alpha(0.4) } else { rgb(0xC6CBD2).into() };
    let mut rail = div()
        .id("ai-modal-categories")
        .flex_shrink_0()
        .when(narrow, |el| el.w_full().border_b_1().overflow_x_scroll())
        .when(!narrow, |el| {
            el.w(px(156.)).border_r_1().overflow_y_scroll()
        })
        .border_color(tokens.border.alpha(0.6))
        .bg(tokens.muted.alpha(0.20))
        .p(px(10.0))
        .flex()
        .when(!narrow, |el| el.flex_col())
        .gap(px(4.0));

    for &tab in PROVIDER_PICKER_TABS {
        if !narrow && tab == ProviderPickerTab::Official {
            rail = rail.child(
                div()
                    .my(px(4.0))
                    .border_t_1()
                    .border_color(tokens.border.alpha(0.5)),
            );
        }
        let is_active = tab == active_tab;
        let count = counts.get(&tab).copied().unwrap_or(0);
        let is_dimmed = is_searching && count == 0 && !is_active;
        let is_sponsor = tab == ProviderPickerTab::Sponsor;
        let hover_bg = tokens.muted.alpha(0.6);

        rail = rail.child(
            div()
                .id(SharedString::from(format!("ai-modal-tab-{tab:?}")))
                .debug_selector(move || format!("ai-modal-tab-{tab:?}"))
                .h(px(32.0))
                .flex_shrink_0()
                .px(px(10.0))
                .rounded(px(RADIUS_MD))
                .cursor_pointer()
                .bg(if is_active {
                    tokens.accent
                } else {
                    transparent_black()
                })
                .hover(move |s| s.bg(hover_bg))
                .when(is_dimmed, |el| el.opacity(0.45))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .on_click(cx.listener(move |_this, _, _, cx| {
                    let eid = cx.entity_id();
                    with_ai_store(eid, |store| {
                        store.add_modal_tab = tab;
                    });
                    cx.notify();
                }))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .min_w_0()
                        .when(is_sponsor, |el| {
                            el.child(
                                Icon::new(IconName::Sparkles)
                                    .size(px(12.0))
                                    .text_color(amber),
                            )
                        })
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(if is_active {
                                    FontWeight::MEDIUM
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(if is_active {
                                    tokens.accent_foreground
                                } else {
                                    tokens.muted_foreground
                                })
                                .truncate()
                                .child(tab.label(messages)),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(if is_active {
                            tokens.accent_foreground.alpha(0.75)
                        } else {
                            tokens.muted_foreground.alpha(0.7)
                        })
                        .child(count.to_string()),
                ),
        );
    }

    let grid_pane: AnyElement = if sections.is_empty() {
        div()
            .w_full()
            .py(px(48.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.foreground)
                    .child(messages.text("ai.providers.modal.noResults")),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(tokens.muted_foreground)
                    .max_w(px(300.))
                    .line_height(px(16.))
                    .text_center()
                    .child(messages.text("ai.providers.modal.noResultsHint")),
            )
            .child(
                NcButton::new("ai-modal-use-custom", &ui)
                    .variant(NcButtonVariant::Outline)
                    .size(NcButtonSize::Sm)
                    .font_size(px(14.))
                    .icon(IconName::Plus)
                    .label(messages.text("ai.providers.modal.useCustom"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        select_catalog_provider(this, AiProviderId::Custom, window, cx);
                    })),
            )
            .into_any_element()
    } else {
        let mut secs_col = div().w_full().flex().flex_col().gap(px(16.0));
        for sec in sections {
            let mut grid = div()
                .w_full()
                .grid()
                .grid_cols(if narrow { 1 } else { 2 })
                .gap(px(8.0));
            for entry in sec.entries {
                let pid = entry.provider_id;
                let is_configured = configured_ids.contains(&entry.key);
                let display_name = entry.name;
                let key = entry.key.clone();
                let selected = entry.sponsor.clone();
                let badge = entry.sponsor.as_ref().map(|s| s.localized(messages).badge.clone()).filter(|b| !b.is_empty());
                let subtitle = entry.subtitle;
                let hover_bg = if entry.sponsor.is_some() {
                    tokens.primary.alpha(0.08)
                } else {
                    tokens.accent.alpha(0.45)
                };

                grid = grid.child(
                    div()
                        .id(SharedString::from(format!(
                            "ai-modal-pick-{}",
                            entry.key
                        )))
                        .debug_selector(move || format!("ai-modal-pick-{}", key))
                        .relative()
                        .min_w_0()
                        .rounded(px(RADIUS_MD))
                        .border_1()
                        .border_color(if entry.sponsor.is_some() {
                            tokens.primary.alpha(0.25)
                        } else {
                            tokens.border.alpha(0.75)
                        })
                        .bg(if entry.sponsor.is_some() {
                            tokens.primary.alpha(0.03)
                        } else {
                            tokens.card.alpha(0.75)
                        })
                        .px(px(12.0))
                        .py(px(10.0))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_bg))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(if entry.sponsor.is_some() { 10. } else { 12. }))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            select_provider(this, pid, selected.as_deref(), window, cx);
                        }))
                        .child(render_provider_icon_badge(
                            pid,
                            None,
                            entry.sponsor.as_ref().map(|s| s.icon.as_str()),
                            &display_name,
                            32.0,
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(px(14.))
                                                .line_height(px(20.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(tokens.foreground)
                                                .truncate()
                                                .child(display_name),
                                        )
                                        .when_some(
                                            badge,
                                            |el, badge| {
                                                el.child(
                                                    div()
                                                        .px(px(5.0))
                                                        .py(px(1.0))
                                                        .rounded(px(RADIUS_FULL))
                                                        .bg(emerald.alpha(0.14))
                                                        .text_size(px(9.5))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(emerald)
                                                        .child(badge),
                                                )
                                            },
                                        )
                                        .when(is_configured, |el| {
                                            el.child(
                                                NcBadge::new(
                                                    messages.text("ai.providers.modal.added"),
                                                    &ui,
                                                )
                                                .variant(NcBadgeVariant::Secondary),
                                            )
                                        }),
                                )
                                .when(!subtitle.is_empty(), |el| {
                                    el.child(
                                        div()
                                            .text_size(px(11.))
                                            .line_height(px(16.))
                                            .text_color(tokens.muted_foreground)
                                            .truncate()
                                            .child(subtitle),
                                    )
                                }),
                        )
                        .when_some(entry.sponsor.as_ref().map(|s| s.url.clone()), |el, surl| {
                            el.child(
                                div()
                                    .id(SharedString::from(format!(
                                        "ai-modal-sponsor-link-{}",
                                        entry.key
                                    )))
                                    .w(px(24.0))
                                    .h(px(24.0))
                                    .rounded(px(6.0))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(tokens.muted_foreground)
                                    .hover(move |s| {
                                        s.bg(tokens.primary.alpha(0.12)).text_color(tokens.primary)
                                    })
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        open_external_https_url(&surl);
                                    })
                                    .child(Icon::new(IconName::ExternalLink).size(px(12.0))),
                            )
                        })
                        .when(entry.sponsor.is_none(), |el| {
                            el.child(
                                Icon::new(IconName::Plus)
                                    .size(px(13.0))
                                    .text_color(tokens.muted_foreground.alpha(0.5)),
                            )
                        }),
                );
            }

            secs_col = secs_col.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .when(sec.category == ProviderCatalogCategory::Sponsor, |el| {
                                el.child(
                                    Icon::new(IconName::Sparkles)
                                        .size(px(12.0))
                                        .text_color(amber),
                                )
                            })
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(16.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(tokens.muted_foreground)
                                    .child(sec.category.as_tab().label(messages)),
                            )
                            .when(sec.category == ProviderCatalogCategory::Sponsor, |el| {
                                el.child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_right()
                                        .text_size(px(11.))
                                        .line_height(px(16.))
                                        .text_color(tokens.muted_foreground.alpha(0.65))
                                        .truncate()
                                        .child(
                                            messages
                                                .text("ai.providers.modal.categoryHint.sponsor"),
                                        ),
                                )
                            }),
                    )
                    .child(grid),
            );
        }
        secs_col.into_any_element()
    };

    let mut card = div()
        .id("ai-add-provider-modal-card")
        .debug_selector(|| "ai-add-provider-modal-card".into())
        .w((viewport.width - px(32.)).max(px(1.)).min(px(760.)))
        .h((viewport.height * 0.82).min(px(560.)))
        .rounded(px(RADIUS_XL))
        .border_1()
        .border_color(tokens.border)
        .bg(tokens.background)
        .shadow(ui.dialog_shadow())
        .overflow_hidden()
        .flex()
        .flex_col()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation());

    card = card
        .child(
            div()
                .w_full()
                .flex_shrink_0()
                .relative()
                .pl(px(20.))
                .pr(px(48.))
                .pt(px(16.))
                .pb(px(12.))
                .border_b_1()
                .border_color(tokens.border.alpha(0.6))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(15.))
                        .line_height(px(21.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.foreground)
                        .child(messages.text("ai.providers.modal.title")),
                )
                .child(
                    div().absolute().right(px(14.)).top(px(14.)).child(
                        NcButton::new("ai-add-modal-close", &ui)
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::IconXs)
                            .icon_size(px(16.))
                            .icon(IconName::X)
                            .accessibility_label(messages.text("common.close"))
                            .on_click(cx.listener(|view, _, w, cx| close_picker(view, w, cx))),
                    ),
                )
                .child(
                    NcInput::new(&search_state, &ui)
                        .size(NcInputSize::Sm)
                        .font_size(px(14.))
                        .leading_icon(IconName::Search)
                        .when(!query.is_empty(), |inp| {
                            inp.trailing(
                                div()
                                    .id("ai-add-modal-clear-search")
                                    .debug_selector(|| "ai-add-modal-clear-search".into())
                                    .cursor_pointer()
                                    .text_color(tokens.muted_foreground)
                                    .on_click(cx.listener(|_this, _, window, cx| {
                                        UiInputRegistry::set_value(
                                            "settings.ai.add_modal.search",
                                            "",
                                            window,
                                            &mut *cx,
                                        );
                                        UiInputRegistry::focus(
                                            "settings.ai.add_modal.search",
                                            window,
                                            &mut *cx,
                                        );
                                        cx.notify();
                                    }))
                                    .child(Icon::new(IconName::X).size(px(12.0))),
                            )
                        }),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .when(narrow, |el| el.flex_col())
                .overflow_hidden()
                .child(rail)
                .child(
                    div().relative().flex_1().min_h_0().min_w_0().h_full()
                    .child(div()
                        .id("ai-add-modal-grid-scroll")
                        .debug_selector(|| "ai-add-modal-grid-scroll".into())
                        .size_full().track_scroll(&grid_scroll)
                        .overflow_y_scroll()
                        .p(px(16.0)).when(has_overflow, |el| el.pr(px(26.)))
                        .child(grid_pane))
                    .child({
                        let handle = grid_scroll.clone();
                        let entity = cx.entity();
                        canvas(|_, _, _| {}, move |_, _, _, cx| {
                            if has_overflow != (handle.max_offset().y > px(0.)) {
                                cx.defer(move |cx| entity.update(cx, |_, cx| cx.notify()));
                            }
                        })
                    })
                    .when(has_overflow, |el| el.child(Scrollbar::vertical(&grid_scroll)
                        .id("ai-provider-grid-thumb").mode(ScrollbarMode::Always)
                        .styles(move |s| s.track(|s| s.bg(Hsla::transparent_black()))
                            .thumb(move |s| s.bg(thumb).width(px(4.)).inset(px(3.)).radius(px(2.)))))) ,
                ),
        );

    let backdrop = div()
        .id("ai-add-provider-modal-backdrop")
        .absolute()
        .inset_0()
        .bg(hsla(0.0, 0.0, 0.0, 0.60))
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(|view, _, w, cx| close_picker(view, w, cx)))
        .child(card);

    Some(netcatty_ui::overlay::window_dialog_overlay(backdrop, window).into_any_element())
}

pub(super) fn select_catalog_provider(
    this: &mut SettingsWindowView,
    provider_id: AiProviderId,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    select_provider(this, provider_id, None, window, cx);
}

fn select_provider(
    this: &mut SettingsWindowView,
    provider_id: AiProviderId,
    sponsor: Option<&sponsors::Sponsor>,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    let eid = cx.entity_id();
    let ts = chrono::Utc::now().timestamp_millis();
    let rand4: String = uuid::Uuid::new_v4()
        .simple()
        .to_string()
        .chars()
        .take(4)
        .collect();
    let id = format!("provider_{ts}_{rand4}");
    let mut created = ProviderConfig::from_preset(id, provider_id);
    if let Some(sponsor) = sponsor {
        if !sponsor.active_at(chrono::Utc::now().timestamp()) {
            cx.notify();
            return;
        }
        sponsor.apply(&mut created, crate::chrome::i18n::Messages::current(cx));
    }
    with_ai_store(eid, |store| {
        store.add_modal_open = false;
        store.new_provider = Some(created.clone());
    });
    open_provider_config_editor(this, &created, window, cx);
}

pub(super) fn render_remove_provider_confirm_modal(
    view: &SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    let messages = crate::chrome::i18n::Messages::current(cx);
    let eid = cx.entity_id();
    let (pid, pname) = with_ai_store(eid, |store| store.remove_confirm.clone())?;
    let tokens = view.tokens(cx).security_surface();
    let ui = to_ui_tokens(&tokens);

    let title = messages.format("confirm.removeProvider", &[("name", &pname)]);
    let dialog = NcDialog::new("ai-remove-provider-dialog", title, &ui)
        .width(420.0)
        .on_close(cx.listener(|_this, _, _, cx| {
            let eid = cx.entity_id();
            with_ai_store(eid, |store| {
                store.remove_confirm = None;
            });
            cx.notify();
        }))
        .footer(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_end()
                .gap(px(8.0))
                .child(
                    NcButton::new("ai-remove-provider-cancel", &ui)
                        .variant(NcButtonVariant::Outline)
                        .size(NcButtonSize::Compact)
                        .label(messages.text("common.cancel"))
                        .on_click(cx.listener(|_this, _, _, cx| {
                            let eid = cx.entity_id();
                            with_ai_store(eid, |store| {
                                store.remove_confirm = None;
                            });
                            cx.notify();
                        })),
                )
                .child(
                    NcButton::new("ai-remove-provider-confirm", &ui)
                        .variant(NcButtonVariant::Destructive)
                        .size(NcButtonSize::Compact)
                        .label(messages.text("action.remove"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let eid = cx.entity_id();
                            let Some(runtime) = this.settings_runtime.as_mut() else {
                                return;
                            };
                            if let Err(error) = runtime.remove_ai_provider(&pid) {
                                crate::chrome::overlays::toast_error(error.to_string(), None);
                                return;
                            }
                            let ai = &runtime.settings().ai;
                            with_ai_store(eid, |store| {
                                store.providers = ai
                                    .providers
                                    .iter()
                                    .filter_map(ProviderConfig::from_json)
                                    .collect();
                                store.active_provider_id =
                                    ai.active_provider_id.clone().unwrap_or_default();
                                store.active_model_id =
                                    ai.active_model_id.clone().unwrap_or_default();
                                this.state.ai_providers = store
                                    .providers
                                    .iter()
                                    .map(ProviderConfig::to_local_summary)
                                    .collect();
                                if store.editor.as_ref().is_some_and(|e| e.provider_id == pid) {
                                    store.editor = None;
                                    UiInputRegistry::remove_prefix(
                                        this.input_owner,
                                        "settings.ai.provider.",
                                        cx,
                                    );
                                }
                                store.remove_confirm = None;
                            });
                            window.focus(&this.focus_handle, cx);
                            cx.notify();
                        })),
                ),
        );

    Some(dialog.into_any_element())
}
