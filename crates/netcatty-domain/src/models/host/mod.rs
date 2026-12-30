//! Host, GroupConfig, Proxy, Protocol, Icon, and connection-related wire models.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{EntityId, TimestampMs};


mod icon;
pub(crate) use icon::discard_invalid_icon_values;
mod protocol_types;
mod host_and_group;

pub use protocol_types::*;
pub use host_and_group::*;
#[allow(unused_imports)]
use self::{protocol_types::*, host_and_group::*};
