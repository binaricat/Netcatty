//! File transfers reserve the live terminal stream while protocol frames are in flight.
pub(crate) mod download;
pub(crate) mod ymodem;
#[cfg(test)]
mod transmission_tests;
use super::*;
use anyhow::{anyhow, bail, Context as _};
// Preserve the original libtest paths for existing app-only filters.
#[cfg(test)]
#[path = "../../../../crates/netcatty-upload-plan/src/lib.rs"]
mod plan;
use netcatty_upload_plan::{
    accepted_mode_restores, removal_targets, ModeRestore, RemoteConflictProbe,
};
pub(crate) use netcatty_upload_plan::{OverwriteAction, OverwriteDecision};
use std::path::{Path, PathBuf};
use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _};
use tokio::sync::{mpsc, oneshot, watch};
use zmodem2::{Action, Event, FileInfo, Position, Sender};


mod session;
mod transfer;

pub use session::*;
pub use transfer::*;
#[allow(unused_imports)]
use self::{session::*, transfer::*};

#[cfg(test)]
#[path = "upload/upload_tests.rs"]
mod upload_tests;
#[cfg(test)]
use upload_tests::send;
