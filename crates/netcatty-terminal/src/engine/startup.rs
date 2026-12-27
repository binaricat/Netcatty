//! Host startup input is bound to one attached terminal and its actual paste mode.
use super::*;

fn nonempty_lines(command: &str) -> Vec<&str> {
    command
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .filter(|line| !line.trim().is_empty())
        .collect()
}

impl TerminalSessionEntity {
    pub(super) fn schedule_startup(
        &mut self,
        command: String,
        session_override: bool,
        delay_ms: u32,
        cx: &mut Context<Self>,
    ) {
        let lines = nonempty_lines(&command);
        if lines.is_empty() {
            return;
        }
        let line_delay = self.startup_line_delay && !session_override;
        let chunks: Vec<String> = if line_delay {
            lines.into_iter().map(str::to_owned).collect()
        } else {
            vec![command]
        };
        let attempt = self.connection_attempt;
        let delay = Duration::from_millis(u64::from(delay_ms.min(10_000)));
        self.startup_task = Some(cx.spawn(async move |this, cx| {
            for chunk in chunks {
                cx.background_executor().timer(delay).await;
                let Ok(Some(written)) = this.update(cx, |s, _| {
                    if s.connection_attempt != attempt || s.status != SessionStatus::Connected {
                        return None;
                    }
                    let payload = if line_delay {
                        Bytes::from(format!("{chunk}\r"))
                    } else {
                        compose_payload(
                            &chunk,
                            s.engine.mode().contains(TermMode::BRACKETED_PASTE)
                                && !s.config.disable_bracketed_paste,
                        )
                    };
                    s.engine.note_prompt_submission(&chunk);
                    Some(s.sink.write_startup(payload))
                }) else {
                    return;
                };
                if written.recv().await != Ok(true) {
                    return;
                }
                let _ = this.update(cx, |s, _| {
                    if s.connection_attempt == attempt {
                        for line in nonempty_lines(&chunk) {
                            s.publish_history_command(line);
                        }
                    }
                });
            }
        }));
    }
}
