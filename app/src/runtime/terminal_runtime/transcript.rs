//! Connection history is per transport attempt. Manual and automatic file
//! recordings have separate lifetimes and keep their own export format.
use netcatty_domain::session_log::{LogEchoFilter, ReplayLog};
use netcatty_terminal::ConnectionLogBuffer;

pub(super) struct Transcript {
    pub echo: LogEchoFilter,
    replay: ReplayLog,
    output: ConnectionLogBuffer,
    pub exit_notice: Option<String>,
}

impl Default for Transcript {
    fn default() -> Self {
        Self {
            echo: LogEchoFilter::default(),
            replay: ReplayLog::new(false, 100_000),
            exit_notice: None,
            output: ConnectionLogBuffer::new(1_000_000, 64 * 1024),
        }
    }
}

impl Transcript {
    pub fn append(&mut self, text: &str) {
        let readable = self.echo.append(text);
        self.output.append(&self.replay.append(&readable));
    }

    pub fn finish(mut self) -> String {
        self.output.append(&self.replay.append(&self.echo.finish()));
        self.output.append(&self.replay.finish());
        // Local status is not peer output. A peer may exit in alternate screen
        // or halfway through an OSC. Neither should consume the exit notice.
        if let Some(notice) = self.exit_notice {
            self.output.append(&notice);
        }
        self.output.to_string()
    }
}

#[test]
fn connection_history_masks_commands_before_replay_and_retains_a_million_utf16_units() {
    let mut log = Transcript::default();
    log.echo.register_command("internal invocation".into(), "visible".into());
    log.append("prefix internal inv");
    log.append("ocation\r\n\x1b[?1049hsecret");
    log.append("\x1b[?1049lready");
    assert_eq!(log.finish(), "prefix visible\r\nready");

    let mut log = Transcript::default();
    log.append(&"汉".repeat(1_000_000));
    log.append("\x1b]52;c;");
    log.append(&"hidden".repeat(200_000));
    log.append("\x07😀");
    let result = log.finish();
    assert_eq!(result.encode_utf16().count(), 1_000_000);
    assert!(result.starts_with('汉') && result.ends_with("汉😀"));
    assert!(!result.contains("hidden"));
}

#[test]
fn exit_status_follows_the_last_frame_even_on_an_unterminated_control() {
    for data in ["\x1b[?1049hprivate", "\x1b]52;c;private", "\x1b[2J"] {
        let mut log = Transcript::default();
        log.append("shell\r\n");
        log.append(data);
        log.exit_notice = Some("\r\n[session closed (code 23)]\r\n".into());
        assert_eq!(log.finish(), "shell\r\n\r\n[session closed (code 23)]\r\n");
    }
}
