//! Inline session rename input matching Electron's `SessionInlineRenameInput.tsx`
//! (`components/terminal/SessionInlineRenameInput.tsx` + `components/ui/inline-rename-input.tsx`,
//! gap `04b-427`).

use gpui_kit::{
    component::input::{Input, InputState},
    div, prelude::*, px, App, ElementId, Entity, FontWeight, Hsla, KeyDownEvent, MouseButton,
    SharedString, Window,
};

/// Styling constants matching Electron `InlineRenameInput` (`rounded-sm border border-primary/50 bg-background/80 px-1 text-sm font-medium`).
pub const INLINE_RENAME_RADIUS_PX: f32 = 4.0;
pub const INLINE_RENAME_PX: f32 = 4.0;
pub const INLINE_RENAME_TEXT_SIZE_PX: f32 = 14.0;
pub const INLINE_RENAME_BORDER_ALPHA: f32 = 0.50;
pub const INLINE_RENAME_BG_ALPHA: f32 = 0.80;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionInlineRenameOutcome {
    Commit(String),
    Cancel,
}

/// Pure commit/cancel state helper for `SessionInlineRenameInput`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInlineRenameState {
    pub initial_name: String,
    pub committed_or_cancelled: bool,
}

impl SessionInlineRenameState {
    pub fn new(initial_name: impl Into<String>) -> Self {
        Self {
            initial_name: initial_name.into(),
            committed_or_cancelled: false,
        }
    }

    /// Resolve an Enter or blur commit. Empty/whitespace or unchanged values
    /// resolve to `Cancel` (matching Electron `InlineRenameInput`).
    pub fn resolve_commit(&mut self, draft: &str) -> SessionInlineRenameOutcome {
        if self.committed_or_cancelled {
            return SessionInlineRenameOutcome::Cancel;
        }
        self.committed_or_cancelled = true;
        let trimmed = draft.trim();
        if trimmed.is_empty() || trimmed == self.initial_name.trim() {
            SessionInlineRenameOutcome::Cancel
        } else {
            SessionInlineRenameOutcome::Commit(trimmed.to_string())
        }
    }

    /// Resolve an Escape cancel.
    pub fn resolve_cancel(&mut self) -> SessionInlineRenameOutcome {
        self.committed_or_cancelled = true;
        SessionInlineRenameOutcome::Cancel
    }
}

/// Visual tokens needed by [`SessionInlineRenameInput`].
#[derive(Debug, Clone, Copy)]
pub struct SessionInlineRenameTokens {
    pub primary: Hsla,
    pub background: Hsla,
    pub foreground: Hsla,
}

/// Renderable inline rename input for terminal sessions (`04b-427`).
#[derive(IntoElement)]
pub struct SessionInlineRenameInput {
    id: ElementId,
    input: Entity<InputState>,
    tokens: SessionInlineRenameTokens,
    min_width_px: f32,
    on_commit: Option<Box<dyn Fn(String, &mut Window, &mut App) + 'static>>,
    on_cancel: Option<Box<dyn Fn(&mut Window, &mut App) + 'static>>,
}

impl SessionInlineRenameInput {
    pub fn new(
        id: impl Into<ElementId>,
        input: Entity<InputState>,
        tokens: SessionInlineRenameTokens,
    ) -> Self {
        Self {
            id: id.into(),
            input,
            tokens,
            min_width_px: 88.0,
            on_commit: None,
            on_cancel: None,
        }
    }

    pub fn min_width(mut self, px_val: f32) -> Self {
        self.min_width_px = px_val;
        self
    }

    pub fn on_commit(
        mut self,
        handler: impl Fn(String, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_commit = Some(Box::new(handler));
        self
    }

    pub fn on_cancel(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_cancel = Some(Box::new(handler));
        self
    }

    pub fn data_attribute() -> SharedString {
        SharedString::from("session-inline-rename")
    }
}

impl RenderOnce for SessionInlineRenameInput {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let input_entity = self.input.clone();
        let on_commit = self.on_commit;
        let on_cancel = self.on_cancel;
        div()
            .id(self.id)
            .min_w(px(self.min_width_px))
            .rounded(px(INLINE_RENAME_RADIUS_PX))
            .border_1()
            .border_color(self.tokens.primary.alpha(INLINE_RENAME_BORDER_ALPHA))
            .bg(self.tokens.background.alpha(INLINE_RENAME_BG_ALPHA))
            .px(px(INLINE_RENAME_PX))
            .text_size(px(INLINE_RENAME_TEXT_SIZE_PX))
            .font_weight(FontWeight::MEDIUM)
            .text_color(self.tokens.foreground)
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_key_down(move |ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key == "enter" {
                    cx.stop_propagation();
                    let value = input_entity.read(cx).value().trim().to_string();
                    if let Some(ref commit) = on_commit {
                        commit(value, window, cx);
                    }
                } else if ev.keystroke.key == "escape" {
                    cx.stop_propagation();
                    if let Some(ref cancel) = on_cancel {
                        cancel(window, cx);
                    }
                }
            })
            .child(Input::new(&self.input).appearance(false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_rename_commits_trimmed_changed_name_and_cancels_blank_or_unchanged() {
        let mut st = SessionInlineRenameState::new("prod-web-01");
        assert_eq!(
            st.resolve_commit("  prod-web-02  "),
            SessionInlineRenameOutcome::Commit("prod-web-02".into())
        );
        // Second commit after already resolved is a no-op cancel.
        assert_eq!(
            st.resolve_commit("prod-web-03"),
            SessionInlineRenameOutcome::Cancel
        );

        let mut blank = SessionInlineRenameState::new("prod-web-01");
        assert_eq!(blank.resolve_commit("   "), SessionInlineRenameOutcome::Cancel);

        let mut unchanged = SessionInlineRenameState::new("prod-web-01");
        assert_eq!(
            unchanged.resolve_commit(" prod-web-01 "),
            SessionInlineRenameOutcome::Cancel
        );

        let mut cancelled = SessionInlineRenameState::new("prod-web-01");
        assert_eq!(cancelled.resolve_cancel(), SessionInlineRenameOutcome::Cancel);
        assert_eq!(
            cancelled.resolve_commit("new-name"),
            SessionInlineRenameOutcome::Cancel
        );
    }

    #[test]
    fn inline_rename_tokens_match_electron_spec() {
        assert_eq!(INLINE_RENAME_RADIUS_PX, 4.0);
        assert_eq!(INLINE_RENAME_PX, 4.0);
        assert_eq!(INLINE_RENAME_TEXT_SIZE_PX, 14.0);
        assert_eq!(INLINE_RENAME_BORDER_ALPHA, 0.50);
        assert_eq!(INLINE_RENAME_BG_ALPHA, 0.80);
        assert_eq!(SessionInlineRenameInput::data_attribute().as_ref(), "session-inline-rename");
    }
}
