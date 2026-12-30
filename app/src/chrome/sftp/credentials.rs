//! Interactive credentials requested by the SSH handshake for an SFTP tab.
use super::state::{SftpCredentialKind, SftpModalState, SftpPaneSide};
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_transport::AuthPrompt;
use netcatty_forms::NcInput;
use netcatty_ui::prelude::{NcButton, NcButtonSize, NcButtonVariant, NcDialog, UiTokens};
use std::rc::Rc;

const CREDENTIAL_KEYS: &str = "NetcattySftpCredentialKeys";

struct CredentialKeys;
impl Global for CredentialKeys {}

#[derive(Clone)]
pub struct Answers(pub Option<Vec<String>>);
impl std::fmt::Debug for Answers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SFTP credential response")
    }
}

pub(super) fn closed(prompt: &AuthPrompt) -> bool {
    match prompt {
        AuthPrompt::Password{respond,..}=>respond.is_closed(),
        AuthPrompt::Passphrase { respond, .. } => {
            respond.is_closed()
        }
        AuthPrompt::KeyboardInteractive { respond, .. } => respond.is_closed(),
        AuthPrompt::FidoPrompt { respond, .. } => respond.is_closed(),
        _ => true,
    }
}
pub(super) fn answer(prompt: AuthPrompt, values: Answers) {
    match prompt {
        AuthPrompt::Password{respond,username,..}=>{
            let _=respond.try_send(values.0.and_then(|v|v.into_iter().next()).map(|password|netcatty_domain::ssh_login::SshLogin::password(username,password,false)));
        }
        AuthPrompt::Passphrase { respond, .. } => {
            let _ = respond.try_send(
                values
                    .0
                    .and_then(|v| v.into_iter().next())
                    .map(|pass| (pass.into(), false)),
            );
        }
        AuthPrompt::KeyboardInteractive {
            prompts, respond, ..
        } => {
            let _ = respond.try_send(values.0.filter(|v| v.len() == prompts.len()));
        }
        AuthPrompt::FidoPrompt { kind, respond, .. } => {
            use netcatty_transport::types::FidoPromptKind;
            let reply = values.0.and_then(|v| match kind {
                FidoPromptKind::Pin => v.into_iter().next(),
                FidoPromptKind::Touch | FidoPromptKind::Confirm => Some(String::new()),
                FidoPromptKind::Recovery => {
                    let val = v.into_iter().next().unwrap_or_default();
                    Some(if val == "fallback" {
                        "fallback".to_string()
                    } else {
                        "retry".to_string()
                    })
                }
            });
            let _ = respond.try_send(reply);
        }
        _ => {}
    }
}

pub(super) fn modal(
    side: SftpPaneSide,
    host_id: String,
    prompt: &AuthPrompt,
) -> Option<SftpModalState> {
    let (kind, title, instructions, fields) = match prompt {
        AuthPrompt::Password { prompt, .. } => (
            SftpCredentialKind::Password,
            "SSH authentication".into(),
            String::new(),
            vec![(prompt.clone(), false)],
        ),
        AuthPrompt::Passphrase { key_label, .. } => (
            SftpCredentialKind::Passphrase,
            "Unlock SSH key".into(),
            key_label.clone(),
            vec![("Passphrase".into(), false)],
        ),
        AuthPrompt::KeyboardInteractive {
            name,
            instructions,
            prompts,
            ..
        } => (
            SftpCredentialKind::KeyboardInteractive,
            if name.trim().is_empty() {
                "SSH authentication".into()
            } else {
                name.clone()
            },
            instructions.clone(),
            prompts.clone(),
        ),
        AuthPrompt::FidoPrompt {
            kind,
            title,
            message,
            key_name,
            notification_only,
            reason,
            ..
        } => {
            use netcatty_transport::types::{FidoPromptKind, FidoRecoveryReason};
            let key_display = key_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("FIDO2");
            let msg_trimmed = message.as_deref().map(str::trim).filter(|m| !m.is_empty());
            let (resolved_title, resolved_instructions, fields) = match kind {
                FidoPromptKind::Pin => {
                    let modal_title = title
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("Security Key PIN")
                        .to_string();
                    let detail = match msg_trimmed {
                        Some(msg) => format!("{key_display}: {msg}"),
                        None => format!("Enter the PIN for {key_display} to continue."),
                    };
                    (modal_title, detail, vec![("PIN".into(), false)])
                }
                FidoPromptKind::Touch | FidoPromptKind::Confirm => {
                    let modal_title = title
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("Touch Your Security Key")
                        .to_string();
                    let detail = match msg_trimmed {
                        Some(msg) => msg.to_string(),
                        None if *notification_only => format!(
                            "Confirm user presence on {key_display}. This prompt will close automatically once confirmed."
                        ),
                        None => format!("Confirm user presence on {key_display}."),
                    };
                    (modal_title, detail, Vec::new())
                }
                FidoPromptKind::Recovery => {
                    let (rec_title, rec_desc) = match reason {
                        FidoRecoveryReason::DeviceUnavailable => (
                            "Security Key Not Detected",
                            "Insert or reconnect your FIDO2 security key and try again.",
                        ),
                        FidoRecoveryReason::Timeout => (
                            "Security Key Timed Out",
                            "No response was received from your security key in time.",
                        ),
                        FidoRecoveryReason::PinFailed => (
                            "Security Key PIN Failed",
                            "PIN verification failed. Check your PIN and try again.",
                        ),
                        FidoRecoveryReason::Failed => (
                            "Security Key Authentication Failed",
                            "Authentication with the security key did not succeed.",
                        ),
                    };
                    let modal_title = title
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(rec_title)
                        .to_string();
                    let detail = match msg_trimmed {
                        Some(msg) => msg.to_string(),
                        None => rec_desc.to_string(),
                    };
                    (modal_title, detail, Vec::new())
                }
            };
            (
                SftpCredentialKind::Passphrase,
                resolved_title,
                resolved_instructions,
                fields,
            )
        }
        _ => return None,
    };
    Some(SftpModalState::Credentials {
        request: uuid::Uuid::new_v4(),
        kind,
        side,
        host_id,
        title,
        instructions,
        fields,
    })
}

impl super::state::SftpWorkspaceState {
    pub(super) fn totp_for_challenge(
        &self,
        request: uuid::Uuid,
    ) -> Option<netcatty_domain::totp::ManualTotp> {
        self.credential_prompts
            .iter()
            .find_map(|pending| match (&pending.modal, &pending.reply) {
                (
                    SftpModalState::Credentials { request: id, .. },
                    AuthPrompt::KeyboardInteractive {
                        totp_suggestion, ..
                    },
                ) if *id == request => totp_suggestion.clone(),
                _ => None,
            })
    }
    #[cfg(test)]
    pub fn request_credentials(&mut self, side: SftpPaneSide, host_id: String, prompt: AuthPrompt) {
        self.request_connection_credentials(None, side, host_id, prompt);
    }

    pub(crate) fn request_connection_credentials(&mut self, connection: Option<uuid::Uuid>, side: SftpPaneSide, host_id: String, prompt: AuthPrompt) {
        if let Some(modal) = modal(side, host_id, &prompt) {
            self.credential_prompts.push_back(super::state::Challenge { modal, reply: prompt, connection });
            self.sync_connection_challenges();
        }
    }
}

type Submit = Rc<dyn Fn(Answers, &mut Window, &mut App)>;
#[derive(IntoElement)]
pub(super) struct CredentialsDialog {
    request: uuid::Uuid,
    kind: SftpCredentialKind,
    title: String,
    instructions: String,
    fields: Vec<(String, bool)>,
    ui: UiTokens,
    manual_totp: Option<netcatty_domain::totp::ManualTotp>,
    submit: Submit,
}
impl CredentialsDialog {
    pub(super) fn new(
        request: uuid::Uuid,
        kind: SftpCredentialKind,
        title: String,
        instructions: String,
        fields: Vec<(String, bool)>,
        ui: UiTokens,
        manual_totp: Option<netcatty_domain::totp::ManualTotp>,
        submit: impl Fn(Answers, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            request,
            kind,
            title,
            instructions,
            fields,
            ui,
            manual_totp,
            submit: Rc::new(submit),
        }
    }
}

impl RenderOnce for CredentialsDialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let has_escape_policy = self.kind != SftpCredentialKind::Password;
        if has_escape_policy && !cx.has_global::<CredentialKeys>() {
            // Let the displayed challenge handle Escape before the shell-wide action.
            cx.bind_keys([KeyBinding::new("escape", NoAction, Some(CREDENTIAL_KEYS))]);
            cx.set_global(CredentialKeys);
        }
        let fields = self.fields.clone();
        let states = window.use_keyed_state(
            SharedString::from(format!("sftp-auth-fields-{}", self.request)),
            cx,
            |window, cx| {
                let mut inputs = Vec::with_capacity(fields.len());
                for (_, echo) in fields {
                    inputs.push(cx.new(|cx| InputState::new(window, cx).masked(!echo)));
                }
                if let Some(first) = inputs.first() {
                    first.read(cx).focus_handle(cx).focus(window, cx);
                }
                inputs
            },
        );
        let inputs = states.read(cx).clone();
        let mut body = div()
            .id("sftp-auth-fields")
            .max_h(px(360.0))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(10.0));
        if !self.instructions.is_empty() {
            body = body.child(self.instructions);
        }
        let placements = netcatty_terminal::visible_totp_fill_placements(&self.fields);
        for (index, ((label, _), input)) in self.fields.iter().zip(&inputs).enumerate() {
            let mut heading = div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .child(label.clone());
            if let Some(generator) = self
                .manual_totp
                .clone()
                .filter(|_| placements[index] != netcatty_terminal::TotpFillPlacement::Hidden)
            {
                let field = input.clone();
                heading = heading.child(
                    NcButton::new(
                        SharedString::from(format!("sftp-auth-totp-{index}")),
                        &self.ui,
                    )
                    .label("Fill TOTP")
                    .size(NcButtonSize::Xs)
                    .variant(NcButtonVariant::Ghost)
                    .on_click(move |_, window, cx| {
                        if let Some(code) = generator.current() {
                            field.update(cx, |state, cx| state.set_value(code, window, cx));
                        }
                    }),
                );
            }
            body = body.child(
                div().flex().flex_col().gap(px(4.0)).child(heading).child(
                    div()
                        .debug_selector(move || format!("sftp-auth-field-{index}"))
                        .child(NcInput::new(input, &self.ui)),
                ),
            );
        }
        let submit = self.submit.clone();
        let confirm = Rc::new(move |window: &mut Window, cx: &mut App| {
            let values = inputs
                .iter()
                .map(|input| input.read(cx).value().to_string())
                .collect();
            submit(Answers(Some(values)), window, cx);
        });
        let enter = confirm.clone();
        let kind = self.kind;
        let cancel_passphrase = self.submit.clone();
        let close = self.submit.clone();
        let cancel = self.submit;
        let messages = crate::chrome::i18n::Messages::current(cx);
        div()
            .when(has_escape_policy, |dialog| dialog.key_context(CREDENTIAL_KEYS))
            .capture_key_down(move |ev, window, cx| {
                if ev.keystroke.key == "enter" {
                    cx.stop_propagation();
                    window.prevent_default();
                    enter(window, cx);
                } else if ev.keystroke.key == "escape" && has_escape_policy {
                    cx.stop_propagation();
                    window.prevent_default();
                    if kind == SftpCredentialKind::Passphrase {
                        cancel_passphrase(Answers(None), window, cx);
                    }
                }
            })
            .child(
                NcDialog::new("sftp-credentials", self.title, &self.ui)
                    .width(match kind {
                        SftpCredentialKind::Password => 440.0,
                        SftpCredentialKind::Passphrase => 500.0,
                        SftpCredentialKind::KeyboardInteractive => 425.0,
                    })
                    .dismiss_on_backdrop(kind != SftpCredentialKind::KeyboardInteractive)
                    .hide_close_button(kind != SftpCredentialKind::Password)
                    .on_close(move |_, window, cx| close(Answers(None), window, cx))
                    .child(body)
                    .footer(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .child(
                                NcButton::new("sftp-auth-cancel", &self.ui)
                                    .size(NcButtonSize::Sm)
                                    .variant(NcButtonVariant::Ghost)
                                    .accessibility_label(messages.text("common.cancel"))
                                    .label(messages.text("common.cancel"))
                                    .on_click(move |_, w, cx| cancel(Answers(None), w, cx)),
                            )
                            .child(
                                NcButton::new("sftp-auth-submit", &self.ui)
                                    .size(NcButtonSize::Sm)
                                    .variant(NcButtonVariant::Default)
                                    .accessibility_label(messages.text("common.continue"))
                                    .label(messages.text("common.continue"))
                                    .on_click(move |_, w, cx| confirm(w, cx)),
                            ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Answers, AuthPrompt, SftpModalState, SftpPaneSide};
    use crate::chrome::sftp::state::{SftpAction, SftpWorkspaceState};
    #[::core::prelude::v1::test]
    fn keyboard_rounds_keep_field_order_echo_and_cancel_the_current_challenge() {
        let mut state = SftpWorkspaceState::default();
        let new_round = |state: &mut SftpWorkspaceState, fields: Vec<(String, bool)>| {
            let (tx, rx) = async_channel::bounded(1);
            state.request_credentials(
                SftpPaneSide::Right,
                "fixture".into(),
                AuthPrompt::KeyboardInteractive {
                    allow_login_password: true,
                    totp_suggestion: None,
                    name: "Sign in".into(),
                    instructions: "Account verification".into(),
                    prompts: fields.clone(),
                    respond: tx,
                },
            );
            let Some(SftpModalState::Credentials {
                request,
                fields: displayed,
                ..
            }) = state.visible_modal()
            else {
                panic!("prompt missing")
            };
            assert_eq!(&fields, displayed);
            (*request, rx)
        };
        let (first, r1) = new_round(
            &mut state,
            vec![("Login".into(), true), ("Password".into(), false)],
        );
        state.apply(SftpAction::AnswerCredentials {
            request: first,
            values: Answers(Some(vec!["user".into(), "first-response".into()])),
        });
        assert_eq!(
            r1.try_recv().unwrap().unwrap(),
            vec!["user", "first-response"]
        );
        let (next, r2) = new_round(&mut state, vec![("Verification code".into(), false)]);
        state.apply(SftpAction::AnswerCredentials {
            request: first,
            values: Answers(None),
        });
        assert!(r2.try_recv().is_err());
        assert_ne!(first, next);
        state.apply(SftpAction::CloseModal);
        assert_eq!(r2.try_recv().unwrap(), None);
        assert!(state.visible_modal().is_none());
    }

    #[::core::prelude::v1::test]
    fn fido_prompt_delivers_pin_handles_cancel_and_tracks_closed_responder() {
        use netcatty_transport::types::{FidoPromptKind, FidoRecoveryReason};
        let mut state = SftpWorkspaceState::default();

        // 1. PIN submission delivers the entered PIN over respond
        let (tx, rx) = async_channel::bounded(1);
        let prompt = AuthPrompt::FidoPrompt {
            request_id: "fido-pin-1".into(),
            session_id: "sftp-1".into(),
            kind: FidoPromptKind::Pin,
            title: Some("Security Key PIN".into()),
            message: Some("Enter PIN for ED25519-SK key".into()),
            key_name: Some("yubikey-5".into()),
            notification_only: false,
            reason: FidoRecoveryReason::Failed,
            allow_password_fallback: false,
            respond: tx,
        };
        assert!(!super::closed(&prompt));
        state.request_credentials(SftpPaneSide::Right, "fixture".into(), prompt);
        let Some(SftpModalState::Credentials {
            request,
            title,
            instructions,
            fields,
            ..
        }) = state.visible_modal()
        else {
            panic!("expected FIDO PIN modal");
        };
        assert_eq!(title, "Security Key PIN");
        assert!(instructions.contains("yubikey-5"));
        assert!(instructions.contains("Enter PIN for ED25519-SK key"));
        assert_eq!(fields, &[("PIN".to_string(), false)]);
        let request = *request;
        state.apply(SftpAction::AnswerCredentials {
            request,
            values: Answers(Some(vec!["654321".into()])),
        });
        assert_eq!(rx.try_recv().unwrap().as_deref(), Some("654321"));
        assert!(state.visible_modal().is_none());

        // 2. Canceling via CloseModal delivers None over respond
        let (tx, rx) = async_channel::bounded(1);
        state.request_credentials(
            SftpPaneSide::Left,
            "fixture".into(),
            AuthPrompt::FidoPrompt {
                request_id: "fido-pin-2".into(),
                session_id: "sftp-1".into(),
                kind: FidoPromptKind::Pin,
                title: None,
                message: None,
                key_name: Some("yubikey-5".into()),
                notification_only: false,
                reason: FidoRecoveryReason::Failed,
                allow_password_fallback: false,
                respond: tx,
            },
        );
        assert!(state.visible_modal().is_some());
        state.apply(SftpAction::CloseModal);
        assert_eq!(rx.try_recv().unwrap(), None);
        assert!(state.visible_modal().is_none());

        // 3. Recovery prompt returns "retry" on confirm and "fallback" when explicitly requested
        let (tx, rx) = async_channel::bounded(1);
        state.request_credentials(
            SftpPaneSide::Right,
            "fixture".into(),
            AuthPrompt::FidoPrompt {
                request_id: "fido-rec-1".into(),
                session_id: "sftp-1".into(),
                kind: FidoPromptKind::Recovery,
                title: None,
                message: None,
                key_name: None,
                notification_only: false,
                reason: FidoRecoveryReason::PinFailed,
                allow_password_fallback: true,
                respond: tx,
            },
        );
        let Some(SftpModalState::Credentials { request, title, fields, .. }) = state.visible_modal() else {
            panic!("expected FIDO recovery modal");
        };
        assert_eq!(title, "Security Key PIN Failed");
        assert!(fields.is_empty());
        let request = *request;
        state.apply(SftpAction::AnswerCredentials {
            request,
            values: Answers(Some(Vec::new())),
        });
        assert_eq!(rx.try_recv().unwrap().as_deref(), Some("retry"));

        // 4. Dropped receiver marks FidoPrompt as closed
        let (tx, rx) = async_channel::bounded(1);
        drop(rx);
        let closed_prompt = AuthPrompt::FidoPrompt {
            request_id: "fido-closed".into(),
            session_id: "sftp-1".into(),
            kind: FidoPromptKind::Pin,
            title: None,
            message: None,
            key_name: None,
            notification_only: false,
            reason: FidoRecoveryReason::Failed,
            allow_password_fallback: false,
            respond: tx,
        };
        assert!(super::closed(&closed_prompt));
    }
}
