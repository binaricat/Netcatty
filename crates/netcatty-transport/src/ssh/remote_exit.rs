use netcatty_domain::session_exit::SessionExit;
use russh::Sig;

#[derive(Default)]
pub(super) struct ShellEnd {
    pub code: Option<i32>,
    pub signal: Option<Sig>,
    pub channel_closed: bool,
    output_tail: Vec<u8>,
}

impl ShellEnd {
    pub fn output(&mut self, bytes: &[u8]) {
        const LIMIT: usize = 512;
        let bytes = &bytes[bytes.len().saturating_sub(LIMIT)..];
        let discard = (self.output_tail.len() + bytes.len()).saturating_sub(LIMIT);
        self.output_tail.drain(..discard);
        self.output_tail.extend_from_slice(bytes);
    }

    fn idle_logout(&self) -> bool {
        let plain =
            crate::script_runner::strip_ansi_codes(&String::from_utf8_lossy(&self.output_tail));
        plain
            .rsplit(['\r', '\n'])
            .find_map(|line| {
                let visible: String = line.chars().filter(|c| !c.is_ascii_control()).collect();
                let line = visible.trim().to_ascii_lowercase();
                (!line.is_empty())
                    .then(|| line.ends_with("auto-logout") || line.ends_with("autologout"))
            })
            .unwrap_or(false)
    }

    pub fn classify(&self, cancelled: bool) -> SessionExit {
        if let Some(signal) = self.signal.as_ref() {
            let name = match signal {
                Sig::Custom(name) => name.clone(),
                other => format!("{other:?}"),
            };
            SessionExit::RemoteSignal(name)
        } else if let Some(code) = self.code {
            if self.idle_logout() {
                SessionExit::IdleLogout(code)
            } else {
                SessionExit::Exited(Some(code))
            }
        } else if cancelled {
            SessionExit::Exited(None)
        } else if self.channel_closed {
            SessionExit::RemoteClosedWithoutStatus
        } else {
            SessionExit::Unexpected
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shell_signal_retains_its_wire_name_after_channel_close() {
        for (signal, expected) in [(Sig::TERM, "TERM"), (Sig::Custom("USR2".into()), "USR2")] {
            let end = ShellEnd {
                code: Some(0),
                signal: Some(signal),
                channel_closed: true,
                ..Default::default()
            };
            assert_eq!(
                end.classify(false),
                SessionExit::RemoteSignal(expected.into())
            );
        }
    }

    #[test]
    fn only_the_final_nonempty_shell_line_can_mark_an_idle_logout() {
        for (text, idle) in [
            ("$ \u{7}timed out waiting for input: auto-logout\r\n", true),
            ("\x1b[31mAUTOLOGOUT\x1b[0m\n", true),
            ("auto-logout\n$ exit\n", false),
            ("$ logout\n", false),
        ] {
            let mut end = ShellEnd {
                code: Some(0),
                ..Default::default()
            };
            for chunk in text.as_bytes().chunks(3) {
                end.output(chunk);
            }
            assert_eq!(
                end.classify(false),
                if idle {
                    SessionExit::IdleLogout(0)
                } else {
                    SessionExit::Exited(Some(0))
                }
            );
        }
    }
}
