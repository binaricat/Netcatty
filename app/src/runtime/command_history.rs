//! Parsing and filtering of user-visible shell history. Remote rows stay in memory.
use crate::chrome::side_panel::state::HistoryEntry;
use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;

static MANAGED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^(?:sh\s+-c\s+.*printf .*\\033\[H\\033\[2J\\033\[3J.*(?:_nc_(?:docker|rt)_err=.*\b(?:docker|podman|nerdctl)\s+inspect\b|exec\s+kubectl\b)|printf '\\033\[H\\033\[2J\\033\[3J';\s*(?:_nc_(?:docker|rt)_err=.*\b(?:docker|podman|nerdctl)\s+inspect\b|exec\s+(?:(?:docker|podman|nerdctl)\s+(?:exec|logs)\b|tmux\s+attach\b)))|^(?:docker|podman|nerdctl) inspect [a-zA-Z0-9]+ (?:>\$null; if \(\$LASTEXITCODE -eq 0\) \{|>nul && )"#).unwrap()
});
pub fn recordable(text: &str) -> bool {
    history_command(text).is_some()
}

// Electron applies String.trim before checking managed launch prefixes and
// deduplicating commands. Rust's trim leaves a BOM and removes NEL instead.
pub(crate) fn history_command(text: &str) -> Option<&str> {
    let text = text.trim_matches(|c: char| c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}'));
    (!text.is_empty()
        && !text.contains("__NCMCP_")
        && !text.contains("__NC_POPUP__")
        && !MANAGED.is_match(text))
        .then_some(text)
}

pub const HISTFILE_SCRIPT: &str = r#"sh -c 's=$(getent passwd "$(id -un)" 2>/dev/null | cut -d: -f7); s=${s:-$SHELL}
fishfile="${XDG_DATA_HOME:-$HOME/.local/share}/fish/fish_history"; [ -f "$fishfile" ] || fishfile="$HOME/.config/fish/fish_history"
bash_history() { echo __NC_BASH__; tail -n 1000 "$1" 2>/dev/null || :; }
zsh_history() { echo __NC_ZSH__; tail -n 1000 "$1" 2>/dev/null || :; }
fish_history() { echo __NC_FISH__; tail -n 3000 "$fishfile" 2>/dev/null || :; }
case "$s" in *bash) bash_history "${HISTFILE:-$HOME/.bash_history}";; *zsh) zsh_history "${HISTFILE:-$HOME/.zsh_history}";; *fish) fish_history;; *)
    # A history file may end without a newline. Keep each marker on its own line.
    bash_history "$HOME/.bash_history"; echo
    zsh_history "$HOME/.zsh_history"; echo
    fish_history;; esac'"#;

fn seconds(value: &str) -> Option<i64> {
    if !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse::<i64>().ok()?.checked_mul(1000)
}
pub fn read_local_seed(home: &std::path::Path) -> Vec<String> {
    use std::io::{Read, Seek, SeekFrom};
    fn read(home: &std::path::Path, relative: &str) -> Option<String> {
        const LIMIT: u64 = 512 * 1024;
        let mut file = std::fs::File::open(home.join(relative)).ok()?;
        let meta = file.metadata().ok()?;
        if !meta.is_file() {
            return None;
        }
        // localFsBridge.readLocalFile returns a bounded tail, not the oldest bytes.
        file.seek(SeekFrom::Start(meta.len().saturating_sub(LIMIT)))
            .ok()?;
        let mut bytes = Vec::new();
        file.take(LIMIT).read_to_end(&mut bytes).ok()?;
        let mut tail = bytes.as_slice();
        if bytes.len() == LIMIT as usize {
            if let Some(end) = bytes.iter().position(|&b| b == b'\n') {
                tail = &bytes[end + 1..];
            }
        }
        let text = String::from_utf8_lossy(tail);
        let text = text.trim_start_matches('\u{feff}');
        (!text.is_empty()).then(|| text.to_owned())
    }
    let bash = read(home, ".bash_history").unwrap_or_default();
    let zsh = read(home, ".zsh_history").unwrap_or_default();
    let fish = read(home, ".local/share/fish/fish_history")
        .or_else(|| read(home, ".config/fish/fish_history"))
        .unwrap_or_default();
    // Keep the files separate. A command named like a remote section marker is data.
    merge_sections(
        [
            bash.lines().collect(),
            zsh.lines().collect(),
            fish.lines().collect(),
        ],
        true,
    )
    .into_iter()
    .take(500)
    .map(|r| r.command)
    .collect()
}

pub fn parse_remote(text: &str) -> Vec<HistoryEntry> {
    let mut sections = [Vec::new(), Vec::new(), Vec::new()];
    let mut section = None;
    for line in text.lines() {
        match line {
            "__NC_BASH__" => section = Some(0),
            "__NC_ZSH__" => section = Some(1),
            "__NC_FISH__" => section = Some(2),
            _ => {
                if let Some(index) = section {
                    sections[index].push(line)
                }
            }
        }
    }
    merge_sections(sections, false)
}

fn merge_sections(sections: [Vec<&str>; 3], local_seed: bool) -> Vec<HistoryEntry> {
    let mut records: Vec<(Option<i64>, String)> = Vec::new();
    let mut bash_time = None;
    let mut chunk = Vec::new();
    for line in &sections[0] {
        if let Some(ts) = line
            .strip_prefix('#')
            .filter(|v| v.len() >= 9)
            .and_then(seconds)
        {
            if !chunk.is_empty() {
                records.push((bash_time, chunk.join("\n")));
                chunk.clear();
            }
            bash_time = Some(ts);
        } else if bash_time.is_some() {
            chunk.push(*line)
        } else {
            records.push((None, (*line).into()))
        }
    }
    if !chunk.is_empty() {
        records.push((bash_time, chunk.join("\n")));
    }
    let bash_len = records.len();
    let mut zsh = String::new();
    for (index, line) in sections[1].iter().enumerate() {
        if line.bytes().rev().take_while(|b| *b == b'\\').count() % 2 == 1 {
            zsh.push_str(&line[..line.len() - 1]);
            if index + 1 < sections[1].len() {
                zsh.push('\n');
                continue;
            }
        } else {
            zsh.push_str(line);
        }
        let record = std::mem::take(&mut zsh);
        if let Some((ts, cmd)) = record
            .strip_prefix(": ")
            .and_then(|s| s.split_once(';'))
            .and_then(|(s, c)| {
                let (ts, duration) = s.split_once(':')?;
                if duration.is_empty() || !duration.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                Some((seconds(ts)?, c))
            })
        {
            records.push((Some(ts), cmd.into()))
        } else {
            records.push((None, record))
        }
    }
    // Ties prefer the later source. Local imports use zsh, bash, fish, while
    // useRemoteHistoryState merges bash, zsh, fish.
    if local_seed {
        records.rotate_left(bash_len);
    }
    let mut current = None;
    for line in &sections[2] {
        if let Some(cmd) = line.strip_prefix("- cmd:") {
            if let Some(record) = current.take() {
                records.push(record);
            }
            let mut chars = cmd.strip_prefix(' ').unwrap_or(cmd).chars().peekable();
            let mut out = String::new();
            while let Some(c) = chars.next() {
                if c == '\\' && matches!(chars.peek(), Some('n' | '\\')) {
                    out.push(if chars.next() == Some('n') {
                        '\n'
                    } else {
                        '\\'
                    });
                } else {
                    out.push(c);
                }
            }
            current = Some((None, out));
        } else if let Some(ts) = line
            .strip_prefix(char::is_whitespace)
            .and_then(|metadata| metadata.trim_start().strip_prefix("when:"))
            .and_then(|value| {
                let value = value.trim_start();
                let digits = value.bytes().take_while(u8::is_ascii_digit).count();
                seconds(&value[..digits])
            })
        {
            if let Some((t, _)) = current.as_mut() {
                *t = Some(ts);
            }
        }
    }
    if let Some(record) = current {
        records.push(record);
    }
    records.reverse();
    records.sort_by_key(|r| std::cmp::Reverse(r.0.unwrap_or(0)));
    let mut seen = HashSet::new();
    records
        .into_iter()
        .filter_map(|(timestamp, cmd)| {
            let command = history_command(&cmd)?.to_owned();
            seen.insert(command.clone()).then(|| HistoryEntry {
                id: uuid::Uuid::new_v4().to_string(),
                command,
                timestamp,
                host_label: String::new(),
            })
        })
        .take(1000)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_normalizes_commands_before_managed_filter_and_deduplication() {
        assert!(!recordable("\u{feff}docker inspect abc >nul && echo hello"));
        assert!(!recordable("\u{feff}  "));
        let rows = parse_remote(concat!(
            "__NC_BASH__\n\u{feff}echo x\u{85}\n",
            "__NC_ZSH__\n: 1700000000:0;\u{feff}echo x\u{85}\n",
            "__NC_FISH__\n- cmd: echo x\u{85}\n  when: 1700000010\n",
            "- cmd: \u{feff}docker inspect abc >nul && echo hello\n",
            "- cmd: echo x\n",
        ));
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].command, "echo x\u{85}");
        assert_eq!(rows[0].timestamp, Some(1_700_000_010_000));
        assert_eq!(rows[1].command, "echo x");
    }

    #[test]
    fn local_seed_tails_large_files_and_discards_an_incomplete_first_row() {
        let dir = tempfile::tempdir().unwrap();
        for prefix in ["", "old history\n"] {
            let complete = "\n: 1700000001:0;echo complete\n";
            let partial = "x".repeat(512 * 1024 - complete.len());
            std::fs::write(
                dir.path().join(".zsh_history"),
                format!("{prefix}{partial}{complete}"),
            )
            .unwrap();
            let commands = read_local_seed(dir.path());
            assert_eq!(commands.len(), 1);
            assert_eq!(commands[0], "echo complete");
        }
    }

    #[test]
    fn local_seed_merges_without_treating_local_commands_as_remote_markers() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(".zsh_history"), "zsh\n__NC_FISH__\n").unwrap();
        std::fs::write(dir.path().join(".bash_history"), "bash\n").unwrap();
        assert_eq!(read_local_seed(dir.path()), ["bash", "__NC_FISH__", "zsh"]);
        let rows = parse_remote("__NC_BASH__\nbash\n__NC_ZSH__\nzsh\n: 1700000002:0;continued\\");
        assert_eq!(
            rows.iter().map(|e| e.command.as_str()).collect::<Vec<_>>(),
            ["continued", "zsh", "bash"]
        );
        assert_eq!(rows[0].timestamp, Some(1700000002000));
    }

    #[cfg(unix)]
    #[test]
    fn remote_history_unknown_shell_separates_files_without_final_newlines() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        // Simulate a server without getent, even on Linux.
        std::os::unix::fs::symlink("/usr/bin/false", home.join("getent")).unwrap();
        std::fs::write(home.join(".bash_history"), "#1700000000\necho bash").unwrap();
        std::fs::write(home.join(".zsh_history"), ": 1700000100:0;echo zsh").unwrap();
        std::fs::create_dir_all(home.join(".local/share/fish")).unwrap();
        std::fs::write(
            home.join(".local/share/fish/fish_history"),
            "- cmd: echo fish\n  when: 1700000200",
        )
        .unwrap();
        let output = std::process::Command::new("/bin/sh")
            .args(["-c", HISTFILE_SCRIPT])
            .env_clear()
            .env("HOME", home)
            .env("PATH", format!("{}:/bin:/usr/bin", home.display()))
            .env("SHELL", "/bin/sh")
            .output()
            .unwrap();
        assert!(output.status.success());
        let rows = parse_remote(std::str::from_utf8(&output.stdout).unwrap());
        assert_eq!(
            rows.iter().map(|row| row.command.as_str()).collect::<Vec<_>>(),
            ["echo fish", "echo zsh", "echo bash"]
        );
    }

    #[test]
    fn remote_history_recognizes_only_shell_specific_timestamp_markers() {
        let rows = parse_remote(
            "__NC_BASH__\n#-123456789\nfoo\n__NC_ZSH__\n: -123:1;foo\n: 123:+1;bar\n\
             __NC_FISH__\n- cmd: a\nwhen: 42\n- cmd: b\n  when: 123 # imported",
        );
        assert_eq!(
            rows.iter().map(|row| row.command.as_str()).collect::<Vec<_>>(),
            ["b", "a", ": 123:+1;bar", ": -123:1;foo", "foo", "#-123456789"]
        );
        assert_eq!(rows[0].timestamp, Some(123000));
        assert!(rows[1..].iter().all(|row| row.timestamp.is_none()));
    }

    #[test]
    fn parses_remote_history_in_file_order_and_skips_managed_commands() {
        let result=parse_remote("__NC_BASH__\nold\nold\n#1700000000\necho first\ncontinued\n#1700000010\nnewer\n__NCMCP_fake\n__NC_ZSH__\n: 1700000020:0;echo zsh\\\nnext\n__NC_FISH__\n- cmd: echo fish\\ncontinued\n  when: 1700000030\n  paths:\n    - /tmp\n");
        assert_eq!(
            result
                .iter()
                .map(|e| e.command.as_str())
                .collect::<Vec<_>>(),
            [
                "echo fish\ncontinued",
                "echo zsh\nnext",
                "echo first\ncontinued",
                "old"
            ]
        );
        assert_eq!(result[0].timestamp, Some(1700000030000));
        assert!(!recordable("echo __NC_POPUP__"));
    }
}
