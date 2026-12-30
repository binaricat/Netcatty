//! Credential-bearing launch intents travel only over the Windows pipe, never the file inbox.
use netcatty_domain::launch_args::LaunchIntent;
use std::io::{self, Read, Write};

#[cfg(windows)]
#[path = "launch_intents/windows.rs"]
mod windows;
#[cfg(windows)]
pub(super) use windows::{forward, Server};

const MAX_BYTES: usize = 1024 * 1024;

fn invalid_frame() -> io::Error {
    // Do not include serde errors: they can contain credential-bearing input.
    io::Error::new(io::ErrorKind::InvalidData, "Invalid launch intent frame")
}

fn write_frame(mut pipe: impl Write, intents: &[LaunchIntent]) -> io::Result<()> {
    // Keep LaunchIntent itself non-serializable. This wire representation is only
    // used by the in-memory transport, never by Explorer's persistent queue.
    let wire: Vec<_> = intents
        .iter()
        .map(|intent| (&intent.raw_url, &intent.tab_name, intent.via_command_line))
        .collect();
    let bytes = serde_json::to_vec(&wire).map_err(|_| invalid_frame())?;
    if bytes.len() > MAX_BYTES {
        return Err(invalid_frame());
    }
    pipe.write_all(&(bytes.len() as u32).to_le_bytes())?;
    pipe.write_all(&bytes)
}

fn read_frame(mut pipe: impl Read) -> io::Result<Vec<LaunchIntent>> {
    let mut header = [0; 4];
    pipe.read_exact(&mut header)?;
    let length = u32::from_le_bytes(header) as usize;
    if length == 0 || length > MAX_BYTES {
        return Err(invalid_frame());
    }
    let mut bytes = vec![0; length];
    pipe.read_exact(&mut bytes)?;
    let wire: Vec<(String, Option<String>, bool)> =
        serde_json::from_slice(&bytes).map_err(|_| invalid_frame())?;
    Ok(wire
        .into_iter()
        .map(|(raw_url, tab_name, via_command_line)| LaunchIntent {
            raw_url,
            tab_name,
            via_command_line,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use netcatty_domain::launch_args::collect_launch_intents;

    struct Fragmented<R>(R);
    impl<R: Read> Read for Fragmented<R> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let length = buffer.len().min(3);
            self.0.read(&mut buffer[..length])
        }
    }

    #[test]
    fn round_trip_links_and_cli_preserves_every_field() {
        for args in [
            vec![
                "app",
                "ssh://user:fixture@example.com",
                "telnet://example.com",
                "jms://fixture",
            ],
            vec![
                "app",
                "-ssh",
                "user@example.com",
                "-pw",
                "fixture",
                "-newtab",
                "PuTTY tab",
            ],
            vec![
                "app",
                "/SSH2",
                "example.com",
                "/L",
                "user",
                "/PASSWORD",
                "fixture",
                "/N",
                "CRT tab",
            ],
        ] {
            let intents =
                collect_launch_intents(&args.into_iter().map(str::to_owned).collect::<Vec<_>>());
            assert!(!intents.is_empty());
            let mut frame = vec![];
            write_frame(&mut frame, &intents).unwrap();
            // read_exact must support fragmented pipe reads too.
            let mut input = frame.as_slice();
            let decoded = read_frame(Fragmented(&mut input)).unwrap();
            assert_eq!(decoded.len(), intents.len());
            for (actual, expected) in decoded.iter().zip(&intents) {
                assert_eq!(actual.raw_url, expected.raw_url);
                assert_eq!(actual.tab_name, expected.tab_name);
                assert_eq!(actual.via_command_line, expected.via_command_line);
            }
            assert!(input.is_empty());
        }
    }

    #[test]
    fn framing_rejects_oversized_truncated_and_malformed_messages() {
        for bytes in [
            vec![],
            vec![1],
            0u32.to_le_bytes().to_vec(),
            ((MAX_BYTES + 1) as u32).to_le_bytes().to_vec(),
            [4u32.to_le_bytes().as_slice(), b"[]"].concat(),
            [1u32.to_le_bytes().as_slice(), b"!"].concat(),
            [7u32.to_le_bytes().as_slice(), b"[[1,2]]"].concat(),
        ] {
            assert!(read_frame(bytes.as_slice()).is_err());
        }
        let intent = LaunchIntent {
            raw_url: "x".repeat(MAX_BYTES),
            tab_name: None,
            via_command_line: false,
        };
        let mut output = vec![];
        assert!(write_frame(&mut output, &[intent]).is_err());
        assert!(output.is_empty());
    }

    #[test]
    fn frames_are_bounded_and_do_not_consume_the_next_frame() {
        let mut bytes = vec![];
        write_frame(&mut bytes, &[]).unwrap();
        write_frame(&mut bytes, &[]).unwrap();
        let mut input = bytes.as_slice();
        assert!(read_frame(&mut input).unwrap().is_empty());
        assert!(read_frame(&mut input).unwrap().is_empty());
        assert!(input.is_empty());
    }

    #[test]
    fn combined_explorer_and_launch_args_keep_intents_out_of_the_file_inbox() {
        let root = tempfile::tempdir().unwrap();
        let args = [
            "app",
            "--open-terminal-shell",
            "pwsh",
            "ssh://user:fixture@example.com",
        ]
        .map(str::to_owned);
        let requests = super::super::requests::parse(&args[1..], root.path());
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].shell.as_deref(), Some("pwsh"));
        let owner = super::super::inbox::Inbox::start(root.path(), vec![])
            .unwrap()
            .unwrap();
        assert!(super::super::inbox::Inbox::start(root.path(), requests)
            .unwrap()
            .is_none());
        let disk = std::fs::read_to_string(root.path().join("terminal-requests.json")).unwrap();
        assert!(!disk.contains("ssh://"));
        assert!(!disk.contains("fixture"));
        let mut frame = vec![];
        write_frame(&mut frame, &collect_launch_intents(&args)).unwrap();
        let intents = read_frame(frame.as_slice()).unwrap();
        assert_eq!(intents.len(), 1);
        assert_eq!(intents[0].raw_url, args[3]);
        assert_eq!(owner.take().unwrap().len(), 1);
    }
}
