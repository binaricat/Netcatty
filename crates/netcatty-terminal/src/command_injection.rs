//! Pure readiness guards for inserting or injecting commands into an interactive shell.
//!
//! 1:1 Rust port of `domain/terminalCommandInjectionReady.ts` (`04d4-025`, `04d4-026`).

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ShellPromptReadiness {
    pub sensitive_input_active: bool,
    pub has_live_terminal: bool,
    pub alternate_screen_active: bool,
    pub is_at_prompt: bool,
    pub user_input_length: usize,
    pub pending_typed_input_length: usize,
    pub after_cursor_input_length: usize,
}

/// Prompt is showing on the primary screen and is not a password/TUI.
/// A typed draft is allowed; archive clicks / path drops insert at the cursor.
pub fn is_shell_prompt_ready_for_insertion(options: ShellPromptReadiness) -> bool {
    if options.sensitive_input_active {
        return false;
    }
    if !options.has_live_terminal {
        return false;
    }
    if options.alternate_screen_active {
        return false;
    }
    if !options.is_at_prompt {
        return false;
    }
    true
}

/// Whether an automated PTY write (e.g. SFTP "open path in terminal") may run
/// at a clean interactive shell prompt — not mid-line, not in an editor/TUI.
pub fn is_idle_shell_ready_for_command_injection(options: ShellPromptReadiness) -> bool {
    if !is_shell_prompt_ready_for_insertion(options) {
        return false;
    }
    if options.user_input_length > 0 {
        return false;
    }
    if options.pending_typed_input_length > 0 {
        return false;
    }
    if options.after_cursor_input_length > 0 {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_shell_is_ready_only_at_clean_primary_screen_prompt() {
        let ready = ShellPromptReadiness {
            has_live_terminal: true,
            alternate_screen_active: false,
            is_at_prompt: true,
            user_input_length: 0,
            ..Default::default()
        };
        assert!(is_idle_shell_ready_for_command_injection(ready));
        assert!(!is_idle_shell_ready_for_command_injection(
            ShellPromptReadiness {
                sensitive_input_active: true,
                ..ready
            }
        ));
        assert!(!is_idle_shell_ready_for_command_injection(
            ShellPromptReadiness {
                alternate_screen_active: true,
                ..ready
            }
        ));
        assert!(!is_idle_shell_ready_for_command_injection(
            ShellPromptReadiness {
                is_at_prompt: false,
                ..ready
            }
        ));
        assert!(!is_idle_shell_ready_for_command_injection(
            ShellPromptReadiness {
                user_input_length: 3,
                ..ready
            }
        ));
        assert!(!is_idle_shell_ready_for_command_injection(
            ShellPromptReadiness {
                pending_typed_input_length: 2,
                ..ready
            }
        ));
        assert!(!is_idle_shell_ready_for_command_injection(
            ShellPromptReadiness {
                after_cursor_input_length: 14,
                ..ready
            }
        ));
        assert!(!is_idle_shell_ready_for_command_injection(
            ShellPromptReadiness {
                has_live_terminal: false,
                ..ready
            }
        ));
    }

    #[test]
    fn draft_insertion_allows_typed_draft_but_blocks_sensitive_alt_screen_and_missing_prompt() {
        let draft = ShellPromptReadiness {
            has_live_terminal: true,
            alternate_screen_active: false,
            is_at_prompt: true,
            user_input_length: 4,
            pending_typed_input_length: 2,
            after_cursor_input_length: 0,
            sensitive_input_active: false,
        };
        assert!(is_shell_prompt_ready_for_insertion(draft));
        assert!(!is_idle_shell_ready_for_command_injection(draft));
        assert!(!is_shell_prompt_ready_for_insertion(ShellPromptReadiness {
            sensitive_input_active: true,
            ..draft
        }));
        assert!(!is_shell_prompt_ready_for_insertion(ShellPromptReadiness {
            alternate_screen_active: true,
            ..draft
        }));
        assert!(!is_shell_prompt_ready_for_insertion(ShellPromptReadiness {
            is_at_prompt: false,
            ..draft
        }));
        assert!(!is_shell_prompt_ready_for_insertion(ShellPromptReadiness {
            has_live_terminal: false,
            ..draft
        }));
    }
}
