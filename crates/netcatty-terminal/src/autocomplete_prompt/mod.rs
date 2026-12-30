//! Shell prompt detection, wrapped multi-row reconstruction, themed prompt
//! reconciliation, echo-lag query resolution, accept write framing, and
//! Enter history-recording guards.
//!
//! 1:1 Rust port of:
//! - `components/terminal/autocomplete/promptDetectorPatterns.ts` (`04e-093`)
//! - `components/terminal/autocomplete/promptDetector.ts` (`04e-096`, `04e-098`, `04e-099`, `04e-100`, `04e-102`, `04e-105`)
//! - `components/terminal/autocomplete/terminalAutocompletePrompt.ts` (`04e-086`, `04e-089`, `04e-090`)

use crate::prompt_security::is_sensitive_terminal_challenge;
use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;
use unicode_width::UnicodeWidthChar;


mod patterns_and_boundary;
mod alignment_and_record;

pub use patterns_and_boundary::*;
pub use alignment_and_record::*;
#[allow(unused_imports)]
use self::{patterns_and_boundary::*, alignment_and_record::*};

#[cfg(test)]
#[path = "autocomplete_prompt_tests.rs"]
mod autocomplete_prompt_tests;
