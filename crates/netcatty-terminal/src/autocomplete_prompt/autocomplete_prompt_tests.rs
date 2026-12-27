use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    fn single_line(text: &str) -> Vec<PromptBufferLine> {
        vec![PromptBufferLine {
            text: text.to_owned(),
            is_wrapped: false,
        }]
    }

    #[test]
    fn autocomplete_utf16_threshold_and_windows_rewrites() {
        use crate::autocomplete_runtime::AutocompleteInputTracker;

        for (input, visible) in [("猫", false), ("🐱", true)] {
            let mut tracker = AutocompleteInputTracker::default();
            let result = tracker.handle_input(input, true, true, false, 2, 80, |_, _| unreachable!());
            assert_eq!(result.sync_popup_input, Some(visible.then(|| input.to_owned())));
        }
        for (os, prompt, erase) in [
            ("linux", r"PS C:\repo> ", "\x08\x08\x08"),
            ("windows", "> ", "\x08\x08\x08"),
            ("linux", "$ ", "\x15"),
        ] {
            assert_eq!(
                compute_live_preview_write("猫🐱", "dir", os, prompt),
                format!("{erase}dir")
            );
            assert_eq!(compute_live_preview_write("猫🐱", "猫🐱a", os, prompt), "a");
        }
    }

    #[test]
    fn non_prompt_patterns_exclude_repls_pagers_and_editors() {
        for line in [
            "~",
            "-- More --",
            "(END)",
            ":",
            ">>> x = 1",
            "mysql> SELECT 1;",
            "postgres=# \\dt",
            "redis-cli> GET key",
            "MariaDB [(none)]> SHOW DATABASES;",
            "node> 1 + 1",
            "test> db.stats()",
            "127.0.0.1:6379> PING",
            "SQL> SELECT * FROM dual;",
            "cqlsh:ks> SELECT now();",
            "trino:default> SHOW TABLES;",
        ] {
            assert!(is_non_prompt_line(line), "expected non-prompt: {line}");
        }
        assert!(!is_non_prompt_line("user@host:~$ ls -la"));
        assert!(!is_non_prompt_line("PS C:\\Users\\alice> dir"));
    }

    #[test]
    fn windows_standard_root_slash_and_wrapped_prompt_detection() {
        // Windows CMD & PowerShell prompts (04e-096)
        assert_eq!(find_windows_path_prompt_boundary("C:\\Users\\alice> dir"), Some(16));
        assert_eq!(find_windows_path_prompt_boundary("PS C:\\Users\\alice> ls"), Some(19));
        assert_eq!(
            find_windows_path_prompt_boundary("PS Microsoft.PowerShell.Core\\FileSystem::\\\\srv\\share> dir"),
            Some(54)
        );

        // Root / slash prompt disambiguation (#1982, 04e-098)
        let root_p = detect_prompt_from_lines(&single_line("ubuntu@server:/$ ls"), 0, 19, None);
        assert!(root_p.is_at_prompt);
        assert_eq!(root_p.prompt_text, "ubuntu@server:/$ ");
        assert_eq!(root_p.user_input, "ls");

        // CJK wide prompt cell-column slicing (#2813, 04e-099)
        let cjk_line = "C:\\Users\\用户> dir     ";
        let cursor_col = string_cell_width("C:\\Users\\用户> dir");
        let cjk_p = detect_prompt_from_lines(&single_line(cjk_line), 0, cursor_col, None);
        assert!(cjk_p.is_at_prompt);
        assert_eq!(cjk_p.prompt_text, "C:\\Users\\用户> ");
        assert_eq!(cjk_p.user_input, "dir");

        // Wrapped multi-row prompt detection (04e-100)
        let wrapped = vec![
            PromptBufferLine {
                text: "user@host:~/very/long/path$ echo hello ".into(),
                is_wrapped: false,
            },
            PromptBufferLine {
                text: "world   ".into(),
                is_wrapped: true,
            },
        ];
        let wp = detect_prompt_from_lines(&wrapped, 1, 5, None);
        assert!(wp.is_at_prompt);
        assert_eq!(wp.prompt_text, "user@host:~/very/long/path$ ");
        assert_eq!(wp.user_input, "echo hello world");

        // Program input prompts excluded from raw detect_prompt
        let email = detect_prompt_from_lines(&single_line("Email: alice"), 0, 12, None);
        assert!(!email.is_at_prompt);
    }

    #[test]
    fn themed_reconciliation_pre_echo_alignment_accept_write_and_enter_record() {
        // Themed prompt reconciliation (#806, 04e-102)
        let omz = detect_prompt_from_lines(&single_line("➜  ~ sudo id"), 0, 12, None);
        let reconciled = reconcile_prompt_with_typed_input(&omz, "sudo id");
        assert_eq!(reconciled.prompt_text, "➜  ~ ");
        assert_eq!(reconciled.user_input, "sudo id");

        // Pre-echo fail-closed alignment (#2813/#2814, 04e-105)
        let pre_echo = get_aligned_prompt_from_lines(&single_line("user@host:~$ "), 0, 13, "git", true, None);
        assert!(pre_echo.prompt.is_at_prompt);
        assert_eq!(pre_echo.prompt.user_input, "git");
        assert_eq!(pre_echo.aligned_typed, None);
        assert!(!pre_echo.allow_external_providers);

        // Echo-lag query resolution (#2830, 04e-086)
        let lagging_prompt = PromptDetectionResult {
            is_at_prompt: true,
            prompt_text: "$ ".into(),
            user_input: "s".into(),
            cursor_offset: 1,
        };
        assert_eq!(
            resolve_autocomplete_query_input(&lagging_prompt, "systemctl", true).as_deref(),
            Some("systemctl")
        );
        // Backspace lag: buffer "gi", echo still "git"
        let bs_prompt = PromptDetectionResult {
            is_at_prompt: true,
            prompt_text: "$ ".into(),
            user_input: "git".into(),
            cursor_offset: 3,
        };
        assert_eq!(
            resolve_autocomplete_query_input(&bs_prompt, "gi", true).as_deref(),
            Some("gi")
        );

        // Accept write framing (04e-089)
        assert_eq!(
            compute_autocomplete_accept_write(
                &lagging_prompt,
                "systemctl",
                true,
                "systemctl status nginx",
                "linux",
                true,
                true,
            )
            .as_deref(),
            Some(" status nginx\r")
        );
        // Non-prefix replacement blocked when allow_line_replacement=false
        assert_eq!(
            compute_autocomplete_accept_write(
                &lagging_prompt,
                "sys",
                true,
                "docker ps",
                "linux",
                false,
                false,
            ),
            None
        );
        // Windows prompt uses backspaces instead of Ctrl-U (#3184)
        let win_prompt = PromptDetectionResult {
            is_at_prompt: true,
            prompt_text: "C:\\Users\\alice> ".into(),
            user_input: "dir".into(),
            cursor_offset: 3,
        };
        assert_eq!(
            compute_autocomplete_accept_write(
                &win_prompt,
                "dir",
                true,
                "git status",
                "linux",
                false,
                true,
            )
            .as_deref(),
            Some("\x08\x08\x08git status")
        );

        // Enter history recording guard (04e-090)
        assert_eq!(
            get_command_to_record_on_enter(&reconciled, Some("sudo id"), "sudo id", true)
                .as_deref(),
            Some("sudo id")
        );
        // Reject lagging partial echo
        assert_eq!(
            get_command_to_record_on_enter(&lagging_prompt, None, "systemctl", true),
            None
        );
        // Reject program input prompt
        let email_prompt = PromptDetectionResult {
            is_at_prompt: true,
            prompt_text: "Email: ".into(),
            user_input: "alice@example.com".into(),
            cursor_offset: 17,
        };
        assert_eq!(
            get_command_to_record_on_enter(&email_prompt, Some("alice@example.com"), "alice@example.com", true),
            None
        );
    }

    #[test]
    fn recognizes_android_busybox_windows_openssh_and_leading_clock_prompts() {
        // #4800 & #4853: Android mksh / BusyBox ash empty-hostname colon-path prompts
        for prompt in [
            ":/data/ssh/root # ",
            ":/ # ",
            ":/sdcard $ ",
            ":~ $ ",
            ":~/dir # ",
            ":/data/My Folder # ",
            ":/data/ssh/root#",
            ":~#",
            "16:39:45 :/data/ssh/root # ",
        ] {
            assert!(
                is_android_colon_path_prompt(prompt),
                "expected Android/BusyBox colon-path prompt match for {prompt:?}"
            );
        }
        for non_prompt in ["#", "$", ":#", ": #", ": /data #", ":/data # ls"] {
            assert!(
                !is_android_colon_path_prompt(non_prompt),
                "expected rejection for {non_prompt:?}"
            );
        }
        assert_eq!(find_prompt_boundary(":/data/ssh/root # ls", None, None), Some(18));
        assert_eq!(find_prompt_boundary(":/$ ls", None, None), Some(4));

        // #4851: Windows OpenSSH user@host cmd.exe prompts
        for prompt in [
            r"C:\>",
            r"C:\Users\alice>",
            r"administrator@HOST C:\Users\Administrator>",
            r"CORP\alice@WIN-SRV01 D:\work>",
        ] {
            assert!(
                is_windows_openssh_cmd_prompt(prompt),
                "expected Windows OpenSSH cmd.exe prompt match for {prompt:?}"
            );
        }
        assert!(!is_windows_openssh_cmd_prompt(r"C: >"));
        assert!(!is_windows_openssh_cmd_prompt(r"PS C:\Users\alice>"));
        assert!(!is_windows_openssh_cmd_prompt(r"administrator@HOST C:\Users\Administrator>dir"));
        assert_eq!(
            find_prompt_boundary(r"administrator@HOST C:\Users\Administrator>dir", None, None),
            Some(r"administrator@HOST C:\Users\Administrator>".len())
        );

        // #4839: Leading 24-hour HH:MM:SS clock prefix
        assert_eq!(
            strip_leading_clock_prefix("16:39:45 box@hostname(main):~$ "),
            "box@hostname(main):~$ "
        );
        assert_eq!(
            strip_leading_clock_prefix("25:00:00 box@hostname:~$ "),
            "25:00:00 box@hostname:~$ "
        );
        assert_eq!(
            find_prompt_boundary("16:39:45 box@hostname:/var/log$ ls", None, None),
            Some("16:39:45 box@hostname:/var/log$ ".len())
        );
        assert_eq!(
            find_prompt_boundary("16:39:45 box@hostname(main):~$ git status", None, None),
            Some("16:39:45 box@hostname(main):~$ ".len())
        );
    }
}

