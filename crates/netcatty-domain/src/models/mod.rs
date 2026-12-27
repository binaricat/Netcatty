//! Wire-compatible domain models matching official Netcatty (`../netcatty/domain/models/*`).

pub mod host;
pub mod settings;
pub mod sync;
pub mod vault;

pub use host::*;
pub use settings::*;
pub use sync::*;
pub use vault::*;

/// Stable string entity identifier (UUID v4 or legacy string id).
pub type EntityId = String;

/// Unix epoch timestamp in milliseconds (matches JavaScript `Date.now()`).
pub type TimestampMs = i64;
