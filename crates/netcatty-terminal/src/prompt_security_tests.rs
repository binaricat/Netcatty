use super::*;

#[test]
fn completed_challenge_survives_every_receive_split() {
    for (text, expected) in [
        ("Password:\r\nnotice\r\n", true),
        ("Ready:\r\n", false),
        ("build complete\n", false),
    ] {
        for split in 0..=text.len() {
            let first = fold_terminal_prompt_security_output(&Default::default(), &text[..split]);
            let second = fold_terminal_prompt_security_output(&first, &text[split..]);
            assert_eq!(first.completed_challenge || second.completed_challenge, expected, "{text:?} at {split}");
            assert!(!fold_terminal_prompt_security_output(&second, "lab $ ").completed_challenge);
        }
    }
}

#[test]
fn extract_terminal_prompt_hostname_matches_official_spec() {
    assert_eq!(
        extract_terminal_prompt_hostname("[root@k8s-10-1-64-1 ~]# ").as_deref(),
        Some("k8s-10-1-64-1")
    );
    assert_eq!(
        extract_terminal_prompt_hostname("[root@k8s-10-1-64-1 ~] br0 = 10.1.64.1\r\n# ")
            .as_deref(),
        Some("k8s-10-1-64-1")
    );
    assert_eq!(
        extract_terminal_prompt_hostname("# root @ target-01 in ~ [12:34:56]\n# ").as_deref(),
        Some("target-01")
    );
    assert_eq!(extract_terminal_prompt_hostname("welcome\n# "), None);
    assert_eq!(extract_terminal_prompt_hostname("copied output\n# "), None);
    assert_eq!(extract_terminal_prompt_hostname("Password:\n# "), None);
    assert_eq!(
        extract_terminal_prompt_hostname("[root@host ~] no trailing marker"),
        None
    );

    for text in [
        "see [root@prod] logs\n# ",
        "[root@prod] copied output\n# ",
        "root@prod output\n# ",
        "[root@prod] version = 1.2\n# ",
    ] {
        assert_eq!(extract_terminal_prompt_hostname(text), None, "{text}");
    }

    assert_eq!(
        extract_terminal_prompt_hostname("alice@target ~ % ").as_deref(),
        Some("target")
    );
    assert_eq!(
        extract_terminal_prompt_hostname("alice@target ~ # ").as_deref(),
        Some("target")
    );
    assert_eq!(
        extract_terminal_prompt_hostname("(venv) alice@target ~/src % ").as_deref(),
        Some("target")
    );
    assert_eq!(
        extract_terminal_prompt_hostname("target:~# ").as_deref(),
        Some("target")
    );
    assert_eq!(
        extract_terminal_prompt_hostname("target:~/projects$ ").as_deref(),
        Some("target")
    );
    assert_eq!(
        extract_terminal_prompt_hostname("target:~ root# ").as_deref(),
        Some("target")
    );

    let redrawn = concat!(
        "Last login: Mon Nov 23 16:01:46 2026 from 10.1.64.108\r\r\n",
        "[\x1b[1;32mroot\x1b[m\x1b[1;33m@\x1b[m\x1b[1;35mk8s-10-1-64-1\x1b[m \x1b[4m~\x1b[m] \x1b[1;36mbr0 = 10.1.64.1\x1b[m\r\r\n",
        "# \r\x1b[K# \r\x1b[K# \r\x1b[K# "
    );
    assert_eq!(
        extract_terminal_prompt_hostname(redrawn).as_deref(),
        Some("k8s-10-1-64-1")
    );

    for text in [
        "[root@spoofed ~]# \r\n",
        "alice@target 100%",
        "alice@target ~ % echo 100%",
        "alice@target ~ # echo foo #",
    ] {
        assert_eq!(extract_terminal_prompt_hostname(text), None, "{text:?}");
    }
}

#[test]
fn jump_server_menu_detection_matches_official_spec() {
    for prompt in ["Opt> ", "Opt>", "[Host]> ", "logout\r\n\x1b[32mOpt> \x1b[0m"] {
        assert!(is_jump_server_menu_prompt(prompt), "{prompt:?}");
    }
    for text in [
        "Opt> 11",
        "Opt>\r\n",
        "echo Opt>",
        "Password:",
        "[root@target ~]# ",
    ] {
        assert!(!is_jump_server_menu_prompt(text), "{text:?}");
    }

    for line in [
        "Opt> ",
        "Opt>",
        "Opt> 42",
        "[Host]> 10.1.64.1",
        "\x1b[32mOpt> \x1b[0m42",
    ] {
        assert!(is_jump_server_menu_line(line), "{line:?}");
    }
    for text in [
        "echo Opt> 42",
        "OTP> 123456",
        "[root@target ~]# Opt> 42",
        "Opt>42",
    ] {
        assert!(!is_jump_server_menu_line(text), "{text:?}");
    }
}

#[test]
fn sensitive_challenges_and_bounded_tail_match_official_spec() {
    for challenge in [
        "Password: ",
        "Enter passphrase> ",
        "OTP> 123456",
        "One-time password: 123456",
        "Verification code> 123456",
        "Duo passcode: 123456",
        "MFA token: 123456",
        "Authentication code: 123456",
        "Security PIN: 123456",
        "验证码> 123456",
        "动态口令：123456",
        "二次认证密码：123456",
    ] {
        assert!(is_sensitive_terminal_challenge(challenge), "{challenge}");
    }
    assert!(!is_sensitive_terminal_challenge(
        "password authentication succeeded"
    ));
    assert!(!is_sensitive_terminal_challenge("echo OTP"));

    let tail = append_terminal_prompt_security_tail("", "\x1b[33mVerifi");
    let tail = append_terminal_prompt_security_tail(&tail, "cation code\x1b[0m> ");
    assert!(is_sensitive_terminal_challenge(&tail));
    let tail = append_terminal_prompt_security_tail(&tail, "\r\nuser@host:~$ ");
    assert!(!is_sensitive_terminal_challenge(&tail));
    assert!(tail.chars().count() <= MAX_PROMPT_SECURITY_TAIL_CHARS);
}

#[test]
fn fold_output_handles_vim_cup_el_and_heredoc_ps2_across_chunks() {
    let vim_chrome = "\x1b[?1049h~\x1b[2;1H~\x1b[24;1Hsmoke4107-broadcast\x08";
    let vim_colon = "\x1b[?25l\x1b[24;1H\x1b[K\x1b[24;1H:\x1b[?25h";
    for split in 0..=vim_colon.len() {
        let mut state = PromptSecurityFoldState::default();
        state = fold_terminal_prompt_security_output(&state, vim_chrome);
        state = fold_terminal_prompt_security_output(&state, &vim_colon[..split]);
        state = fold_terminal_prompt_security_output(&state, &vim_colon[split..]);
        assert_eq!(state.prompt_text, ":", "split at {split}");
        assert!(!is_untrusted_terminal_input_prompt(
            &state.prompt_text,
            UntrustedPromptOptions {
                alternate_screen: true,
                ..Default::default()
            }
        ));
        assert!(is_untrusted_terminal_input_prompt(
            &state.prompt_text,
            UntrustedPromptOptions::default()
        ));
    }

    for pos in [
        "H", "f", "24H", "24f", "24;H", "24;f", "24;1H", "24;1f", ";1H", "24;0H",
    ] {
        for erase in ["K", "1K", "2K"] {
            let mut state =
                fold_terminal_prompt_security_output(&PromptSecurityFoldState::default(), vim_chrome);
            for chunk in ["\x1b[", pos, "\x1b[", erase, ":"] {
                state = fold_terminal_prompt_security_output(&state, chunk);
            }
            assert_eq!(state.prompt_text, ":", "{pos} + {erase}");
        }
    }
    let col2 = fold_terminal_prompt_security_output(
        &PromptSecurityFoldState {
            current: "Challenge".into(),
            ..Default::default()
        },
        "\x1b[24;2H:",
    );
    assert_eq!(col2.prompt_text, "Challenge:");
    assert!(is_untrusted_terminal_input_prompt(
        &col2.prompt_text,
        UntrustedPromptOptions {
            alternate_screen: true,
            ..Default::default()
        }
    ));

    // Heredoc PS2 (#3796)
    let mut state = PromptSecurityFoldState::default();
    state = fold_terminal_prompt_security_output(&state, "[root@h ~]# cat >> f << EOF\r\n");
    state = fold_terminal_prompt_security_output(
        &state,
        "> echo madvise > /sys/kernel/mm/transparent_hugepage/enabled\r\n",
    );
    state = fold_terminal_prompt_security_output(&state, "> ");
    assert!(is_confirmed_terminal_shell_prompt(
        &state.prompt_text,
        ConfirmedPromptOptions::default()
    ));
    assert!(!is_untrusted_terminal_input_prompt(
        &state.prompt_text,
        UntrustedPromptOptions::default()
    ));

    state = fold_terminal_prompt_security_output(&state, "\r\n[root@h ~]# ");
    state = fold_terminal_prompt_security_output(&state, "\r\n> ");
    assert!(!is_confirmed_terminal_shell_prompt(
        &state.prompt_text,
        ConfirmedPromptOptions::default()
    ));
    assert!(is_untrusted_terminal_input_prompt(
        &state.prompt_text,
        UntrustedPromptOptions::default()
    ));

    // CRLF split across chunks (#3796)
    let mut crlf = PromptSecurityFoldState::default();
    crlf = fold_terminal_prompt_security_output(&crlf, "[root@h ~]# cat >> f << EOF\r");
    crlf = fold_terminal_prompt_security_output(&crlf, "\n> ");
    assert!(is_confirmed_terminal_shell_prompt(
        &crlf.prompt_text,
        ConfirmedPromptOptions::default()
    ));
    assert!(!is_untrusted_terminal_input_prompt(
        &crlf.prompt_text,
        UntrustedPromptOptions::default()
    ));
}

#[test]
fn confirmed_untrusted_and_plugin_completion_policies_match_official_spec() {
    for prompt in [
        "$ ",
        "root# ",
        "user@host:~/repo$ ",
        "➜  ~/repo ",
        "\u{E0B0} ",
        "PS C:\\Users\\alice> ",
        "C:\\Users\\alice> ",
        "user@host> ",
    ] {
        assert!(
            is_confirmed_terminal_shell_prompt(prompt, ConfirmedPromptOptions::default()),
            "{prompt}"
        );
    }
    assert!(!is_confirmed_terminal_shell_prompt(
        "OTP> ",
        ConfirmedPromptOptions::default()
    ));
    assert!(!is_confirmed_terminal_shell_prompt(
        "custom> ",
        ConfirmedPromptOptions::default()
    ));
    assert!(is_confirmed_terminal_shell_prompt(
        "router> ",
        ConfirmedPromptOptions {
            allow_host_style_greater_than: true
        }
    ));

    assert!(should_use_plugin_terminal_completion_provider(
        false,
        "user@host:~$ ",
        false
    ));
    assert!(!should_use_plugin_terminal_completion_provider(
        true,
        "user@host:~$ ",
        false
    ));
    assert!(!should_use_plugin_terminal_completion_provider(
        false, "OTP> ", false
    ));
    assert!(!should_use_plugin_terminal_completion_provider(
        false, "custom> ", false
    ));
    assert!(!should_use_plugin_completion_provider_for_session(
        false,
        true,
        false,
        "user@host:~$ ",
        false
    ));
    assert!(!should_use_plugin_completion_provider_for_session(
        true,
        false,
        false,
        "user@host:~$ ",
        false
    ));

    // #2709 ordinary shell commands ending with a colon
    for line in [
        "user@host:~$ lsof -i:",
        "bash-5.2$ lsof -i:",
        "root# lsof -i:",
        "PS C:\\Users\\alice> lsof -i:",
        "C:\\Users\\alice> lsof -i:",
    ] {
        assert!(
            !is_untrusted_terminal_input_prompt(line, UntrustedPromptOptions::default()),
            "{line}"
        );
    }
    assert!(!is_untrusted_terminal_input_prompt(
        "router> show ip:",
        UntrustedPromptOptions {
            allow_host_style_greater_than: true,
            alternate_screen: false
        }
    ));
    assert!(is_untrusted_terminal_input_prompt(
        "router> show ip:",
        UntrustedPromptOptions::default()
    ));
    assert!(is_untrusted_terminal_input_prompt(
        "Challenge #1:",
        UntrustedPromptOptions::default()
    ));
    assert!(is_untrusted_terminal_input_prompt(
        "Challenge # 1:",
        UntrustedPromptOptions::default()
    ));
    assert!(is_untrusted_terminal_input_prompt(
        "Account $ code:",
        UntrustedPromptOptions::default()
    ));
}

#[test]
fn autocomplete_sensitive_prompt_blocking_matches_official_spec() {
    assert!(!should_block_autocomplete_for_sensitive_prompt(
        false, None, "$ "
    ));
    assert!(!should_block_autocomplete_for_sensitive_prompt(
        false, None, "➜ "
    ));
    assert!(should_block_autocomplete_for_sensitive_prompt(
        true, None, "$ "
    ));
    assert!(should_block_autocomplete_for_sensitive_prompt(
        false,
        None,
        "Password:"
    ));

    for safe in [
        "Email: ",
        "email:",
        "E-mail: ",
        "EMAIL ADDRESS: ",
        "Enter your username: ",
        "user: ",
        "User Name: ",
        "Login: ",
        "Name: ",
        "邮箱: ",
        "邮箱：",
        "用户名: ",
    ] {
        assert!(
            !should_block_autocomplete_for_sensitive_prompt(true, None, safe),
            "{safe}"
        );
    }
    assert!(should_block_autocomplete_for_sensitive_prompt(
        true,
        Some(SensitiveLatchSource::Explicit),
        "Email:"
    ));
    assert!(should_block_autocomplete_for_sensitive_prompt(
        true,
        Some(SensitiveLatchSource::Explicit),
        "Username:"
    ));
    assert!(!should_block_autocomplete_for_sensitive_prompt(
        true,
        Some(SensitiveLatchSource::Heuristic),
        "Email:"
    ));

    for secret in [
        "API key:",
        "API key: ",
        "Recovery key: ",
        "Token: ",
        "TOKEN:",
        "Password: ",
        "Passphrase: ",
        "Secret: ",
        "PIN: ",
        "OTP: ",
        "One-time password: ",
        "Favorite color: ",
        "SSH key: ",
    ] {
        assert!(
            should_block_autocomplete_for_sensitive_prompt(true, None, secret),
            "{secret}"
        );
    }
}
