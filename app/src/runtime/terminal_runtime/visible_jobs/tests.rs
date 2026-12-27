use super::*;

#[test]
fn replay_masks_legacy_poll_fragments_only_in_their_own_job() {
    let mut replay = PollReplay::default();
    let mut poll = |job: &str, offset: u64, next: u64, output: &str| {
        let args = json!({"jobId":job,"offset":offset});
        let body = json!({"jobId":job,"output":output,"outputBaseOffset":0,
            "outputTruncated":false,"nextOffset":next}).to_string();
        replay.redact(&args, &body).map(|s| serde_json::from_str::<Value>(&s).unwrap()["output"].clone())
    };
    assert!(poll("a", 10, 17, "middle\n").is_none());
    assert!(poll("a", 0, 9, "--pwd '🍋\n").is_none());
    assert_eq!(poll("a", 0, 10, "--pwd '🍋\n").unwrap(), "[REDACTED]\n");
    assert_eq!(poll("b", 0, 15, "pwd --pwd-help\n").unwrap(), "pwd --pwd-help\n");
    assert!(poll("a", 17, 28, "last'\nnext\n").is_none());
    assert_eq!(poll("a", 10, 17, "middle\n").unwrap(), "[REDACTED]\n");
    assert_eq!(poll("a", 17, 28, "last'\nnext\n").unwrap(), "[REDACTED]\nnext\n");
}

#[test]
fn card_ranges_follow_the_live_utf16_window_only() {
    let mut out = Output::with_card();
    out.feed(b"TOKEN=\"first\r\n");
    let split = out.end();
    out.feed("second🍋\nthird\"\n".as_bytes());
    assert_eq!(out.card_text(0, split).unwrap(), "TOKEN=\"first\n");
    assert_eq!(out.card_text(split, out.end()).unwrap(), "second🍋\nthird\"\n");
    assert_eq!(out.read(split), "[REDACTED]\n[REDACTED]\n");
    out.feed(&vec![b'a'; 262145]);
    out.feed(b"\n");
    assert!(out.card_text(0, split).is_none());
    let end = out.end();
    assert_eq!(out.card_text(end - 3, end).unwrap(), "aa\n");
    out.withhold();
    assert!(out.card_text(end - 3, end).is_none());
}

#[test]
fn snapshots_are_independent_of_utf8_and_secret_fragmentation() {
    let secret = format!("sk-{}", "abcdef".repeat(6));
    let line = format!("READY🌱\r\n\x1b[32m{secret}\x1b[0m\r\nDONE");
    for size in 1..=line.len() {
        let mut out = Output::default();
        for packet in line.as_bytes().chunks(size) {
            out.feed(packet);
            let shown = out.read(0);
            assert!(!shown.contains("sk-"));
            assert!(!shown.contains("abcdef"));
        }
        out.finish();
        assert_eq!(out.read(0), "READY🌱\n[REDACTED]\nDONE");
        assert_eq!(out.end(), 8 + secret.len() as u64 + 5);
        assert_eq!(out.read(8), "[REDACTED]\nDONE");
        assert_eq!(out.read(out.end() - 4), "DONE");
        for offset in 0..out.end() {
            assert!(!out.read(offset).contains("abcdef"));
        }
        assert!(out.read(u64::MAX).is_empty());
    }
}

#[test]
fn quoted_assignments_stay_masked_across_lines_and_poll_offsets() {
    for value in [
        "TOKEN=\"fixtureOne\nfixtureTwo\nfixtureThree\"\n",
        "TOKEN=\"fixtureOne🍊\n\nfixtureTwo\nfixtureThree\"\n",
        "TOKEN=\"fixtureOne\nfixtureTwo\\\"\nfixtureThree\"\n",
        "'password': 'fixtureOne\r\nfixtureTwo\r\nfixtureThree'\r\n",
        "TOKEN=\n\"fixtureOne\\\"\nfixtureTwo\nfixtureThree\"\n",
        "--api-key 'fixtureOne\nfixtureTwo\nfixtureThree'\n",
        "--pwd 'fixtureOne fixtureTwo'\n",
        "--pwd 'fixtureOne🍊\nfixtureTwo\nfixtureThree'\n",
    ] {
        let mut out = Output::with_card();
        for byte in value.bytes() {
            out.feed(&[byte]);
            assert!(!out.read(0).contains("fixture"));
        }
        let normalized = value.replace("\r\n", "\n");
        let end = normalized.encode_utf16().count() as u64;
        assert_eq!(out.end(), end);
        assert_eq!(out.card_text(0, end).unwrap(), normalized);
        out.feed(b"DONE\n");
        assert_eq!(out.read(end), "DONE\n");
        for offset in 0..end {
            assert!(!out.read(offset).contains("fixture"));
        }
    }
    let mut interrupted = Output::default();
    interrupted.feed(b"TOKEN=\"fixtureOne\nfixtureTwo\nfixtureThree");
    interrupted.finish();
    assert_eq!(interrupted.read(0), "[REDACTED]\n[REDACTED]\n[REDACTED]");
}

#[test]
fn truncated_output_uses_absolute_offsets_and_skips_private_blocks() {
    let mut out = Output::default();
    out.feed("0123456789\n".repeat(25000).as_bytes());
    out.feed(b"RETAINED\n");
    assert_eq!(out.end(), 275009);
    assert_eq!(out.base(), 12865);
    assert_eq!(out.read(0).len(), 262144);
    assert_eq!(out.read(275000), "RETAINED\n");
    out.feed(b"-----BEGIN PRIVATE KEY-----\r\nsensitive\n");
    assert!(!out.read(275009).contains("sensitive"));
    out.feed(b"-----END PRIVATE KEY-----\n10%\r20%\n");
    assert!(out.read(275009).ends_with("20%\n"));
    out.withhold();
    out.feed(b"user input\n");
    assert_eq!(out.end(), 0);
    assert!(out.read(0).is_empty());
}

#[test]
fn partial_tokens_and_incomplete_assignments_do_not_survive_interrupts_or_newlines() {
    let mut out = Output::default();
    out.feed(b"sk-abcdef");
    assert_eq!(out.read(0), "");
    out.feed(b"^C\r\nTOKEN=\r\n");
    out.feed(b"synthetic-value\n");
    assert!(!out.read(0).contains("abcdef"));
    assert!(!out.read(0).contains("synthetic-value"));
    let mut out = Output::default();
    out.feed(b"Bearer ");
    out.feed(b"example-no-leak\n");
    assert!(!out.read(0).contains("example-no-leak"));
}
