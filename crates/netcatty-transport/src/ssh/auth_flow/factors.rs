//! SSH authentication progress. A challenge round is not a completed factor.
//! Keep method availability separate from which secrets can be offered again.
use super::{AuthResult, AuthStep};
use russh::{MethodKind, MethodSet};

#[derive(Default)]
pub(in crate::ssh) struct NextAuthFactor {
    pub(super) accepted: bool,
    pub(super) keyboard: bool,
    pub(super) password: bool,
    pub(super) publickey: bool,
    pub(super) totp_auto_blocked: bool,
    advertised: Option<MethodSet>,
    password_succeeded: bool,
    keyboard_succeeded: u8,
    keyboard_rejected: bool,
}

impl NextAuthFactor {
    /// Skip unavailable automatic attempts. A user may still choose another
    /// account or key through the interactive retry dialog.
    pub(super) fn permits(&self, step: &AuthStep, allow_login_retry: bool) -> bool {
        let method = match step {
            AuthStep::ConfiguredKey(_) | AuthStep::DefaultDiskKey(_) | AuthStep::SshAgent => {
                MethodKind::PublicKey
            }
            AuthStep::SavedPassword => MethodKind::Password,
            AuthStep::KeyboardInteractive => MethodKind::KeyboardInteractive,
            AuthStep::InteractivePasswordPrompt if allow_login_retry => return true,
            AuthStep::InteractivePasswordPrompt => MethodKind::Password,
        };
        self.advertised.as_ref().is_none_or(|m| m.contains(&method))
    }

    pub(in crate::ssh) fn observe(&mut self, result: &AuthResult) -> bool {
        if let AuthResult::Failure {
            remaining_methods,
            partial_success,
        } = result
        {
            self.update(remaining_methods, *partial_success);
        }
        result.success()
    }

    pub(super) fn lost_keyboard_after_password(&self, result: &AuthResult) -> bool {
        !self.accepted
            && !self.keyboard_rejected
            && self.permits(&AuthStep::SavedPassword, false)
            && self
                .advertised
                .as_ref()
                .is_some_and(|methods| methods.contains(&MethodKind::KeyboardInteractive))
            && matches!(result, AuthResult::Failure {
                remaining_methods,
                partial_success: false,
            } if !remaining_methods.contains(&MethodKind::KeyboardInteractive))
    }

    pub(super) fn observe_password(&mut self, result: &AuthResult) -> bool {
        if matches!(
            result,
            AuthResult::Failure {
                partial_success: true,
                ..
            }
        ) {
            self.password_succeeded = true;
        }
        self.observe(result)
    }

    pub(super) fn observe_ki_failure(
        &mut self,
        methods: &MethodSet,
        partial_success: bool,
    ) -> bool {
        if partial_success {
            self.keyboard_succeeded += 1;
        } else {
            self.keyboard_rejected = true;
        }
        self.update(methods, partial_success);
        partial_success
    }

    fn update(&mut self, methods: &MethodSet, partial_success: bool) {
        self.advertised = Some(methods.clone());
        self.accepted |= partial_success;
        if self.accepted {
            // sshAuthHelper.cjs allows one additional keyboard-interactive factor
            // after a successful one. A rejection ends that sequence.
            self.keyboard = !self.keyboard_rejected
                && self.keyboard_succeeded < 2
                && methods.contains(&MethodKind::KeyboardInteractive);
            self.password = !self.password_succeeded && methods.contains(&MethodKind::Password);
            self.publickey = methods.contains(&MethodKind::PublicKey);
        }
    }

    pub(super) fn skip_keyboard_password(&self) -> bool {
        // Public-key success alone may still be followed by the login password.
        self.password_succeeded || self.keyboard_succeeded != 0
    }
}

#[cfg(test)]
mod tests;
