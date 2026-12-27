//! Official Vault host collection renderer (`VaultHostListSection.tsx`,
//! `VaultHostCard.tsx`, `HostTreeView.tsx`, `VaultTreeRow.tsx`).
//!
//! Supports all three official rendering modes:
//! - `Grid` (default): 68px `.soft-card` group & host cards with 44x44 `AvatarSize::Lg`
//! - `List`: 56px vertical group & host rows with 44x44 `AvatarSize::Lg`
//! - `Tree`: official `HostTreeView` with Expand All / Collapse All bar and 40px rows
//!   using `AvatarSize::Tree` (`24x24`, `rounded-[6px]`, `14px` icon).

use std::collections::{BTreeMap, HashMap, HashSet};

use netcatty_domain::collation::{compare, compare_host_addresses};
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::chrome::distro_avatar::{
    AvatarSize, HostAvatarOverride, render_host_distro_badge_with_override,
};
use crate::chrome::protocol_visuals::render_protocol_badge;
use crate::chrome::vault::{VaultAction, VaultListItem};
use super::host_drag::{self, DropTarget};
use netcatty_ui::card::vault_item_surface;
use super::host_viewport::{HostViewport, Section};
use crate::model::{
    HostEntry, HostGroup, HostProtocol, VAULT_GRID_CARD_HEIGHT, VAULT_LIST_ROW_HEIGHT,
    VAULT_TREE_ROW_HEIGHT, VaultSortMode, VaultViewMode,
};
use crate::theme::{MONO_FONT_FAMILY, NetcattyTokens, ResolvedThemeMode};


mod indicators;
mod collection_view;
mod card_view;
mod tree_view;

pub use collection_view::{HostCardMeta, VAULT_GRID_CARD_RADIUS, VAULT_LIST_ROW_RADIUS, compute_grid_columns, render_vault_host_collection};
pub(super) use collection_view::VAULT_HOST_GRID_MIN_CARD_WIDTH;
pub(crate) use tree_view::tree_host_row_left_padding;
#[allow(unused_imports)]
use self::{card_view::*, collection_view::*, tree_view::*};

#[cfg(test)]
#[path = "host_collection_tests.rs"]
mod host_collection_tests;
mod navigation;

#[cfg(all(test, feature = "ui-tests"))]
mod host_indicators_tests;
