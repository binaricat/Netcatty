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

    #[error("previous vault restore was interrupted")]
    InterruptedVaultApply,

    #[error("backup contains missing dependencies, protected placeholders or unsupported fields")]
    IncompleteBackup,

    #[cfg(target_os = "macos")]
    #[error("the previously linked profile is missing or incomplete")]
    MissingDesktopProfile,

    #[error("unsupported TOTP prompt rule")]
    UnsupportedTotpPrompt,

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
