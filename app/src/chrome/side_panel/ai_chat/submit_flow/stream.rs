use super::AiStreamChunk;

/// Collapse adjacent deltas already in the queue before copying the chat
/// snapshot and refreshing. Never wait for a second token or cross a tool event.
pub(super) struct ReplyStream {
    rx: async_channel::Receiver<AiStreamChunk>,
    pending: Option<AiStreamChunk>,
}

impl ReplyStream {
    pub(super) fn new(rx: async_channel::Receiver<AiStreamChunk>) -> Self {
        Self { rx, pending: None }
    }

    /// Store a native session as soon as the peer announces it, even if
    /// the user stops the turn before the first token. A simultaneous Done
    /// must not clear the streaming placeholder before this callback runs.
    pub(super) async fn next_with_thread(
        &mut self,
        thread: &mut Option<async_channel::Receiver<String>>,
        publish: impl FnOnce(&str),
    ) -> Option<AiStreamChunk> {
        use futures::FutureExt;
        if let Some(receiver) = thread.as_ref() {
            let received = futures::select_biased! {
                value = receiver.recv().fuse() => value,
                chunk = self.next().fuse() => return chunk,
            };
            *thread = None;
            if let Ok(id) = received {
                publish(&id);
            }
        }
        self.next().await
    }

    pub(super) async fn next(&mut self) -> Option<AiStreamChunk> {
        use AiStreamChunk::{ReasoningDelta, TextDelta};
        let mut chunk = match self.pending.take() {
            Some(chunk) => chunk,
            None => self.rx.recv().await.ok()?,
        };
        if !matches!(chunk, TextDelta(_) | ReasoningDelta(_)) {
            return Some(chunk);
        }
        for _ in 1..64 {
            let Ok(next) = self.rx.try_recv() else { break };
            match (&mut chunk, next) {
                (TextDelta(text), TextDelta(delta))
                | (ReasoningDelta(text), ReasoningDelta(delta)) => text.push_str(&delta),
                (_, other) => {
                    self.pending = Some(other);
                    break;
                }
            }
        }
        Some(chunk)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::{executor::block_on, FutureExt};
    use AiStreamChunk::{Done, ReasoningDelta, TextDelta, ToolCall};

    #[test]
    fn bursts_preserve_tool_boundaries_and_slow_tokens_do_not_wait() {
        let (tx, rx) = async_channel::unbounded();
        let mut stream = ReplyStream::new(rx);
        tx.try_send(TextDelta("first".into())).unwrap();
        assert!(matches!(stream.next().now_or_never(), Some(Some(TextDelta(s))) if s == "first"));
        for chunk in [
            ReasoningDelta("想".into()),
            ReasoningDelta("法".into()),
            TextDelta("答".into()),
            TextDelta("案".into()),
            ToolCall {
                id: "id".into(),
                name: "test".into(),
                arguments_json: "{}".into(),
            },
            TextDelta("后".into()),
            Done,
        ] {
            tx.try_send(chunk).unwrap();
        }
        drop(tx);
        block_on(async {
            assert!(matches!(stream.next().await, Some(ReasoningDelta(s)) if s == "想法"));
            assert!(matches!(stream.next().await, Some(TextDelta(s)) if s == "答案"));
            assert!(matches!(stream.next().await, Some(ToolCall { .. })));
            assert!(matches!(stream.next().await, Some(TextDelta(s)) if s == "后"));
            assert!(matches!(stream.next().await, Some(Done)));
            assert!(stream.next().await.is_none());
        });
    }

    #[test]
    fn external_session_id_precedes_slow_tokens_and_simultaneous_completion() {
        for done in [false, true] {
            let (tx, rx) = async_channel::unbounded();
            let (thread_tx, thread_rx) = async_channel::bounded(1);
            let mut thread = Some(thread_rx);
            let mut stream = ReplyStream::new(rx);
            thread_tx.try_send("local-session".into()).unwrap();
            if done {
                tx.try_send(Done).unwrap();
            }
            let mut published = String::new();
            let result = stream
                .next_with_thread(&mut thread, |id| published.push_str(id))
                .now_or_never();
            assert_eq!(published, "local-session");
            assert!(thread.is_none());
            assert_eq!(matches!(result, Some(Some(Done))), done);
        }
    }
}
