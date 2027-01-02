use super::*;

impl TerminalView {
    pub(in crate::view) fn completion_overlay(
        &mut self,
        window: &mut Window,
        palette: &crate::themes::TerminalPalette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // Shell history and other non-editing input stay quiet until the next edit.
        if self.completion.query_suppressed {
            return None;
        }
        let prefs = cx.try_global::<Preferences>().cloned().unwrap_or_default();
        let input = self.completion_input(window, cx);
        // Readline can deliver the erase and the replacement in separate PTY reads.
        // Keep the current selection while the shell repaints the line.
        if self.completion.awaiting_shell_redraw(input.as_ref().map(|(line, _, _)| line.as_str())) {
            return None;
        }
        let Some((line, col, row)) = input.filter(|(s, _, _)| {
            prefs.enabled
                && (prefs.ghost || prefs.popup)
                && !s.is_empty()
                && s.encode_utf16().count() >= prefs.min_chars
        }) else {
            if !self.completion.baseline.is_empty() {
                self.completion.clear()
            }
            self.completion.dismissed = None;
            return None;
        };
        if self.completion.dismissed.as_ref() == Some(&line) {
            return None;
        }
        let s = self.session.read(cx);
        let aligned = s.engine.aligned_prompt(
            &self.completion.tracker.typed_input_buffer,
            self.completion.tracker.typed_buffer_reliable,
            s.cwd.as_deref(),
        );
        // Pre-echo validation wait loop (`useTerminalAutocomplete.ts:907-931`, `04e-148`).
        if !aligned.allow_external_providers {
            let revision = self.completion.revision;
            self.completion.clear();
            if self
                .completion
                .tracker
                .should_repoll_for_echo_validation(Instant::now())
            {
                let delay = Duration::from_millis(prefs.debounce_ms);
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(delay).await;
                    let _ = this.update(cx, |v, cx| {
                        if v.completion.revision == revision.wrapping_add(1) {
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            return None;
        }
        self.completion.tracker.reset_echo_wait();
        // A shell can redraw the command over previous output. Show actionable rows
        // only while the live prompt can be recognized, as on the React fetch path.
        if !aligned.prompt.is_at_prompt {
            if !self.completion.baseline.is_empty() {
                self.completion.clear();
            }
            return None;
        }
        let prompt_text = aligned.prompt.prompt_text;
        let plugin_provider = self.callbacks.plugin_completion_provider.clone();
        let provider_available = plugin_provider.as_ref().is_some_and(|p| p.is_available());
        let allow_plugin_providers =
            crate::prompt_security::should_use_plugin_completion_provider_for_session(
                provider_available,
                aligned.allow_external_providers,
                s.engine.is_sensitive_input(),
                &prompt_text,
                s.engine.allow_host_style_greater_than(),
            );
        let query_policy = (s.completion_os, s.is_network_device, s.can_replace_completion_line());
        if self.completion.should_query(&line, query_policy) {
            self.completion.dismissed = None;
            let ghost = self
                .completion
                .ghost
                .take()
                .filter(|s| s.starts_with(&line) && s.len() > line.len());
            let fast = self
                .completion
                .last_query
                .replace(Instant::now())
                .is_some_and(|t| t.elapsed() < Duration::from_millis(40));
            self.completion.clear();
            self.completion.ghost = ghost;
            self.completion.baseline = line.clone();
            self.completion.visible_line = line.clone();
            self.completion.query_policy = Some(query_policy);
            let revision = self.completion.revision;
            let s = self.session.read(cx);
            let session_id = s.session_id.clone();
            let host = s.completion_host_key();
            let (os, is_network_device, allow_line_replacement) = query_policy;
            let mut config = prefs.clone();
            if is_network_device {
                config.skip_path_completion = true;
            }
            let history = self.callbacks.completion_history.clone();
            let query = line.clone();
            let prompt_text_for_query = prompt_text.clone();
            let library = cx.try_global::<crate::compose_snippets::Library>();
            let snippets = s
                .compose
                .available_snippets
                .iter()
                .filter(|snippet| {
                    library
                        .and_then(|g| g.options.get(&snippet.id))
                        .is_none_or(|opt| {
                            opt.visible_on_host(s.host_id.as_deref(), s.completion_group.as_deref())
                        })
                })
                .cloned()
                .collect::<Vec<_>>();

            let sink = s.sink.clone();
            let cwd = s.cwd.clone();
            let plugin_cwd = cwd.clone();
            let prompt_base = crate::autocomplete::cwd::listing_base(&prompt_text, os, &s.protocol);
            self.completion.prompt_base = prompt_base.clone();
            let limit = config.limit;
            let locale = netcatty_ui::i18n::Messages::current(cx).locale();
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(
                        config.debounce_ms.saturating_mul(if fast { 3 } else { 1 }),
                    ))
                    .await;
                if this
                    .read_with(cx, |v, _| v.completion.revision != revision)
                    .unwrap_or(true)
                {
                    return;
                }
                let entries = history.borrow().clone();
                let query_for_bg = query.clone();
                let skip_paths = config.skip_path_completion;
                let show_ghost = config.ghost;
                let (suggestions, path) = cx
                    .background_executor()
                    .spawn(async move {
                        let path = if skip_paths {
                            None
                        } else {
                            crate::autocomplete::PathQuery::for_prompt(
                                &query_for_bg,
                                os,
                                &prompt_text_for_query,
                            )
                        };
                        let result_limit = if path.is_some() { limit.max(24) } else { limit };
                        let mut results =
                            suggest(&query_for_bg, os, &host, &entries, &snippets, &config);
                        if allow_plugin_providers {
                            if let Some(provider) = plugin_provider {
                                let extra = provider.provide_completions(
                                    &query_for_bg,
                                    &session_id,
                                    plugin_cwd.as_deref(),
                                );
                                crate::autocomplete::merge_plugin_completions(
                                    &mut results,
                                    extra,
                                    result_limit,
                                );
                            }
                        }
                        crate::autocomplete::localize(&mut results, locale);
                        let mut limited = crate::autocomplete_runtime::limit_suggestions_for_prompt(
                            &prompt_text_for_query,
                            results,
                        );
                        if !allow_line_replacement {
                            limited.retain(|c| {
                                c.snippet.is_none() && c.text.starts_with(&query_for_bg)
                            });
                        }
                        (limited, path)
                    })
                    .await;
                let _ = this.update(cx, |v, cx| {
                    if v.completion.revision != revision {
                        return;
                    }
                    let current_input = v.current_completion_query(cx);
                    if !crate::autocomplete_runtime::is_same_autocomplete_query(
                        &query,
                        current_input.as_deref(),
                        v.completion.tracker.preview_active,
                        &v.completion.tracker.preview_baseline,
                    ) {
                        return;
                    }
                    v.completion.tracker.preview_baseline = query.clone();
                    if show_ghost {
                        let next_ghost = suggestions
                            .iter()
                            .find(|s| s.snippet.is_none())
                            .map(|s| s.text.as_str());
                        match crate::autocomplete_runtime::decide_ghost_suggestion(
                            v.completion.ghost.as_deref(),
                            &v.completion.baseline,
                            next_ghost,
                        ) {
                            crate::autocomplete_runtime::GhostSuggestionDecision::Keep => {}
                            crate::autocomplete_runtime::GhostSuggestionDecision::Show(next) => {
                                v.completion.tracker.ghost.show(
                                    &v.completion.baseline,
                                    &next,
                                    col,
                                    row,
                                );
                                v.completion.ghost = Some(next);
                            }
                            crate::autocomplete_runtime::GhostSuggestionDecision::Hide => {
                                v.completion.tracker.ghost.hide();
                                v.completion.ghost = None;
                            }
                        }
                    }
                    v.completion.suggestions = suggestions;
                    cx.notify();
                });
                if this
                    .read_with(cx, |v, _| v.completion.revision != revision)
                    .unwrap_or(true)
                {
                    return;
                }
                let path_limit =
                    crate::autocomplete::clamp_path_listing_limit(limit.max(24));
                let paths = path
                    .as_ref()
                    .and_then(|p| sink.completion_paths(p.listing_request(cwd, prompt_base.as_deref(), 100)));
                if let (Some(path), Some(rx)) = (path, paths) {
                    if let Ok(rows) = rx.recv().await {
                        let _ = this.update(cx, |v, cx| {
                            if v.completion.revision != revision {
                                return;
                            }
                            let current_input = v.current_completion_query(cx);
                            if v.completion.selected.is_none()
                                && crate::autocomplete_runtime::is_same_autocomplete_query(
                                    &query,
                                    current_input.as_deref(),
                                    v.completion.tracker.preview_active,
                                    &v.completion.tracker.preview_baseline,
                                )
                            {
                                path.extend(&mut v.completion.suggestions, rows, path_limit);
                                cx.notify();
                            }
                        });
                    }
                }
            })
            .detach();
        }
        if self.completion.suggestions.is_empty() && self.completion.ghost.is_none() {
            return None;
        }
        let m = *self.metrics.lock();
        let cell = m.cell_bounds(col, row);
        let x = (f32::from(cell.origin.x - m.bounds.origin.x)).max(0.);
        let y = f32::from(cell.origin.y - m.bounds.origin.y);
        let width = f32::from(m.bounds.size.width);
        let height = f32::from(m.bounds.size.height);
        let lh = f32::from(m.line_height);
        let mut layer = div().absolute().inset_0();
        if prefs.ghost {
            let ghost_tail = self
                .completion
                .tracker
                .ghost
                .ghost_tail()
                .map(str::to_owned)
                .or_else(|| {
                    self.completion
                        .ghost
                        .as_ref()
                        .and_then(|s| s.strip_prefix(&line))
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                });
            if let Some(tail) = ghost_tail {
                let (ghost_col, ghost_row) = if self.completion.tracker.ghost.visible {
                    (
                        self.completion.tracker.ghost.anchor_col,
                        self.completion.tracker.ghost.anchor_row,
                    )
                } else {
                    (col, row)
                };
                let ghost_cell = m.cell_bounds(ghost_col, ghost_row);
                let gx = (f32::from(ghost_cell.origin.x - m.bounds.origin.x)).max(0.);
                let gy = f32::from(ghost_cell.origin.y - m.bounds.origin.y);
                let config = self.session.read(cx).resolved_config(cx);
                layer = layer.child(
                    div()
                        .id("terminal-completion-ghost")
                        .debug_selector(|| "terminal-completion-ghost".into())
                        .absolute()
                        .left(px(gx))
                        .top(px(gy))
                        .max_w(px((width - gx).max(0.)))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .font_family(config.font_family)
                        .text_size(px(config.font_size))
                        .line_height(px(lh))
                        .text_color(palette.foreground.opacity(0.40))
                        .child(tail),
                );
            }
        }
        if prefs.popup && !self.completion.suggestions.is_empty() && width > 32. && height > 32. {
            let may_detail = self
                .completion
                .suggestions
                .iter()
                .any(|suggestion| !is_path_completion(suggestion.kind) && !suggestion.detail.is_empty());
            let list_h = (self.completion.suggestions.len() as f32 * 28. + 8.).min(240.);
            let desired = list_h.max(if may_detail { 96. } else { 0. });
            // A pending directory listing has no panel to reserve space for.
            let subdirs = self.completion.folders.iter().take_while(|f| f.has_entries()).count();
            let reserved = crate::autocomplete_runtime::autocomplete_popup_budget(width, subdirs, may_detail, 240.);
            let placement = crate::autocomplete_runtime::compute_autocomplete_popup_placement(
                crate::autocomplete_runtime::PopupPlacementInput {
                    anchor_top: y,
                    anchor_bottom: y + lh,
                    anchor_left: x,
                    viewport_width: width,
                    viewport_height: height,
                    desired_height: desired,
                    total_width: reserved.reserved_width,
                    max_height: 240.,
                    anchor_gap: 8.,
                    viewport_padding: 8.,
                    expand_upward_hint: false,
                    force_expand_upward: false,
                    clamp_viewport: None,
                    clamp_width: Some(reserved.clamp_width),
                },
            );
            let budget = crate::autocomplete_runtime::autocomplete_popup_budget(
                width,
                subdirs,
                may_detail,
                placement.max_height,
            );
            let paint = popup_paint(
                palette.background,
                palette.foreground,
                palette.cursor,
                palette.selection,
                placement.render_upward,
            );
            let h = list_h.min(placement.max_height);
            let top = placement.top;
            let left = placement.left;
            let menu_w = budget.main_width;
            let term_font = self.session.read(cx).resolved_config(cx).font_family;
            let colwidth = self
                .completion
                .suggestions
                .iter()
                .map(|s| s.label.chars().count())
                .max()
                .unwrap_or(0) as f32
                * 7.
                + 12.;
            let mut menu = div()
                .id("terminal-completion-menu")
                .debug_selector(|| "terminal-completion-menu".into())
                .cursor_pointer()
                .w(px(menu_w))
                .h(px(h))
                .flex_shrink_0()
                .py(px(4.))
                .overflow_y_scroll()
                .track_scroll(&self.completion.scroll)
                .border_1()
                .border_color(paint.border)
                .rounded(px(6.))
                .shadow(paint.shadow.clone())
                .bg(paint.bg)
                .text_color(paint.fg)
                .text_size(px(13.))
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_scroll(|_, _, cx| cx.stop_propagation());
            for (i, s) in self.completion.suggestions.iter().enumerate() {
                let selected = Some(i) == self.completion.selected;
                let hovered = Some(i) == self.completion.hovered;
                let chip = source_chip(s.kind);
                let tint: gpui_kit::Hsla = gpui_kit::rgb(chip.color).into();
                let source_name = chip.name;
                let badge = path_completion_icon(s.kind).unwrap_or_else(|| {
                    div()
                        .id(("terminal-completion-source", i))
                        .debug_selector(move || format!("terminal-completion-source-{i}"))
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .size(px(18.))
                        .rounded(px(3.))
                        .text_size(px(10.))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(tint)
                        .bg(tint.opacity(SOURCE_TINT_ALPHA))
                        .aria_label(source_name)
                        .tooltip(move |window, cx| {
                            netcatty_ui::controls::text_tooltip(source_name).build(window, cx)
                        })
                        .child(chip.label)
                        .into_any_element()
                });
                let has_inline = s.kind != "snippet" && !s.detail.is_empty();
                let frequency = (s.frequency > 1).then(|| {
                    div()
                        .text_size(px(10.))
                        .text_color(paint.dim)
                        .child(format!("×{}", s.frequency))
                });
                let keycap = selected.then(|| {
                    div()
                        .h(px(16.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(paint.dim.opacity(0.35))
                        .px(px(4.))
                        .text_size(px(11.))
                        .text_color(paint.dim)
                        .child(if s.kind == "folder" { "→" } else { "⏎" })
                });
                let column = colwidth.clamp(52., 150.).min(budget.available_width * 0.42);
                let item = div()
                    .id(("terminal-completion-row", i))
                    .debug_selector(move || format!("terminal-completion-{i}"))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(10.))
                    .h(px(28.))
                    .when(selected, |row| row.bg(paint.selected).shadow(paint.rail.clone()))
                    .when(!selected, |row| row.hover(|style| style.bg(paint.hover)))
                    .child(badge)
                    .child(
                        div()
                            .when(has_inline, |label| label.w(px(column)))
                            .when(!has_inline, |label| label.flex_1().min_w(px(0.)))
                            .truncate()
                            .text_color(paint.fg)
                            .font_weight(if selected {
                                gpui_kit::FontWeight::MEDIUM
                            } else {
                                gpui_kit::FontWeight::NORMAL
                            })
                            .child(s.label.clone()),
                    )
                    .when(has_inline, |row| {
                        let detail = s.detail.clone();
                        row.child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(px(11.))
                                .text_color(paint.dim)
                                .child(detail),
                        )
                    })
                    .children(frequency)
                    .children((s.kind == "folder").then(|| dir_chevron(0, i, selected || hovered, paint.dim)))
                    .children(keycap)
                    .on_hover(cx.listener(move |v, over, _, cx| {
                        if *over {
                            v.cancel_completion_hover_clear();
                            v.completion.hovered = Some(i);
                        } else if v.completion.hovered == Some(i) {
                            v.arm_completion_hover_clear(cx);
                        }
                        cx.notify()
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, _, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            v.accept_completion(i, false, window, cx);
                        }),
                    );
                menu = menu.child(item);
            }
            // Cursor-anchored flex row (`AutocompletePopup.tsx`). The outer box stays
            // free of mouse handlers so the gap cannot swallow clicks. A deferred anchor
            // paints above the terminal's overflow clip, matching the document portal.
            let folder_panels = self.render_completion_folders(&budget.folder_widths, h, &paint, cx);
            let mut assembly = div()
                .id("terminal-completion-assembly")
                .debug_selector(|| "terminal-completion-assembly".into())
                .flex()
                .flex_row()
                .gap(px(4.))
                .max_w(px(budget.available_width))
                .when(placement.render_upward, |row| row.items_end())
                .when(!placement.render_upward, |row| row.items_start())
                .child(menu)
                .children(folder_panels);
            if may_detail {
                let detail_index = self.completion.hovered.or(self.completion.selected);
                let detail = detail_index.and_then(|index| self.completion.suggestions.get(index));
                let visible = detail
                    .is_some_and(|item| !is_path_completion(item.kind) && !item.detail.is_empty());
                let mut panel = div()
                    .id("terminal-completion-detail")
                    .debug_selector(move || {
                        if visible {
                            "terminal-completion-detail".into()
                        } else {
                            "terminal-completion-detail-hidden".into()
                        }
                    })
                    .w(px(budget.detail_width))
                    .min_w(px(0.))
                    .h(px(budget.detail_height))
                    .overflow_y_scroll()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(paint.border)
                    .shadow(paint.shadow.clone())
                    .px(px(12.))
                    .py(px(10.))
                    .bg(paint.bg)
                    .text_color(paint.fg)
                    .text_size(px(13.))
                    .when(!visible, |panel| panel.opacity(0.));
                if visible {
                    if let Some(item) = detail {
                        let chip = source_chip(item.kind);
                        let tint: gpui_kit::Hsla = gpui_kit::rgb(chip.color).into();
                        let snippet = item.kind == "snippet";
                        let header = item.label.clone();
                        let body = item.detail.clone();
                        let font = term_font.clone();
                        panel = panel
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .on_scroll(|_, _, cx| cx.stop_propagation())
                            .on_hover(cx.listener(|view, over, _, cx| {
                                if *over {
                                    view.cancel_completion_hover_clear();
                                } else {
                                    view.arm_completion_hover_clear(cx);
                                }
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .mb(px(6.))
                                    .child(
                                        div()
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_size(px(13.))
                                            .truncate()
                                            .child(header),
                                    )
                                    .child(
                                        div()
                                            .px(px(5.))
                                            .py(px(1.))
                                            .rounded(px(3.))
                                            .text_size(px(10.))
                                            .text_color(tint)
                                            .bg(tint.opacity(SOURCE_TINT_ALPHA))
                                            .child(chip.name),
                                    ),
                            )
                            .child(detail_body(snippet, &body, &font, paint.dim));
                    }
                }
                assembly = assembly.child(panel);
            }
            let window_left = f32::from(m.bounds.origin.x) + left;
            let window_top = f32::from(m.bounds.origin.y) + top;
            layer = layer.child(
                gpui_kit::deferred(
                    gpui_kit::anchored()
                        .position(gpui_kit::point(px(window_left), px(window_top)))
                        .child(assembly),
                )
                .with_priority(10),
            );
        }
        Some(layer.into_any_element())
    }
}

