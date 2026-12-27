use super::*;
use crate::chrome::i18n::Messages;
use crate::runtime::sync_runtime::HistoryEvent;
use netcatty_domain::models::SyncHistoryAction;

fn time(timestamp: Option<i64>, now: i64, labels: Messages) -> String {
    let Some(ms) = timestamp.filter(|ms| *ms != 0) else {
        return labels.text("time.never").into();
    };
    match now.saturating_sub(ms) {
        ..60000 => labels.text("time.justNow").into(),
        diff @ 60000..3600000 => labels
            .text("time.minutesAgo")
            .replace("{minutes}", &(diff / 60000).to_string()),
        _ => chrono::DateTime::from_timestamp_millis(ms)
            .map(|date| {
                date.with_timezone(&chrono::Local)
                    .format("%Y%m%d %H%M")
                    .to_string()
            })
            .unwrap_or_else(|| labels.text("time.never").into()),
    }
}

pub(super) fn updated(timestamp: Option<i64>, now: i64, labels: Messages, muted: Hsla) -> Div {
    div()
        .text_size(px(10.))
        .text_color(muted)
        .child(time(timestamp, now, labels))
}

pub(super) fn recent(
    entries: &[HistoryEvent],
    now: i64,
    labels: Messages,
    tokens: &NetcattyTokens,
) -> Div {
    let muted = tokens.muted_foreground;
    let rows = entries.iter().take(5).enumerate().map(|(index, entry)| {
        let (key, icon) = match entry.action {
            SyncHistoryAction::Upload => ("sync.history.uploaded", IconName::ArrowUp),
            SyncHistoryAction::Download => ("sync.history.downloaded", IconName::ArrowDown),
            SyncHistoryAction::Merge | SyncHistoryAction::ConflictResolved => {
                ("sync.history.resolved", IconName::ArrowDown)
            }
        };
        let (color, icon): (Hsla, _) = if entry.failure.is_some() {
            (tokens.destructive, IconName::X)
        } else {
            (rgb(0x22c55e).into(), icon)
        };
        div()
            .debug_selector(move || format!("sync-activity-{index}"))
            .flex()
            .items_center()
            .gap(px(8.))
            .py(px(4.))
            .child(
                div()
                    .size(px(16.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(color.alpha(0.1))
                    .text_color(color)
                    .child(Icon::new(icon).size(px(10.))),
            )
            .child(div().flex_1().min_w_0().truncate().child(format!(
                "{} v{}",
                labels.text(key),
                entry.version
            )))
            .child(div().flex_none().text_color(muted.alpha(0.6)).child(time(
                Some(entry.timestamp),
                now,
                labels,
            )))
    });
    div()
        .text_size(px(12.))
        .text_color(muted)
        .child(labels.text("sync.recentActivity"))
        .child(
            div()
                .id("sync-recent-activity")
                .mt(px(6.))
                .max_h(px(128.))
                .overflow_y_scroll()
                .children(rows),
        )
}

#[cfg(test)]
mod tests;
