//! The credentials selected for one SSH authentication attempt.
use crate::models::SshKey;

#[derive(Clone, PartialEq, Eq)]
pub enum LoginCredential {
    Password(String),
    Key(Box<SshKey>),
}
impl std::fmt::Debug for LoginCredential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Password(_) => "Password",
            Self::Key(_) => "Key",
        })
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshLogin {
    pub username: String,
    pub credential: LoginCredential,
    pub remember: bool,
}
impl SshLogin {
    pub fn password(username: String, password: String, remember: bool) -> Self {
        Self {
            username,
            credential: LoginCredential::Password(password),
            remember,
        }
    }
}


#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LoginPromptReason {
    #[default]
    Missing,
    Rejected,
    Unavailable,
}
