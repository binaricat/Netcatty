//! Fail-closed reversible model privacy boundary ported 1:1 from
//! `infrastructure/ai/harness/modelPrivacy.ts` (`06c-152`, `06c-153`, `06c-154`,
//! `06c-155`, `06c-156`, `06c-157`).

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use base64::Engine as _;
use parking_lot::Mutex;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};


use crate::ai::secret_redaction::set_reversible_model_privacy;
use crate::ai::tool_integrity::{ModelMessage, ModelMessageContent};

pub mod external;
mod fields;
mod policy;

pub use fields::*;
pub use policy::*;
#[allow(unused_imports)]
use self::{fields::*, policy::*};

#[cfg(test)]
#[path = "ai_model_privacy_tests.rs"]
mod ai_model_privacy_tests;
