use super::*;

pub(crate) fn history_label_key(id: &str) -> String {
    format!("vault.snippets.history.{id}")
}

// Electron uses the OS locale for toLocaleDateString, independently of the UI language.
fn history_date(date: chrono::NaiveDate, locale: &str) -> String {
    let format = match locale {
        "zh-CN" | "zh-TW" => "%Y/%-m/%-d",
        "ru" => "%d.%m.%Y",
        "es" => "%-d/%-m/%Y",
        "ar" => "%-d\u{200f}/%-m\u{200f}/%Y",
        _ => "%-m/%-d/%Y",
    };
    date.format(format).to_string()
}

fn relative_time(timestamp: i64, now: i64, m: Messages) -> String {
    let mins = now.saturating_sub(timestamp) / 60_000;
    let (key, count) = match mins {
        ..=0 => return m.text("snippets.history.time.justNow").to_owned(),
        1..=59 => ("snippets.history.time.minutesAgo", mins),
        60..=1439 => ("snippets.history.time.hoursAgo", mins / 60),
        1440..=10079 => ("snippets.history.time.daysAgo", mins / 1440),
        _ => {
            static LANGUAGE: std::sync::OnceLock<&str> = std::sync::OnceLock::new();
            let language = LANGUAGE.get_or_init(netcatty_domain::locale::preferred_system_language);
            return chrono::DateTime::from_timestamp_millis(timestamp)
                .map(|t| history_date(t.with_timezone(&chrono::Local).date_naive(), language))
                .unwrap_or_default();
        }
    };
    m.format(key, &[("count", &count.to_string())])
}

pub(super) fn render_shell_history_aside<V: 'static>(
    owner: WindowId,
    ui: &UiTokens,
    aside_width: f32,
    state: &SnippetsState,
    on_action: impl Fn(&mut V, SnippetsAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    use SnippetsAction as A;
    let m = Messages::current(cx);
    let now = chrono::Utc::now().timestamp_millis();
    let weak = cx.entity().downgrade();
    let click = |action: A| {
        let weak = weak.clone();
        let cb = on_action.clone();
        move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
            let _ = weak.update(cx, |v, cx| cb(v, action.clone(), w, cx));
        }
    };
    let mut list = div()
        .id("snippet-history-list")
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap(px(8.));
    if state.shell_history.is_empty() {
        list = list.child(
            div()
                .debug_selector(|| "snippet-history-empty".into())
                .flex()
                .flex_col()
                .items_center()
                .py(px(48.))
                .gap(px(4.))
                .text_color(ui.muted_foreground)
                .text_size(px(14.))
                .child(div().mb(px(8.)).opacity(0.5).child(Icon::new(IconName::Clock).size(px(32.))))
                .child(m.text("snippets.history.emptyTitle"))
                .child(
                    div()
                        .text_size(px(12.))
                        .child(m.text("snippets.history.emptyDesc")),
                ),
        );
    }
    for row in state.shell_history.iter().take(state.history_limit) {
        let id = &row.id;
        let editing = state.history_labels.contains(id);
        let copied = state
            .history_copied
            .as_ref()
            .is_some_and(|(last, _)| last == id);
        let group = SharedString::from(format!("snippet-history-{id}"));
        let mut card = div()
            .group(group.clone())
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(8.))
            .bg(ui.background.alpha(0.6))
            .rounded(px(8.))
            .border_1()
            .border_color(ui.border.alpha(0.5))
            .p(px(12.))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .items_start()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .font_family(MONO_FONT_FAMILY)
                                    .text_size(px(14.))
                                    .truncate()
                                    .child(row.command.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .truncate()
                                    .text_color(ui.muted_foreground)
                                    .child(format!(
                                        "{}  {}  {}",
                                        row.host_label,
                                        m.text("snippets.history.separator"),
                                        relative_time(row.timestamp, now, m)
                                    )),
                            ),
                    )
                    .when(!editing, |bar| {
                        bar.child(
                            div()
                                .flex()
                                .gap(px(4.))
                                .opacity(0.)
                                .group_hover(group, |s| s.opacity(1.))
                                .child(
                                    NcButton::new(
                                        SharedString::from(format!("hist-copy-{id}")),
                                        ui,
                                    )
                                    .variant(NcButtonVariant::Ghost)
                                    .size(NcButtonSize::Xs)
                                    .icon_size(px(14.))
                                    .accessibility_label(m.text("action.copy"))
                                    .icon(if copied {
                                        IconName::Check
                                    } else {
                                        IconName::Copy
                                    })
                                    .on_click(click(A::CopyHistory(id.clone()))),
                                )
                                .child(
                                    NcButton::new(
                                        SharedString::from(format!("hist-save-{id}")),
                                        ui,
                                    )
                                    .size(NcButtonSize::Xs)
                                    .label(m.text("common.save"))
                                    .on_click(click(A::LabelHistory(id.clone(), true))),
                                ),
                        )
                    }),
            );
        if editing {
            let key = history_label_key(id);
            let empty = UiInputRegistry::value(owner, &key, cx)
                .trim_matches(netcatty_domain::collation::js_whitespace)
                .is_empty();
            let save = A::SaveHistoryAsSnippet(id.clone());
            let submit = save.clone();
            let cb = on_action.clone();
            let selector = format!("hist-label-{id}");
            card = card
                .child(
                    div()
                        .mt(px(4.))
                        .id(SharedString::from(selector.clone()))
                        .debug_selector(move || selector.clone())
                        .child(
                            VaultLiveInput::new(
                                key,
                                "",
                                m.text("snippets.history.labelPlaceholder"),
                                ui,
                            )
                            .on_submit(view_text_callback(
                                cx,
                                cb,
                                move |_| submit.clone(),
                            )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(
                            NcButton::new(SharedString::from(format!("hist-cancel-{id}")), ui)
                                .variant(NcButtonVariant::Ghost)
                                .size(NcButtonSize::Compact)
                                .label(m.text("common.cancel"))
                                .on_click(click(A::LabelHistory(id.clone(), false))),
                        )
                        .child(
                            NcButton::new(SharedString::from(format!("hist-confirm-{id}")), ui)
                                .size(NcButtonSize::Compact)
                                .disabled(empty)
                                .label(m.text("snippets.history.saveAsSnippet"))
                                .on_click(click(save)),
                        ),
                );
        }
        list = list.child(card);
    }
    if state.shell_history.len() > state.history_limit {
        let scroll = state.history_scroll.clone();
        let cb = on_action.clone();
        list = list
            .on_scroll(cx.listener(move |v, _: &ScrollEvent, w, cx| {
                if scroll.max_offset().y + scroll.offset().y < px(100.) {
                    cb(v, A::MoreHistory, w, cx);
                }
            }))
            .child(
                div().flex().justify_center().py(px(16.)).child(
                    if state.history_loading.is_some() {
                        div()
                            .debug_selector(|| "hist-loading".into())
                            .child(netcatty_ui::controls::NcSpinner::new().size(20.))
                            .into_any_element()
                    } else {
                        NcButton::new("hist-more", ui)
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::Compact)
                            .label(m.text("snippets.history.loadMore"))
                            .on_click(click(A::MoreHistory))
                            .into_any_element()
                    },
                ),
            );
    }
    NcAsidePanel::new(
        "snippets-history-aside",
        m.text("snippets.history.title"),
        ui,
    )
    .subtitle(m.format(
        "snippets.history.subtitle",
        &[("count", &state.shell_history.len().to_string())],
    ))
    .width(aside_width)
    .content_padding((12., 12.))
    .track_scroll(&state.history_scroll)
    .show_back(true)
    .on_back(click(A::ToggleHistoryPanel))
    .on_close(click(A::ToggleHistoryPanel))
    .child(list)
}

#[::core::prelude::v1::test]
fn snippet_draft_history_short_dates_and_relative_boundaries() {
    let day = chrono::NaiveDate::from_ymd_opt(2025, 2, 7).unwrap();
    for (locale, display) in [
        ("en", "2/7/2025"),
        ("zh-CN", "2025/2/7"),
        ("zh-TW", "2025/2/7"),
        ("es", "7/2/2025"),
        ("ru", "07.02.2025"),
        ("ar", "7\u{200f}/2\u{200f}/2025"),
    ] {
        assert_eq!(history_date(day, locale), display);
    }
    let m = Messages::for_locale("en");
    for (minutes, expected) in [
        (-1, "just now"),
        (0, "just now"),
        (1, "1m ago"),
        (59, "59m ago"),
        (60, "1h ago"),
        (1439, "23h ago"),
        (1440, "1d ago"),
        (10079, "6d ago"),
    ] {
        assert_eq!(relative_time(0, minutes * 60_000, m), expected);
    }
}
