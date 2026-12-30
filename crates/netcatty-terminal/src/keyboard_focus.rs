//! Decide whether terminal auto-focus may claim keyboard focus without
//! yanking the caret out of side panels, modals, popovers, or text inputs.
//!
//! 1:1 Rust port of `domain/terminalKeyboardFocus.ts` (`04d4-055`, `04d4-056`).

/// Semantic focus region corresponding to DOM `document.activeElement` checks
/// in `domain/terminalKeyboardFocus.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalFocusRegion {
    /// No active focused element or window root/body.
    EmptyOrWindowRoot,
    /// Inside `[data-section="terminal-side-panel"]`.
    TerminalSidePanel,
    /// Inside `[data-section="ai-chat-panel"]`.
    AiChatPanel,
    /// Inside `[data-section="ai-chat-panel-preparing"]`.
    AiChatPanelPreparing,
    /// Inside `[data-section="ai-chat-panel-retained"]`.
    AiChatPanelRetained,
    /// Inside a modal dialog, popover, or compose-bar overlay.
    ModalOrPopover,
    /// An editable `<textarea>`, `<input type="text|search|password|...">`, `<select>`, or `contentEditable`.
    EditableInput { is_terminal_helper: bool },
    /// Non-editable `<input type="hidden|button|submit|reset">`.
    NonEditableButtonInput,
    /// Terminal viewport or non-editable toolbar/chrome.
    TerminalOrChrome,
}

/// Returns `true` only when terminal auto-focus timers / pane switches may
/// claim keyboard focus without stealing typing from another input surface.
pub fn should_claim_terminal_keyboard_focus(active_region: Option<TerminalFocusRegion>) -> bool {
    match active_region {
        None | Some(TerminalFocusRegion::EmptyOrWindowRoot) => true,
        Some(
            TerminalFocusRegion::TerminalSidePanel
            | TerminalFocusRegion::AiChatPanel
            | TerminalFocusRegion::AiChatPanelPreparing
            | TerminalFocusRegion::AiChatPanelRetained
            | TerminalFocusRegion::ModalOrPopover,
        ) => false,
        Some(TerminalFocusRegion::EditableInput { is_terminal_helper }) => is_terminal_helper,
        Some(
            TerminalFocusRegion::NonEditableButtonInput | TerminalFocusRegion::TerminalOrChrome,
        ) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claims_focus_when_nothing_meaningful_is_focused() {
        assert!(should_claim_terminal_keyboard_focus(None));
        assert!(should_claim_terminal_keyboard_focus(Some(
            TerminalFocusRegion::EmptyOrWindowRoot
        )));
    }

    #[test]
    fn does_not_steal_focus_from_side_panels_modals_or_editable_inputs() {
        for blocked in [
            TerminalFocusRegion::TerminalSidePanel,
            TerminalFocusRegion::AiChatPanel,
            TerminalFocusRegion::AiChatPanelPreparing,
            TerminalFocusRegion::AiChatPanelRetained,
            TerminalFocusRegion::ModalOrPopover,
            TerminalFocusRegion::EditableInput {
                is_terminal_helper: false,
            },
        ] {
            assert!(!should_claim_terminal_keyboard_focus(Some(blocked)), "{blocked:?}");
        }
    }

    #[test]
    fn claims_focus_for_terminal_helper_button_inputs_and_chrome() {
        for allowed in [
            TerminalFocusRegion::EditableInput {
                is_terminal_helper: true,
            },
            TerminalFocusRegion::NonEditableButtonInput,
            TerminalFocusRegion::TerminalOrChrome,
        ] {
            assert!(should_claim_terminal_keyboard_focus(Some(allowed)), "{allowed:?}");
        }
    }
}
