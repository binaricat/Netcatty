//! Chromium/Electron `safeStorage` `enc:v1:` credential placeholder detection,
//! connection-boundary sanitization, pre-upload sync guards, recovery stripping,
//! and pre-merge poisoned-secret healing.
//!
//! Direct port of `../netcatty/domain/credentials.ts`.

use std::collections::HashMap;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;

use crate::models::{KeySource, SyncPayload};


mod identity_and_ssh;
mod key_detection;
mod known_hosts_and_proxy;

pub use identity_and_ssh::*;
pub use key_detection::*;
pub use known_hosts_and_proxy::*;
#[allow(unused_imports)]
use self::{identity_and_ssh::*, key_detection::*, known_hosts_and_proxy::*};

#[cfg(test)]
#[path = "credentials_tests.rs"]
mod credentials_tests;
