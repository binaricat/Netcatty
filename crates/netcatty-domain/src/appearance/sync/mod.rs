//! Verbatim port of official appearance state, sync, store, scheduler, chrome-theme,
//! and `.itermcolors` parser modules:
//! - `application/state/appearanceSync.ts` + `customAccentSync.ts`
//! - `application/state/appearanceChromeStore.ts`
//! - `application/state/customThemeStore.ts`
//! - `application/state/activeChromeThemeSync.ts` + `application/app/activeChromeTheme.ts`
//! - `components/terminal/terminalThemeScheduler.ts`
//! - `components/terminalTopTabsTheme.ts`
//! - `infrastructure/parsers/itermcolorsParser.ts`

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::runtime::{ResolvedAppearance, TerminalAppearanceHostScope};
use super::terminal_appearance::{
    apply_custom_accent_to_terminal_theme, parse_hsl_token, resolve_host_terminal_theme_id,
    AccentModeKind, TerminalTheme, TerminalThemeColors, TerminalThemeType,
};
use crate::models::Host;
use crate::workspace::{collect_session_ids, Workspace, WorkspaceViewMode};

// ---------------------------------------------------------------------------
// Storage keys (`infrastructure/config/storageKeys.ts`)
// ---------------------------------------------------------------------------


mod storage_and_prefs;
mod custom_themes;

pub use storage_and_prefs::*;
pub use custom_themes::*;
#[allow(unused_imports)]
use self::{storage_and_prefs::*, custom_themes::*};
