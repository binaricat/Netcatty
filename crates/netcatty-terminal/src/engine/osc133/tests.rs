use crate::engine::TerminalEngine;
const A: &str = "\x1b]133;A\x07";
const B: &str = "\x1b]133;B\x07";
const END: &str = "\x1b]133;C\x07\x1b]133;D;0\x1b\\";
const PAINT: &str = "\x1b[K\x1b[40C\x1b[32m项目 ✓\x1b[0m\x1b[46D\x1b[?2004h";
fn feed(t: &TerminalEngine, s: &str, size: usize) {
    for chunk in s.as_bytes().chunks(size) {
        t.feed_bytes(chunk);
    }
}
#[test]
fn osc133_zle_requires_exact_right_prompt_round_trip() {
    let prompt = format!("{A}workspace\r\nbranch\r\ncustom λ {B}");
    for size in [1, 8192] {
        let t = TerminalEngine::new(100, 8, 10);
        feed(&t, &format!("{prompt}{PAINT}"), size);
        assert!(
            t.idle_prompt_visible(),
            "{size} {:?}",
            t.shell_prompt_readiness(true, 0)
        );
        assert!(!t.is_idle_ready_for_command_injection(true, 1));
        assert!(!t.is_idle_ready_for_command_injection(false, 0));
        feed(&t, "x\x08", size);
        assert!(!t.idle_prompt_visible());
        feed(&t, &format!("\r{prompt}{PAINT}"), size);
        assert!(!t.idle_prompt_visible());
        feed(&t, &format!("{END}{prompt}{PAINT}"), size);
        assert!(t.idle_prompt_visible());
    }
}
#[test]
fn osc133_rejects_ambiguous_edits_busy_and_partial_paints() {
    for suffix in [
        " ".to_owned(),
        "x\x08 \x08".into(),
        PAINT.replace("46D", "45D"),
        PAINT[..PAINT.len() - 1].into(),
        format!("{PAINT} "),
        format!("{PAINT}\r\nPassword: "),
        format!("{PAINT}{END}"),
        "\x1b[K\x1b[40CPassword: \x1b[50D\x1b[?2004h".into(),
        format!("{PAINT}{A}dquote> {B}pending"),
        "\x1b]133;A;k=s\x07review@local:~$ \x1b]133;B\x07".into(),
    ] {
        let t = TerminalEngine::new(100, 8, 12);
        feed(&t, &format!("{A}review@local:~$ {B}{suffix}"), 1);
        assert!(!t.idle_prompt_visible(), "{suffix:?}");
    }
}
#[test]
fn osc133_uses_complete_boundaries_and_survives_tail_eviction() {
    let t = TerminalEngine::new(100, 8, 10);
    feed(&t, "\x1b]133;A;cl=m\x1b\\custom λ \x1b]133;B\x1b", 1);
    assert!(!t.idle_prompt_visible());
    t.feed_bytes(b"\\");
    assert!(t.idle_prompt_visible());
    feed(
        &t,
        &format!("{END}{}\r\nreview@local:~$ ", "x".repeat(4200)),
        8192,
    );
    assert!(!t.idle_prompt_visible());
    feed(&t, &format!("\r\n{A}custom λ {B}"), 1);
    assert!(t.idle_prompt_visible());
    t.prepare_reconnect();
    t.feed_bytes(b"review@local:~$ ");
    assert!(t.idle_prompt_visible());
}

// Electron #4944 had a bounded rolling-tail offset for A-only prompts.
// Native readiness follows the live cursor/grid instead, so crossing 4 KiB
// must not strand a recognized post-A prompt (nor relax the safety checks).
#[test]
fn osc133_a_only_survives_long_output_and_retains_guards() {
    for size in [1, 8192] {
        let t = TerminalEngine::new(100, 8, 10);
        feed(
            &t,
            &format!("{A}{}\r\nreview@local:~$ ", "x".repeat(4200)),
            size,
        );
        assert!(
            t.idle_prompt_visible(),
            "{size} {:?}",
            t.shell_prompt_readiness(true, 0)
        );
        assert!(!t.is_idle_ready_for_command_injection(true, 1));
        feed(
            &t,
            &format!("{}\r\nroot@local:~# ", "x".repeat(4200)),
            size,
        );
        assert!(t.idle_prompt_visible());
        feed(&t, "pending", size);
        assert!(!t.idle_prompt_visible());

        for tail in ["custom prompt ", "Password: "] {
            let t = TerminalEngine::new(100, 8, 10);
            feed(&t, &format!("{A}{}\r\n{tail}", "x".repeat(4200)), size);
            assert!(!t.idle_prompt_visible(), "{tail:?}");
        }
        let t = TerminalEngine::new(100, 8, 10);
        feed(
            &t,
            &format!("{A}\x1b[?1049h{}\r\nreview@local:~$ ", "x".repeat(4200)),
            size,
        );
        assert!(!t.idle_prompt_visible());
    }
}

// A nested interactive shell can emit C/D just before exiting to an
// unmarked outer prompt. The grid alone cannot prove a foreground handoff:
// the same bytes can be printed by a busy process. It must never reset an
// active OSC gate merely because the visible text resembles an outer prompt.
#[test]
fn osc133_unmarked_outer_prompt_cannot_clear_busy_without_foreground_evidence() {
    let t = TerminalEngine::new(100, 24, 20);
    for size in [1, 8192] {
        t.prepare_reconnect();
        feed(&t, "\r\naudit@local:~$ ", size);
        assert!(t.idle_prompt_visible());
        feed(&t, &format!("\r\n{A}nested@local:~$ {B}"), size);
        assert!(t.idle_prompt_visible());
        feed(&t, &format!("exit\r\n{END}exit\r\naudit@local:~$ "), size);
        assert!(!t.idle_prompt_visible());
        assert!(!t.is_idle_ready_for_command_injection(true, 0));
        feed(&t, &format!("\r\n{A}audit@local:~$ "), size);
        assert!(t.idle_prompt_visible());
    }
}

#[test]
fn osc133_explicit_erase_recovers_only_the_original_empty_line() {
    for size in [1, 8192] {
        let t = TerminalEngine::new(100, 8, 12);
        feed(&t, &format!("{A}custom λ "), size);
        assert!(!t.idle_prompt_visible());
        feed(&t, B, size);
        assert!(t.idle_prompt_visible());
        feed(&t, "partial", size);
        assert!(!t.idle_prompt_visible());
        feed(&t, "\r\x1b[2Kcustom λ ", size);
        assert!(t.idle_prompt_visible());
        feed(&t, "echo \"\r\n> \r\x1b[2Kcustom λ ", size);
        assert!(!t.idle_prompt_visible());
        feed(&t, &format!("\r\n{A}custom λ {B}"), size);
        assert!(!t.idle_prompt_visible());
        feed(&t, &format!("{END}{A}custom λ {B}"), size);
        assert!(t.idle_prompt_visible());
    }
}

#[test]
fn osc133_preserves_sensitive_alt_screen_and_lifecycle_guards() {
    for suffix in [
        "\x1b[?1049h",
        "\x1b]133;C\x07",
        "\x1b]133;D;0\x1b\\",
        "\x1b]133;A;k=s\x07> \x1b]133;B\x07",
    ] {
        let t = TerminalEngine::new(100, 8, 12);
        feed(&t, &format!("{A}custom prompt {B}{suffix}"), 8192);
        assert!(!t.idle_prompt_visible(), "{suffix:?}");
    }
    let t = TerminalEngine::new(100, 8, 12);
    feed(
        &t,
        &format!(
            "{A}custom prompt {B}{}",
            PAINT.replace("\x1b[?2004h", "\x1b[?1h\x1b=\x1b[?25h")
        ),
        1,
    );
    assert!(t.idle_prompt_visible());
    t.set_explicit_sensitive_input(true);
    assert!(!t.idle_prompt_visible());
}

#[test]
fn osc133_rejects_a_false_st_followed_by_a_real_terminator() {
    for size in [1, 8192] {
        for suffix in ["\x1b[0m\x1b\\", "\x1b[?25h\x1b\\", "\x1b[2K\x1b\\"] {
            let t = TerminalEngine::new(100, 8, 12);
            feed(&t, &format!("{A}custom prompt \x1b]133;B{suffix}"), size);
            assert!(!t.idle_prompt_visible(), "{suffix:?}");
        }
    }
}

#[test]
fn osc133_ambiguous_space_blocks_commands_without_disabling_manual_path_insertion() {
    let t = TerminalEngine::new(100, 8, 12);
    feed(&t, &format!("{A}review@local:~$ {B} "), 1);
    assert!(!t.idle_prompt_visible());
    assert!(t.is_ready_for_insertion(true, 1));
}

// Real ZLE output from a 100-column PTY, including the auto-margin
// marker, prompt redisplay, input echo and the following command cycle.
#[test]
fn osc133_real_zsh_multiline_prompt_reopens_after_command() {
    let new = format!(
        "{}{}{}{}{}{}{}{}",
        "\x1b[1m\x1b[7m%\x1b[27m\x1b[1m\x1b[0m",
        " ".repeat(99),
        "\r \r\x1b]133;D;0\x07\r\x1b[0m\x1b[27m\x1b[24m\x1b[J",
        A,
        "workspace\r\nbranch\r\ncustom λ ",
        B,
        "\x1b[K\x1b[86C\x1b[32mmain\x1b[39m\x1b[90D",
        "\x1b[?2004h"
    );
    let typed = "p\x08pwd";
    let next = format!("\x1b[?2004l\r\r\n\x1b]133;C\x07/fixture\r\n{new}");
    for size in [1, 7, 4096] {
        let t = TerminalEngine::new(100, 24, 20);
        for (bytes, expected) in [(new.as_str(), true), (typed, false), (next.as_str(), true)] {
            feed(&t, bytes, size);
            assert_eq!(t.idle_prompt_visible(), expected, "{size} {bytes:?}");
            assert_eq!(t.is_idle_ready_for_command_injection(true, 0), expected);
        }
    }
}
