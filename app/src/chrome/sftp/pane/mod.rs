//! Single SFTP pane renderer: top-left 12x12 focus triangle, 32px multi-tab bar,
//! 36px toolbar + editable breadcrumb path bar, inline filter bar, sortable
//! multi-column list/tree file table, 36px status footer, and pane popovers.

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_forms::NcInputSize;
use netcatty_ui::prelude::{
    NcBadge, NcBadgeVariant, NcButton, NcButtonSize, NcButtonVariant, NcPopover,
    RADIUS_MD, RADIUS_SM,
};

use crate::chrome::protocol_visuals::{EMERALD_400, SKY_400};
use crate::chrome::sftp::SftpBoundInput;
use crate::chrome::sftp::host_picker::render_host_picker;
use crate::chrome::sftp::column_layout::{ColumnWidths, SftpColumnKey};
use crate::chrome::sftp::connected_hosts::{SftpConnectedHostEntry, sftp_host_endpoints_equal};
use crate::chrome::sftp::state::{
    HostPickerEntry, SFTP_COLUMN_HEADER_HEIGHT, SFTP_FOCUS_INDICATOR_SIZE, SFTP_TAB_BAR_HEIGHT,
    SFTP_TOOLBAR_HEIGHT, SFTP_TOOLBAR_ROW_HEIGHT, SFTP_TREE_INDENT_STEP, SFTP_TREE_ROW_HEIGHT,
    SftpAction, SftpEncoding, SftpEntryKind, SftpFileEntry, SftpListDensity, SftpPaneSide,
    SftpPaneState, SftpPopover, SftpSortField, SftpSortOrder, SftpSwitchTarget, SftpTabState,
    SftpViewMode, SftpVisibleRow, SftpWorkspaceState, format_byte_size,
    format_bytes, format_file_size, get_selected_transfer_sources, join_posix_path,
};
use crate::model::{HostEntry, HostProtocol};
use crate::theme::{MONO_FONT_FAMILY, NetcattyTokens};
use crate::ui_bridge::to_ui_tokens;


#[path = "../file_drag.rs"]
mod file_drag;
use file_drag::FileDrag;

#[path = "../sidebar_menu.rs"]
mod sidebar_menu;


mod toolbar;
mod tab_drag;
mod tab_accessibility;
mod tab_scroll;
mod controls;
mod path_and_columns;
mod file_body;
mod file_row;
mod popovers;
mod context_menu;
mod bookmarks;

pub use toolbar::render_sftp_pane;
pub(crate) use file_body::render_sidebar_browser;
#[allow(unused_imports)]
use self::{
    context_menu::*, file_body::*, file_row::*, path_and_columns::*, popovers::*, toolbar::*,
};

mod sidebar_popup;
pub(super) use sidebar_popup::sidebar_popup;
pub(super) use bookmarks::selected_icon;
