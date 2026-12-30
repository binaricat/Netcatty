//! Self-contained transport DTOs and wire types aligned with `research/RUST-CONTRACTS.md`.
//!
//! Kept independent of `netcatty-domain` so `netcatty-transport` compiles and tests
//! in parallel while remaining straightforward to map from domain models in `app/`.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use bytes::Bytes;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;


mod core_types;
mod service_types;
mod elicitation;

pub use core_types::*;
pub use service_types::*;
#[allow(unused_imports)]
use self::{core_types::*, service_types::*};

#[cfg(test)]
#[path = "types_tests.rs"]
mod types_tests;
