//! Output rewriting owned by one recording. Input registration alone emits no log data.
use std::sync::LazyLock;

use regex::Regex;

static SUDO_COMMAND: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\x15?((?:(?i-u:builtin|command)\s+)?(?i-u:sudo))\s+-(?i-u:p)\s+'(?i-u:\[sudo\] password for %p: )((?i-u:__NETCATTY_SUDO_[a-z0-9_]+__))'([^\r\n]*)(?:\r\n|\r|\n|$)").unwrap()
});
static SUDO_MARKER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i-u:__NETCATTY_SUDO_[a-z0-9_]+__)").unwrap());

struct SudoRewrite {
    prepared: String,
    original: String,
    marker: String,
}

#[derive(Default)]
pub struct LogEchoFilter {
    commands: Vec<(String, String)>,
    command_tail: String,
    sudo: Vec<SudoRewrite>,
    sudo_tail: String,
}

fn retained_prefix(data: &str, command: &str) -> usize {
    let min_offset = data.len().saturating_sub(command.len().saturating_sub(1));
    let tail = &data[data.ceil_char_boundary(min_offset)..];
    tail.char_indices()
        .map(|(at, _)| &tail[at..])
        .find(|tail| command.starts_with(tail))
        .map_or(0, str::len)
}

impl LogEchoFilter {
    /// Replace the next matching visible echo. The display text may be empty.
    pub fn register_command(&mut self, sent: String, display: String) {
        if !sent.is_empty() {
            self.commands.push((sent, display));
        }
    }

    /// Record the legacy sudo -p marker when the write is submitted to the transport.
    pub fn register_sudo_input(&mut self, input: &str) {
        let Some(parts) = SUDO_COMMAND.captures(input) else {
            return;
        };
        let (command, marker, args) = (&parts[1], &parts[2], &parts[3]);
        self.sudo.insert(
            0,
            SudoRewrite {
                prepared: format!("{command} -p '[sudo] password for %p: {marker}'{args}"),
                original: format!("{command}{args}"),
                marker: marker.to_owned(),
            },
        );
        self.sudo.truncate(8);
    }

    pub fn append(&mut self, output: &str) -> String {
        if output.is_empty() {
            return String::new();
        }
        let readable = self.rewrite_commands(output, false);
        self.rewrite_sudo(readable, false)
    }

    /// Release any incomplete echo in the original order when this recording stops.
    pub fn finish(mut self) -> String {
        let tail = self.rewrite_commands("", true);
        self.rewrite_sudo(tail, true)
    }

    fn rewrite_commands(&mut self, input: &str, final_chunk: bool) -> String {
        let mut data = std::mem::take(&mut self.command_tail);
        data.push_str(input);
        if self.commands.is_empty() {
            return data;
        }
        let mut rest = data.as_str();
        let mut result = String::new();
        while !rest.is_empty() && !self.commands.is_empty() {
            // Rank partial echoes alongside complete ones. A chunk ending in "private"
            // may still be the start of "private-long", even if both are queued.
            let first = self
                .commands
                .iter()
                .enumerate()
                .filter_map(|(index, (sent, _))| {
                    let at = rest.find(sent).or_else(|| {
                        if final_chunk {
                            return None;
                        }
                        let keep = retained_prefix(rest, sent);
                        (keep > 0).then_some(rest.len() - keep)
                    })?;
                    Some((at, std::cmp::Reverse(sent.len()), index))
                })
                .min();
            let Some((at, _, index)) = first else {
                break;
            };
            result.push_str(&rest[..at]);
            if self.commands[index].0.len() > rest.len() - at {
                self.command_tail.push_str(&rest[at..]);
                return result;
            }
            let (sent, display) = self.commands.remove(index);
            result.push_str(&display);
            rest = &rest[at + sent.len()..];
        }
        result.push_str(rest);
        result
    }

    fn rewrite_sudo(&mut self, data: String, final_chunk: bool) -> String {
        if self.sudo.is_empty() {
            return data;
        }
        self.sudo_tail.push_str(&data);
        let split = match (final_chunk, self.sudo_tail.rfind(['\r', '\n'])) {
            (true, _) => self.sudo_tail.len(),
            (false, Some(last)) => last + 1,
            (false, None) => {
                if self.sudo.iter().any(|r| {
                    r.prepared.starts_with(&self.sudo_tail)
                        || self.sudo_tail.starts_with(&r.prepared)
                        || retained_prefix(&self.sudo_tail, &r.marker) > 0
                }) {
                    return String::new();
                }
                self.sudo_tail.len()
            }
        };
        let mut ready: String = self.sudo_tail.drain(..split).collect();
        for rewrite in &self.sudo {
            ready = ready
                .replace(&rewrite.prepared, &rewrite.original)
                .replace(&rewrite.marker, "");
        }
        if SUDO_MARKER.is_match(&ready) {
            SUDO_MARKER.replace_all(&ready, "").into_owned()
        } else {
            ready
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_unicode_and_masked_commands_stay_local_to_the_recording() {
        let sent = "printf 口令_α";
        for split in sent.char_indices().map(|(i, _)| i).chain([sent.len()]) {
            let mut log = LogEchoFilter::default();
            log.register_command(sent.into(), "printf [hidden]".into());
            let mut actual = log.append(&sent[..split]);
            actual += &log.append(&sent[split..]);
            actual += &log.append(sent);
            actual += &log.finish();
            assert_eq!(actual, format!("printf [hidden]{sent}"));
        }
        let mut other = LogEchoFilter::default();
        assert_eq!(other.append(sent), sent);
    }

    #[test]
    fn overlapping_echoes_do_not_depend_on_chunk_boundaries() {
        for lines in [
            ["private-long", "private"],
            ["private", "private-long"],
            ["a-private-long", "private"],
        ] {
            let echo = format!("$ {}\r\n{}", lines[0], lines[1]);
            for split in 0..=echo.len() {
                let mut log = LogEchoFilter::default();
                log.register_command(lines[0].into(), "first".into());
                log.register_command(lines[1].into(), "second".into());
                let mut out = log.append(&echo[..split]);
                out += &log.append(&echo[split..]);
                out += &log.finish();
                assert_eq!(out, "$ first\r\nsecond", "split at {split}");
            }
        }
        let mut log = LogEchoFilter::default();
        log.register_command("private-long".into(), "first".into());
        log.register_command("private".into(), "second".into());
        assert_eq!(log.append("private"), "");
        assert_eq!(log.finish(), "second");
    }

    #[test]
    fn empty_display_queued_once_and_unfinished_echo_is_released_on_stop() {
        let mut log = LogEchoFilter::default();
        for display in ["", "next"] {
            log.register_command("ABC".into(), display.into());
        }
        assert_eq!(log.append("AB"), "");
        assert_eq!(log.append("C ABC!"), " next!");
        log.register_command("stop".into(), "".into());
        assert_eq!(log.append("st"), "");
        assert_eq!(log.finish(), "st");
    }

    #[test]
    fn legacy_sudo_command_and_later_history_keep_original_spelling() {
        let marker = "__NETCATTY_SUDO_123__";
        let prepared = format!("command sudo -p '[sudo] password for %p: {marker}' whoami");
        for split in 0..=prepared.len() {
            let mut log = LogEchoFilter::default();
            log.register_sudo_input(&format!("\x15{prepared}\r"));
            let mut out = log.append(&prepared[..split]);
            out += &log.append(&prepared[split..]);
            out += &log.append("\r\n[sudo] password for test: __NETCATTY_");
            out += &log.append("SUDO_123__\r\n");
            out += &log.append(&format!("42 {prepared}\r\n"));
            out += &log.finish();
            assert_eq!(
                out,
                "command sudo whoami\r\n[sudo] password for test: \r\n42 command sudo whoami\r\n"
            );
        }
    }
}
