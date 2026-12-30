//! Typed error definitions for `netcatty-domain`.

use thiserror::Error;

/// Domain-level error covering persistence, cryptography, validation, and imports.
#[derive(Debug, Error)]
pub enum DomainError {
    #[error("storage error: {0}")]
    Storage(String),

    #[error("crypto error: {0}")]
    Crypto(String),

    #[error("invalid password or tampered ciphertext")]
    DecryptionFailed,

    #[error("Saved WebDAV credentials require HTTPS or loopback HTTP. Reconnect to WebDAV.")]
    SavedWebDavRequiresHttps,

    #[error("Saved credentials are missing or unavailable. Reconnect to the provider.")]
    SavedCredentialsUnavailable,

    #[error("previous vault restore was interrupted")]
    InterruptedVaultApply,

    #[error("sync stopped")]
    SyncStopped,

    #[error("sync blocked: {0}")]
    SyncBlocked(String),

    #[error("parse/import error: {0}")]
    Import(String),

    #[error("validation error: {0}")]
    Validation(String),

    #[error("secret store error: {0}")]
    SecretStore(String),

    #[error("totp error: {0}")]
    Totp(String),
}
