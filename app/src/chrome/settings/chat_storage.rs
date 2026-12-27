//! On-demand size of stored chat JSON. The result covers one vault snapshot.
use super::*;
use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
use netcatty_ui::i18n::Messages;
use tokio_util::sync::{CancellationToken, DropGuard};

#[derive(Default)]
pub(super) enum Measurement {
    #[default]
    Idle,
    Loading {
        _task: Task<()>,
        _cancel: DropGuard,
    },
    Ready {
        count: usize,
        bytes: u64,
        missing: usize,
    },
    Failed,
}
#[derive(Default)]
struct ByteCounter(u64);
impl std::io::Write for ByteCounter {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0 += data.len() as u64;
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
fn measure(view: &mut SettingsWindowView, cx: &mut Context<SettingsWindowView>) {
    if matches!(&view.chat_storage, Measurement::Loading { .. }) {
        return;
    }
    let Some(dir) = view.vault_runtime.as_ref().map(|v| v.root_dir().to_owned()) else {
        view.chat_storage = Measurement::Failed;
        cx.notify();
        return;
    };
    let cancel = CancellationToken::new();
    let guard = cancel.clone().drop_guard();
    let task = cx.spawn(async move |this, cx| {
        let result = cx
            .background_executor()
            .spawn(async move {
                if cancel.is_cancelled() {
                    return Measurement::Idle;
                }
                let Ok(rows) = ChatSessionStore::new(dir).read() else {
                    return Measurement::Failed;
                };
                let mut bytes = 0;
                let mut missing = 0;
                for record in &rows {
                    if cancel.is_cancelled() {
                        return Measurement::Idle;
                    }
                    let mut len = ByteCounter::default();
                    if serde_json::to_writer(&mut len, record).is_ok() {
                        bytes += len.0;
                    } else {
                        missing += 1;
                    }
                }
                Measurement::Ready {
                    count: rows.len(),
                    bytes,
                    missing,
                }
            })
            .await;
        let _ = this.update(cx, |view, cx| {
            view.chat_storage = result;
            cx.notify();
        });
    });
    view.chat_storage = Measurement::Loading {
        _task: task,
        _cancel: guard,
    };
    cx.notify();
}
fn size(bytes: u64, labels: Messages) -> String {
    let units = match labels.locale() {
        "ru" => ["Б", "кБ", "МБ", "ГБ", "ТБ"],
        "es" | "zh-CN" => ["B", "kB", "MB", "GB", "TB"],
        _ => ["byte", "kB", "MB", "GB", "TB"],
    };
    let index = (bytes.checked_ilog10().unwrap_or_default() / 3).min(4);
    let divisor = 1000_u64.pow(index);
    let tenths = ((u128::from(bytes) * 10 + u128::from(divisor) / 2) / u128::from(divisor)) as u64;
    format!(
        "{} {}",
        labels.with_numbers(|n| n.tenths(tenths)),
        units[index as usize]
    )
}
pub(super) fn row(view: &SettingsWindowView, cx: &mut Context<SettingsWindowView>) -> AnyElement {
    let labels = Messages::current(cx);
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let (description, button, loading) = match &view.chat_storage {
        Measurement::Ready {
            count,
            bytes,
            missing,
        } => {
            let mut s = labels.format(
                "ai.chatHistory.storageUsage.result",
                &[
                    ("count", &labels.with_numbers(|n| n.integer(*count))),
                    ("size", &size(*bytes, labels)),
                ],
            );
            if *missing > 0 {
                s.push(' ');
                s.push_str(&labels.format(
                    "ai.chatHistory.storageUsage.partial",
                    &[("count", &labels.with_numbers(|n| n.integer(*missing)))],
                ));
            }
            (s, "ai.chatHistory.storageUsage.measure", false)
        }
        Measurement::Loading { .. } => (
            labels
                .text("ai.chatHistory.storageUsage.description")
                .into(),
            "ai.chatHistory.storageUsage.measuring",
            true,
        ),
        Measurement::Failed => (
            labels.text("ai.chatHistory.storageUsage.error").into(),
            "ai.chatHistory.storageUsage.measure",
            false,
        ),
        Measurement::Idle => (
            labels
                .text("ai.chatHistory.storageUsage.description")
                .into(),
            "ai.chatHistory.storageUsage.measure",
            false,
        ),
    };
    // GPUI measures the local copy only. Keep exclusions from the original
    // read-only database separate from the current local record count.
    let mut description: String = description;
    if let Some(report) = view.vault_runtime.as_ref()
        .and_then(|vault| vault.snapshot().desktop_history_import.as_ref())
        .filter(|report| report.skipped_chats != 0 || report.skipped_replays != 0)
    {
        description.push(' ');
        description.push_str(&labels.format("ai.chatHistory.storageUsage.importSkipped", &[
            ("chats", &labels.with_numbers(|n| n.integer(report.skipped_chats))),
            ("replays", &labels.with_numbers(|n| n.integer(report.skipped_replays))),
        ]));
    }
    NcSettingRow::new(labels.text("ai.chatHistory.storageUsage"), &ui)
        .status_description("ai-history-storage-status", description)
        .control(
            NcButton::new("ai-chat-history-storage-usage", &ui)
                .variant(NcButtonVariant::Outline)
                .size(NcButtonSize::Sm)
                .font_size(px(14.))
                .accessibility_label(labels.text(button))
                .label(labels.text(button))
                .disabled(loading)
                .on_click(cx.listener(|v, _, _, cx| measure(v, cx))),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn chat_storage_fractions_and_units_follow_the_application_locale() {
        let en = Messages::for_locale("en");
        assert_eq!(
            en.with_numbers(|n| [n.tenths(0), n.tenths(1), n.tenths(10), n.tenths(120)]),
            ["0", "0.1", "1", "12"]
        );
        let ru = Messages::for_locale("ru");
        assert_eq!(ru.with_numbers(|n| n.tenths(1)), "0,1");
        for (n, locale, expected) in [
            (0, "en", "0 byte"),
            (1, "zh-CN", "1 B"),
            (999, "zh-TW", "999 byte"),
            (1000, "en", "1 kB"),
            (1250, "es", "1,3 kB"),
            (1_050_123, "ru", "1,1 МБ"),
            (1_000_030_000, "en", "1 GB"),
            (900_000_000_000_000, "zh-CN", "900 TB"),
        ] {
            assert_eq!(size(n, Messages::for_locale(locale)), expected);
        }
    }
}
