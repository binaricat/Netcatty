use super::*;
use netcatty_ui::i18n::Messages;
use netcatty_domain::agent_activity::{
    ActivityDetail, ActivityStatus, AgentActivity, AgentUsage, FileChangeKind,
};

use netcatty_domain::agent_activity::format_token_count;

fn status_text(status: ActivityStatus, labels: Messages) -> &'static str {
    labels.text(match status {
        ActivityStatus::Running => "ai.chat.activity.status.running",
        ActivityStatus::Completed => "ai.chat.activity.status.completed",
        ActivityStatus::Failed => "ai.chat.activity.status.failed",
    })
}

fn activity_icon(name: IconName, running: bool) -> AnyElement {
    let icon = Icon::new(if running {
        IconName::LoaderCircle
    } else {
        name
    })
    .size(px(12.))
    .flex_shrink_0();
    if running {
        icon.with_animation(
            "running",
            Animation::new(Duration::from_secs(1)).repeat(),
            |ic, p| ic.transform(Transformation::rotate(percentage(p))),
        )
        .into_any_element()
    } else {
        icon.into_any_element()
    }
}

fn activity_header(
    icon: IconName,
    title: &'static str,
    status: ActivityStatus,
    spin_when_running: bool,
    labels: Messages,
    t: UiTokens,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_color(t.foreground.alpha(0.8))
        .child(activity_icon(
            icon,
            spin_when_running && status == ActivityStatus::Running,
        ))
        .child(div().font_weight(FontWeight::MEDIUM).child(title))
        .child(
            div()
                .text_color(if status == ActivityStatus::Failed {
                    t.destructive
                } else {
                    t.muted_foreground
                })
                .child(format!("· {}", status_text(status, labels))),
        )
        .into_any_element()
}

fn activity_row(item: &AgentActivity, labels: Messages, t: UiTokens) -> AnyElement {
    let mut row = div()
        .id(SharedString::from(item.id.clone()))
        .min_w_0()
        .w_full()
        .flex()
        .gap(px(6.));
    match &item.detail {
        ActivityDetail::PlanUpdate { status, items } => {
            row = row
                .flex_col()
                .debug_selector(|| "ai-activity-plan".into())
                .child(activity_header(
                    IconName::Check,
                    labels.text("ai.chat.activity.plan"),
                    *status,
                    true,
                    labels,
                    t,
                ))
                .child(div().pl(px(2.)).flex().flex_col().gap(px(4.)).children(
                    items.iter().enumerate().map(|(i, step)| {
                        div()
                            .id(("plan-item", i))
                            .debug_selector(move || format!("ai-activity-step-{i}"))
                            .flex()
                            .items_start()
                            .gap(px(6.))
                            .text_color(t.muted_foreground)
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .mt(px(2.))
                                    .text_color(if step.completed {
                                        t.emerald()
                                    } else {
                                        t.muted_foreground
                                    })
                                    .child(activity_icon(
                                        if step.completed {
                                            IconName::CircleCheck
                                        } else {
                                            IconName::Circle
                                        },
                                        false,
                                    )),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .when(step.completed, |d| d.line_through().opacity(0.7))
                                    .child(step.text.clone()),
                            )
                    }),
                ));
        }
        ActivityDetail::FileChange { status, changes } => {
            row = row
                .flex_col()
                .debug_selector(|| "ai-activity-files".into())
                .child(activity_header(
                    IconName::FileDiff,
                    labels.text("ai.chat.activity.fileChanges"),
                    *status,
                    false,
                    labels,
                    t,
                ))
                .child(div().pl(px(2.)).flex().flex_col().gap(px(4.)).children(
                    changes.iter().enumerate().map(|(i, file)| {
                        let kind = match file.kind {
                            FileChangeKind::Add => "ai.chat.activity.file.add",
                            FileChangeKind::Update => "ai.chat.activity.file.update",
                            FileChangeKind::Delete => "ai.chat.activity.file.delete",
                        };
                        div()
                            .id(("file-change", i))
                            .debug_selector(move || format!("ai-activity-file-{i}"))
                            .min_w_0()
                            .flex()
                            .items_start()
                            .gap(px(6.))
                            .child(
                                div()
                                    .w(px(48.))
                                    .flex_shrink_0()
                                    .text_size(px(10.))
                                    .text_color(t.muted_foreground)
                                    .child(labels.text(kind).to_uppercase()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(11.))
                                    .font_family(MONO_FONT_FAMILY)
                                    .text_color(t.foreground.alpha(0.75))
                                    .child(file.path.clone()),
                            )
                    }),
                ));
        }
        ActivityDetail::WebSearch { query, status } => {
            let title = format!("{}: ", labels.text("ai.chat.activity.webSearch"));
            let status_label = format!(" · {}", status_text(*status, labels));
            let text = format!("{title}{query}{status_label}");
            let end = title.len() + query.len();
            let styled = StyledText::new(text).with_highlights([
                (
                    0..title.len(),
                    HighlightStyle {
                        font_weight: Some(FontWeight::MEDIUM),
                        color: Some(t.foreground.alpha(0.8)),
                        ..Default::default()
                    },
                ),
                (
                    end..end + status_label.len(),
                    HighlightStyle {
                        color: Some(t.muted_foreground.alpha(0.7)),
                        ..Default::default()
                    },
                ),
            ]);
            row = row
                .debug_selector(|| "ai-activity-search".into())
                .items_start()
                .text_color(t.muted_foreground)
                .child(div().flex_shrink_0().mt(px(2.)).child(activity_icon(
                    IconName::Search,
                    *status == ActivityStatus::Running,
                )))
                .child(div().flex_1().min_w_0().child(styled));
        }
        ActivityDetail::Warning { message, .. } => {
            row = row
                .debug_selector(|| "ai-activity-warning".into())
                .items_start()
                .text_color(t.amber())
                .child(
                    div()
                        .mt(px(2.))
                        .flex_shrink_0()
                        .child(activity_icon(IconName::TriangleAlert, false)),
                )
                .child(div().flex_1().min_w_0().child(message.clone()));
        }
    }
    row.into_any_element()
}

fn usage_strip(usage: AgentUsage, labels: Messages, t: UiTokens) -> AnyElement {
    let fields = [
        ("ai.chat.activity.usage", Some(usage.total())),
        ("ai.chat.activity.usage.input", Some(usage.input_tokens)),
        ("ai.chat.activity.usage.output", Some(usage.output_tokens)),
        (
            "ai.chat.activity.usage.cached",
            usage.cached_input_tokens.filter(|n| *n > 0 || usage.cache_hit_percent().is_some()),
        ),
        (
            "ai.chat.activity.usage.reasoning",
            usage.reasoning_tokens.filter(|n| *n > 0),
        ),
    ];
    div()
        .id("usage")
        .debug_selector(|| "ai-activity-usage".into())
        .w_full()
        .px(px(8.))
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(8.))
        .gap_y(px(2.))
        .font_features(tabular_numbers())
        .text_size(px(10.))
        .text_color(t.muted_foreground.alpha(0.7))
        .children(fields.into_iter().filter_map(|(key, n)| {
            let n = n?;
            let estimate = if key == "ai.chat.activity.usage" && usage.estimated == Some(true) {
                "~"
            } else {
                ""
            };
            let mut value = format_token_count(n);
            if key == "ai.chat.activity.usage.cached" {
                if let Some(rate) = usage.cache_hit_percent() {
                    value.push_str(&format!(" ({rate:.1}%)"));
                }
            }
            Some(
                div()
                    .id(key)
                    .debug_selector(move || {
                        format!("ai-usage-{}", key.rsplit('.').next().unwrap_or(key))
                    })
                    .whitespace_nowrap()
                    .child(format!(
                        "{} {estimate}{}",
                        labels.text(key),
                        value
                    )),
            )
        }))
        .into_any_element()
}

pub fn visible_activity_count(items: &[AgentActivity]) -> usize {
    items
        .iter()
        .filter(|item| !matches!(&item.detail, ActivityDetail::WebSearch { query, .. } if query.is_empty()))
        .count()
}

pub fn has_visible_activities(items: &[AgentActivity]) -> bool {
    visible_activity_count(items) > 0
}

pub fn ai_activity_group(
    id: impl Into<ElementId>,
    items: &[AgentActivity],
    usage: Option<AgentUsage>,
    expanded: bool,
    labels: Messages,
    on_toggle: Option<Rc<dyn Fn(&mut App)>>,
    tokens: &UiTokens,
) -> AnyElement {
    let t = *tokens;
    let id = id.into();
    let rows = items
        .iter()
        .filter(
            |item| !matches!(&item.detail,ActivityDetail::WebSearch{query,..} if query.is_empty()),
        )
        .collect::<Vec<_>>();
    let mut group = div()
        .w_full()
        .min_w_0()
        .my(px(6.))
        .flex()
        .flex_col()
        .gap(px(6.))
        .text_size(px(12.));
    if !rows.is_empty() {
        let count = rows.len();
        let mut button = div()
            .id((id.clone(), "toggle"))
            .debug_selector(|| "ai-activity-toggle".into())
            .w_full()
            .focusable()
            .tab_index(0)
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(8.))
            .py(px(6.))
            .rounded(px(6.))
            .cursor_pointer()
            .text_color(t.muted_foreground)
            .hover(move |s| s.bg(t.muted.alpha(0.3)).text_color(t.foreground))
            .child(activity_icon(
                if expanded {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                },
                false,
            ))
            .child(Icon::new(IconName::Activity).size(px(13.)))
            .child(div().flex_1().child(labels.text("ai.chat.activity.title")))
            .child(
                div()
                    .id("count")
                    .debug_selector(move || format!("ai-activity-count-{count}"))
                    .font_features(tabular_numbers())
                    .text_color(t.muted_foreground.alpha(0.7))
                    .child(count.to_string()),
            );
        if let Some(cb) = on_toggle {
            let mouse = cb.clone();
            button = button
                .on_click(move |_, _, cx| mouse(cx))
                .on_key_down(move |e, w, cx| {
                    if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                        w.prevent_default();
                        cx.stop_propagation();
                        cb(cx);
                    }
                });
        }
        group = group.child(div().w_full().child(button).when(expanded, |section| {
            section.child(
                div()
                    .id("activity-details")
                    .debug_selector(|| "ai-activity-details".into())
                    .w_full()
                    .mt(px(4.))
                    .p(px(8.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(t.border.alpha(0.3))
                    .bg(t.muted.alpha(0.1))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .children(rows.into_iter().map(|item| activity_row(item, labels, t))),
            )
        }));
    }
    group
        .when_some(usage, |d, u| d.child(usage_strip(u, labels, t)))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use netcatty_domain::agent_activity::{FileChange, PlanItem};

    #[::core::prelude::v1::test]
    fn visible_activity_count_filters_empty_web_search_and_keeps_all_four_kinds() {
        let empty_only = vec![AgentActivity {
            id: "ws-empty".into(),
            detail: ActivityDetail::WebSearch {
                status: ActivityStatus::Running,
                query: String::new(),
            },
        }];
        assert!(!has_visible_activities(&empty_only));
        assert_eq!(visible_activity_count(&empty_only), 0);

        let mixed = vec![
            AgentActivity {
                id: "ws-empty".into(),
                detail: ActivityDetail::WebSearch {
                    status: ActivityStatus::Running,
                    query: String::new(),
                },
            },
            AgentActivity {
                id: "ws-1".into(),
                detail: ActivityDetail::WebSearch {
                    status: ActivityStatus::Completed,
                    query: "gpui scroll".into(),
                },
            },
            AgentActivity {
                id: "fc-1".into(),
                detail: ActivityDetail::FileChange {
                    status: ActivityStatus::Failed,
                    changes: vec![FileChange {
                        path: "src/main.rs".into(),
                        kind: FileChangeKind::Update,
                    }],
                },
            },
            AgentActivity {
                id: "plan-1".into(),
                detail: ActivityDetail::PlanUpdate {
                    status: ActivityStatus::Running,
                    items: vec![PlanItem {
                        text: "Run tests".into(),
                        completed: false,
                    }],
                },
            },
            AgentActivity {
                id: "warn-1".into(),
                detail: ActivityDetail::Warning {
                    status: ActivityStatus::Completed,
                    message: "Retrying tool call".into(),
                },
            },
        ];
        assert!(has_visible_activities(&mixed));
        assert_eq!(visible_activity_count(&mixed), 4);
    }
}
