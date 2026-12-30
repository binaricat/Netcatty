use super::{FastPathInputEvent, KeyboardFlags, RdpCmd, TransportError};
use tokio::sync::{mpsc, oneshot};

// A large fast-path PDU can wrap the Windows input queue and repeat its tail.
// At most 16 BMP characters per write, including both press and release.
const MAX_TEXT_EVENTS: usize = 32;

pub(in crate::remote_desktop) async fn send_text(
    tx: &mpsc::Sender<RdpCmd>,
    text: &str,
    check: &(dyn Fn() -> Result<(), TransportError> + Sync),
) -> Result<(), TransportError> {
    let closed = || TransportError::Io("RDP session closed".into());
    for (index, events) in text_batches(text).enumerate() {
        if index != 0 {
            // Pace the producer after the previous write, never the display reader.
            tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        }
        check()?;
        let (written, ack) = oneshot::channel();
        tx.send(RdpCmd::Text { events, written })
            .await
            .map_err(|_| closed())?;
        ack.await.map_err(|_| closed())?;
    }
    Ok(())
}

/// Keep both halves of a surrogate pair and their releases in the same write.
fn text_batches(text: &str) -> impl Iterator<Item = Vec<FastPathInputEvent>> + '_ {
    let mut chars = text.chars().peekable();
    std::iter::from_fn(move || {
        let mut events = Vec::with_capacity(MAX_TEXT_EVENTS);
        while events.len() + 4 <= MAX_TEXT_EVENTS {
            let Some(mut ch) = chars.next() else { break };
            if ch == '\r' && chars.next_if_eq(&'\n').is_some() {
                ch = '\n';
            }
            for flags in [KeyboardFlags::empty(), KeyboardFlags::RELEASE] {
                match ch {
                    '\n' => events.push(FastPathInputEvent::KeyboardEvent(flags, 0x1c)),
                    '\t' => events.push(FastPathInputEvent::KeyboardEvent(flags, 0x0f)),
                    _ => {
                        for &unit in ch.encode_utf16(&mut [0; 2]).iter() {
                            events.push(FastPathInputEvent::UnicodeKeyboardEvent(flags, unit));
                        }
                    }
                }
            }
        }
        (!events.is_empty()).then_some(events)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use FastPathInputEvent::{KeyboardEvent, UnicodeKeyboardEvent};

    #[test]
    fn urls_never_turn_into_scancodes() {
        for text in [
            "www.baidu.com",
            "https://www.baidu.com",
            "今天的天气？A/a:!@#$%",
        ] {
            let actual = text_batches(text).flatten().collect::<Vec<_>>();
            let expected: Vec<_> = text
                .encode_utf16()
                .flat_map(|unit| {
                    [
                        UnicodeKeyboardEvent(KeyboardFlags::empty(), unit),
                        UnicodeKeyboardEvent(KeyboardFlags::RELEASE, unit),
                    ]
                })
                .collect();
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn only_newlines_and_tabs_use_physical_keys() {
        let down = KeyboardFlags::empty();
        let up = KeyboardFlags::RELEASE;
        assert_eq!(
            text_batches("\r\n\t\n\r").flatten().collect::<Vec<_>>(),
            [
                KeyboardEvent(down, 28),
                KeyboardEvent(up, 28),
                KeyboardEvent(down, 15),
                KeyboardEvent(up, 15),
                KeyboardEvent(down, 28),
                KeyboardEvent(up, 28),
                UnicodeKeyboardEvent(down, 13),
                UnicodeKeyboardEvent(up, 13),
            ]
        );
    }

    #[tokio::test]
    async fn cancelled_input_does_not_queue_the_rest_of_the_text() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let blocked = AtomicBool::new(false);
        let (tx, mut rx) = mpsc::channel(8);
        let check = || {
            if blocked.load(Ordering::Acquire) {
                Err(TransportError::Cancelled)
            } else {
                Ok(())
            }
        };
        let receive = async {
            let Some(RdpCmd::Text { events, written }) = rx.recv().await else {
                panic!()
            };
            assert!(events.len() <= MAX_TEXT_EVENTS);
            assert!(rx.is_empty());
            blocked.store(true, Ordering::Release);
            written.send(()).unwrap();
        };
        let text = "w".repeat(100);
        let (result, ()) = tokio::join!(send_text(&tx, &text, &check), receive);
        assert!(matches!(result, Err(TransportError::Cancelled)));
        assert!(rx.is_empty());
    }

    #[test]
    fn long_text_keeps_surrogate_pairs_together() {
        let text = format!("{}🙂{}", "w".repeat(125), "中".repeat(1873));
        let mut received = String::new();
        for events in text_batches(&text) {
            assert!(events.len() <= MAX_TEXT_EVENTS);
            let mut down = Vec::new();
            let mut up = Vec::new();
            for event in events {
                let UnicodeKeyboardEvent(flags, unit) = event else {
                    panic!()
                };
                if flags.is_empty() {
                    down.push(unit);
                } else {
                    up.push(unit);
                }
            }
            assert_eq!(down, up);
            received.push_str(&String::from_utf16(&down).unwrap());
        }
        assert_eq!(received, text);
    }
}
