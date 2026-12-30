use super::*;

#[derive(IntoElement)]
pub(super) struct AuditSearchInput {
    pub(super) input_key: String,
    pub(super) tokens: UiTokens,
}

impl RenderOnce for AuditSearchInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let rd_messages = netcatty_ui::i18n::Messages::current(cx);
        let entity = UiInputRegistry::ensure(
            &self.input_key,
            "",
            rd_messages.text("remoteDesktop.ai.audit.searchPlaceholder"),
            window,
            cx,
        );
        NcInput::new(&entity, &self.tokens)
            .size(NcInputSize::Sm)
            .height(px(32.))
            .padding_x(px(9.))
            .leading_icon(IconName::Search)
    }
}

pub(super) fn render_audit_dialog<V: 'static>(input_owner: gpui_kit::WindowId,
    tokens: &NetcattyTokens,
    ui_tokens: &UiTokens,
    session_id: &str,
    _host_title: &str,
    session_ui: &RemoteDesktopSessionUi,
    cx: &Context<V>,
) -> impl IntoElement {
    let rd_messages = netcatty_ui::i18n::Messages::current(cx);
    let mono = if cfg!(target_os = "macos") { "Menlo" } else { MONO_FONT_FAMILY };
    let amber = rgb(if ui_tokens.is_dark { 0xfbbf24 } else { 0xd97706 });
    let dark = ui_tokens.is_dark;
    let search_key = format!("rd.audit.search.{session_id}");
    let search_query = UiInputRegistry::value(input_owner, &search_key, cx);
    let scope_session = (!session_ui.audit_scope_all).then_some(session_id);
    let raw_entries = list_remote_desktop_audit_entries(scope_session);
    let entries = filter_audit_entries(&raw_entries, session_ui.audit_outcome_filter, &search_query);
    let has_entries = !raw_entries.is_empty();

    let sid_close = session_id.to_string();
    let sid_close_btn = session_id.to_string();
    let sid_scope_sess = session_id.to_string();
    let sid_scope_all = session_id.to_string();
    let sid_copy = session_id.to_string();
    let sid_clear = session_id.to_string();
    let scope_all = session_ui.audit_scope_all;

    let weak_close = cx.weak_entity();
    let weak_close_btn = cx.weak_entity();
    let weak_scope_sess = cx.weak_entity();
    let weak_scope_all = cx.weak_entity();
    let weak_copy = cx.weak_entity();
    let weak_clear = cx.weak_entity();

    let desc = if !scope_all {
        rd_messages.text("remoteDesktop.ai.audit.subtitleHost").to_string()
    } else {
        rd_messages.text("remoteDesktop.ai.audit.subtitleAll")
            .to_string()
    };

    deferred(
        NcDialog::new("rd-ai-audit-dialog", rd_messages.text("remoteDesktop.ai.audit.title"), ui_tokens)
            .description(desc)
            .shadcn_layout()
            .width(672.0)
            .title_font_size(16.)
            .title_line_height(24.)
            .title_prefix(Icon::new(IconName::Clock).size(px(17.)).text_color(tokens.primary))
            .backdrop_alpha(0.)
            .on_close(move |_, _, cx| {
                mutate_session_ui(&sid_close, cx, |s| s.audit_dialog_open = false);
                let _ = weak_close.update(cx, |_, cx| cx.notify());
            })
            .footer(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                NcButton::new("rd-audit-copy-json", ui_tokens)
                                    .variant(NcButtonVariant::Outline)
                                    .size(NcButtonSize::Sm)
                                    .icon(if session_ui.audit_copied.is_some() {
                                        IconName::Check
                                    } else {
                                        IconName::Copy
                                    })
                                    .label(if session_ui.audit_copied.is_some() {
                                        rd_messages.text("remoteDesktop.ai.audit.copied")
                                    } else {
                                        rd_messages.text("remoteDesktop.ai.audit.copyJson")
                                    })
                                    .disabled(!has_entries)
                                    .on_click(move |_, window, cx| {
                                        let json = export_remote_desktop_audit_json(
                                            (!scope_all).then_some(sid_copy.as_str()),
                                        );
                                        cx.write_to_clipboard(ClipboardItem::new_string(json));
                                        let stamp = std::time::Instant::now();
                                        mutate_session_ui(&sid_copy, cx, |s| s.audit_copied = Some(stamp));
                                        let sid = sid_copy.clone();
                                        let owner = weak_copy.clone();
                                        let timer = cx.background_executor().timer(std::time::Duration::from_millis(1800));
                                        window.spawn(cx, async move |cx| {
                                            timer.await;
                                            let _ = cx.update(|_, cx| {
                                                mutate_session_ui(&sid, cx, |s| {
                                                    if s.audit_copied == Some(stamp) {
                                                        s.audit_copied = None;
                                                    }
                                                });
                                                let _ = owner.update(cx, |_, cx| cx.notify());
                                            });
                                        }).detach();
                                        let _ = weak_copy.update(cx, |_, cx| cx.notify());
                                    }),
                            )
                            .child(
                                NcButton::new("rd-audit-clear", ui_tokens)
                                    .variant(NcButtonVariant::Ghost)
                                    .size(NcButtonSize::Sm)
                                    .icon(IconName::Trash)
                                    .text_colors(tokens.destructive, tokens.destructive)
                                    .label(rd_messages.text("remoteDesktop.ai.audit.clear"))
                                    .disabled(!has_entries)
                                    .on_click(move |_, _, cx| {
                                        clear_remote_desktop_audit_entries(
                                            (!scope_all).then_some(sid_clear.as_str()),
                                        );
                                        let _ = weak_clear.update(cx, |_, cx| cx.notify());
                                    }),
                            ),
                    )
                    .child(
                        NcButton::new("rd-audit-close", ui_tokens)
                            .variant(NcButtonVariant::Secondary)
                            .size(NcButtonSize::Sm)
                            .label(rd_messages.text("common.close"))
                            .on_click(move |_, _, cx| {
                                mutate_session_ui(&sid_close_btn, cx, |s| {
                                    s.audit_dialog_open = false
                                });
                                let _ = weak_close_btn.update(cx, |_, cx| cx.notify());
                            }),
                    ),
            )
            // Filter bar (This session / All + outcome pills)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(div().flex_1().min_w(px(180.)).child(AuditSearchInput {
                        input_key: search_key,
                        tokens: *ui_tokens,
                    }))
                    .child(
                        div()
                            .p(px(2.0))
                            .rounded(px(RADIUS_MD))
                            .border_1()
                            .border_color(tokens.border.alpha(0.65))
                            .bg(tokens.muted.alpha(0.40))
                            .flex()
                            .flex_row()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .id("rd-audit-scope-session")
                                    .px(px(7.0))
                                    .py(px(4.0))
                                    .rounded(px(RADIUS_SM))
                                    .cursor_pointer()
                                    .text_size(px(11.0))
                                    .when(!scope_all, |el| {
                                        el.bg(tokens.background)
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(tokens.foreground)
                                    })
                                    .when(scope_all, |el| el.text_color(tokens.muted_foreground))
                                    .on_click(move |_, _, cx| {
                                        mutate_session_ui(&sid_scope_sess, cx, |s| {
                                            s.audit_scope_all = false;
                                        });
                                        let _ = weak_scope_sess.update(cx, |_, cx| cx.notify());
                                    })
                                    .child(rd_messages.text("remoteDesktop.ai.audit.scopeSession")),
                            )
                            .child(
                                div()
                                    .id("rd-audit-scope-all")
                                    .px(px(7.0))
                                    .py(px(4.0))
                                    .rounded(px(RADIUS_SM))
                                    .cursor_pointer()
                                    .text_size(px(11.0))
                                    .when(scope_all, |el| {
                                        el.bg(tokens.background)
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(tokens.foreground)
                                    })
                                    .when(!scope_all, |el| el.text_color(tokens.muted_foreground))
                                    .on_click(move |_, _, cx| {
                                        mutate_session_ui(&sid_scope_all, cx, |s| {
                                            s.audit_scope_all = true;
                                        });
                                        let _ = weak_scope_all.update(cx, |_, cx| cx.notify());
                                    })
                                    .child(rd_messages.text("remoteDesktop.ai.audit.scopeAll")),
                            ),
                    )
                    .child(
                        div()
                            .p(px(2.0))
                            .rounded(px(RADIUS_MD))
                            .border_1()
                            .border_color(tokens.border.alpha(0.65))
                            .bg(tokens.muted.alpha(0.40))
                            .flex()
                            .flex_row()
                            .gap(px(2.0))
                            .children(
                                [
                                    (AuditOutcomeFilter::All, rd_messages.text("remoteDesktop.ai.audit.filterAll")),
                                    (AuditOutcomeFilter::Ok, rd_messages.text("remoteDesktop.ai.audit.filterOk")),
                                    (AuditOutcomeFilter::Preempted, rd_messages.text("remoteDesktop.ai.audit.filterPreempted")),
                                    (AuditOutcomeFilter::Issues, rd_messages.text("remoteDesktop.ai.audit.filterIssues")),
                                ]
                                .into_iter()
                                .map(|(f, lbl)| {
                                    let active = session_ui.audit_outcome_filter == f;
                                    let sid_f = session_id.to_string();
                                    let weak_f = cx.weak_entity();
                                    let id = match f {
                                        AuditOutcomeFilter::All => "rd-audit-flt-all",
                                        AuditOutcomeFilter::Ok => "rd-audit-flt-ok",
                                        AuditOutcomeFilter::Preempted => "rd-audit-flt-preempted",
                                        AuditOutcomeFilter::Issues => "rd-audit-flt-issues",
                                    };
                                    div().id(id).debug_selector(move || id.into())
                                        .px(px(7.0))
                                        .py(px(4.0))
                                        .rounded(px(RADIUS_SM))
                                        .cursor_pointer()
                                        .text_size(px(11.0))
                                        .when(active, |el| {
                                            el.bg(tokens.background)
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(tokens.foreground)
                                        })
                                        .when(!active, |el| el.text_color(tokens.muted_foreground))
                                        .on_click(move |_, _, cx| {
                                            mutate_session_ui(&sid_f, cx, |s| {
                                                s.audit_outcome_filter = f;
                                            });
                                            let _ = weak_f.update(cx, |_, cx| cx.notify());
                                        })
                                        .child(lbl)
                                }),
                            ),
                    ),
            )
            // Entry list / empty state
            .child(
                div()
                    .id("remote-desktop-audit-list")
                    .min_h(px(160.0))
                    .max_h(px(380.0))
                    .overflow_y_scroll()
                    .rounded(px(RADIUS_MD))
                    .border_1()
                    .border_color(tokens.border.alpha(0.65))
                    .bg(tokens.muted.alpha(0.20))
                    .flex()
                    .flex_col()
                    .when(entries.is_empty(), |this| {
                        this.items_center()
                            .justify_center()
                            .py(px(36.0))
                            .gap(px(6.0))
                            .text_size(px(12.0))
                            .text_color(tokens.muted_foreground)
                            .child(div().id("rd-audit-empty")
                                .debug_selector(|| "rd-audit-empty".into())
                                .child(Icon::new(IconName::Clock).size(px(20.)).text_color(tokens.muted_foreground.alpha(0.4))))
                            .child(rd_messages.text("remoteDesktop.ai.audit.empty"))
                    })
                    .children(entries.into_iter().enumerate().map(|(index, entry)| {
                        let (base, light_text, dark_text) = match entry.outcome {
                            RemoteDesktopAuditOutcome::Ok => (0x10b981, 0x059669, 0x34d399),
                            RemoteDesktopAuditOutcome::Preempted => (0xf59e0b, 0xd97706, 0xfbbf24),
                            RemoteDesktopAuditOutcome::Blocked | RemoteDesktopAuditOutcome::Denied =>
                                (0xf97316, 0xea580c, 0xfb923c),
                            RemoteDesktopAuditOutcome::Error => (0xef4444, 0xdc2626, 0xf87171),
                        };
                        let badge_col = rgb(base);
                        let mut stats = format!("{}/{}", entry.completed_actions, entry.action_count);
                        if let Some(ms) = entry.duration_ms {
                            stats.push_str(&format!("  {ms}ms"));
                        }
                        if let Ok(ms) = i64::try_from(entry.timestamp_ms) {
                            if let Some(time) = chrono::DateTime::from_timestamp_millis(ms) {
                                let local = time.with_timezone(&chrono::Local);
                                let fmt = if local.date_naive() == chrono::Local::now().date_naive() {
                                    "  %H:%M:%S"
                                } else {
                                    "  %Y-%m-%d %H:%M:%S"
                                };
                                stats.push_str(&local.format(fmt).to_string());
                            }
                        }
                        div()
                            .id(SharedString::from(format!("rd-audit-row-{}", entry.id)))
                            .px(px(14.0))
                            .py(px(10.0))
                            .flex_shrink_0()
                            .when(index > 0, |el| el.border_t_1())
                            .border_color(tokens.border.alpha(0.45))
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .flex_wrap()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .px(px(6.0))
                                                    .py(px(1.0))
                                                    .rounded(px(4.0))
                                                    .border_1()
                                                    .border_color(badge_col.alpha(0.35))
                                                    .bg(badge_col.alpha(0.12))
                                                    .text_size(px(10.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(if dark { dark_text } else { light_text }))
                                                    .child(rd_messages.text(match entry.outcome {
                                    RemoteDesktopAuditOutcome::Ok => "remoteDesktop.ai.audit.outcomeOk",
                                    RemoteDesktopAuditOutcome::Preempted => "remoteDesktop.ai.audit.outcomePreempted",
                                    RemoteDesktopAuditOutcome::Denied => "remoteDesktop.ai.audit.outcomeDenied",
                                    RemoteDesktopAuditOutcome::Error => "remoteDesktop.ai.audit.outcomeError",
                                    RemoteDesktopAuditOutcome::Blocked => "remoteDesktop.ai.audit.outcomeBlocked",
                                })),
                                            )
                                            .when_some(entry.protocol.clone(), |el, protocol| {
                                                el.child(div().text_size(px(10.0))
                                                    .bg(tokens.background)
                                                    .border_1().border_color(tokens.border.alpha(0.7))
                                                    .px(px(6.)).rounded(px(4.))
                                                    .font_family(mono)
                                                    .text_color(tokens.muted_foreground)
                                                    .child(protocol.to_uppercase()))
                                            })
                                            .when_some(entry.host_label.clone(), |el, hl| {
                                                el.child(
                                                    div()
                                                        .text_size(px(12.))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(tokens.foreground)
                                                        .child(hl),
                                                )
                                            })
                                            .when(!entry.high_risk_chords.is_empty(), |el| {
                                                el.child(
                                                    div()
                                                        .px(px(5.0))
                                                        .py(px(1.0))
                                                        .rounded(px(4.0))
                                                        .border_1()
                                                        .border_color(rgb(AMBER_500).alpha(0.4))
                                                        .bg(rgb(AMBER_500).alpha(0.12))
                                                        .flex().items_center().gap(px(4.))
                                                        .text_size(px(10.0))
                                                        .text_color(amber)
                                                        .child(Icon::new(IconName::ShieldAlert).size(px(10.)).text_color(amber))
                                                        .child(entry.high_risk_chords.join(", ")),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .font_family(mono)
                                            .text_size(px(11.))
                                            .text_color(tokens.muted_foreground)
                                            .child(stats),
                                    ),
                            )
                            .child(
                                div()
                                    .font_family(mono)
                                    .text_size(px(11.0))
                                    .text_color(tokens.foreground.alpha(0.90))
                                    .child(entry.summary.clone()),
                            )
                            .when(entry.error_code.is_some() || entry.error.is_some(), |row| {
                                let code = entry.error_code.map(|c| format!("[{c}] ")).unwrap_or_default();
                                row.child(div().flex().items_start().gap(px(6.)).text_color(amber).text_size(px(11.))
                                    .child(div().mt(px(2.)).flex_shrink_0()
                                        .child(Icon::new(IconName::TriangleAlert).size(px(12.)).text_color(amber)))
                                    .child(div().min_w_0().child(format!("{code}{}", entry.error.unwrap_or_default()))))
                            })
                    })),
            ),
    )
    .with_priority(Z_DIALOG)
}
