//! Verbatim port of official `domain/terminalAppearance.ts`.
//!
//! Pure domain types and helpers for host/session appearance overrides,
//! UI-theme <-> terminal-theme follow-app mappings (124 built-in pairs),
//! manual per-mode resolution, custom accent HSL -> hex conversion, and
//! terminal host update merging.

use serde::{Deserialize, Serialize};

use crate::models::Host;


mod types_and_catalog;
mod resolution;

pub use types_and_catalog::*;
pub use resolution::*;
#[allow(unused_imports)]
use self::{types_and_catalog::*, resolution::*};

#[cfg(test)]
#[path = "terminal_appearance_tests.rs"]
mod terminal_appearance_tests;
