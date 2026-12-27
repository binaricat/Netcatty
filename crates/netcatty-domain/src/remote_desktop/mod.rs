//! Pure Remote Desktop (RDP/VNC) domain helpers, `.rdp` file parser/generator,
//! and AI Computer Use action codec / high-risk chord & secret detectors.
//!
//! 1:1 port of official:
//! - `domain/remoteDesktop.ts`
//! - `domain/rdpFileParser.ts`
//! - `domain/remoteDesktopActionCodec.ts`

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::{
    BuiltInHostProtocol, Host, HostChainConfig, HostProtocol, Identity, IdentityAuthMethod,
    ProxyConfig, RdpConfig, RdpResolutionMode, RdpSecurityMode, VncConfig, VncScalingMode,
};


mod config_spec;
mod rdp_file;
mod input_actions;
mod audit;

pub use config_spec::*;
pub use rdp_file::*;
pub use input_actions::*;
pub use audit::*;
#[allow(unused_imports)]
use self::{audit::*, config_spec::*, input_actions::*, rdp_file::*};

#[cfg(test)]
#[path = "remote_desktop_tests.rs"]
mod remote_desktop_tests;
