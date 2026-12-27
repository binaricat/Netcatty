//! Live Overview & GPU telemetry parsers, formatters, rolling history, and per-attempt store.
//!
//! 1:1 port of official:
//! - `domain/monitorFormatting.ts`
//! - `domain/systemDiskUsage.ts`
//! - `electron/bridges/sshBridge/monitorDiskIo.cjs`
//! - `electron/bridges/sshBridge/sessionOps.cjs` (`getServerStats` parser)
//! - `components/systemManager/GpuManagerTab.tsx` (rolling history + formatters)

use std::collections::{BTreeMap, HashMap};

use gpui_kit::{App, Global};
use netcatty_transport::system_manager::{
    AcceleratorDeviceInfo, AcceleratorProcessInfo, AcceleratorSnapshot,
};

use super::super::state::{SystemManagerPanelState, SystemManagerTab};


mod metrics;
mod parsers;

pub use metrics::*;
pub use parsers::*;
#[allow(unused_imports)]
use self::{metrics::*, parsers::*};

#[cfg(test)]
#[path = "telemetry_tests.rs"]
mod telemetry_tests;
