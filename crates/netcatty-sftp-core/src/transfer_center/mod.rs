//! SFTP conflict resolution rules, delete-confirmation display derivation,
//! 10 MB built-in editor guard, transfer center persistence/recovery/scheduling,
//! and active destination path conflict reservation.
//!
//! 1:1 Rust port of official Netcatty modules:
//! - `domain/sftpConflict.ts` + `components/sftp/SftpConflictDialog.tsx`
//! - `components/sftp/SftpPaneDialogs.tsx` (delete target display derivation)
//! - `components/sftp/sftpEditorFileLimits.ts`
//! - `domain/sftpTransferCenter.ts`
//! - `domain/sftpTransferConflicts.ts`

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value, json};

use crate::path::parent_posix_path;

// ---------------------------------------------------------------------------
// 1. Built-in Editor 10 MB Pre-Read Limit (`sftpEditorFileLimits.ts`)
// ---------------------------------------------------------------------------


mod directory_checkpoint;
pub use directory_checkpoint::DirectoryCheckpoint;
mod queue;
mod recovery_and_rules;

pub use queue::*;
pub use recovery_and_rules::*;
#[allow(unused_imports)]
use self::{queue::*, recovery_and_rules::*};

#[cfg(test)]
#[path = "transfer_center_tests.rs"]
mod transfer_center_tests;
