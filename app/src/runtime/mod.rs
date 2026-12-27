//! Live runtime adapters bridging `netcatty-domain`, `netcatty-transport`, and
//! `netcatty-terminal` with the GPUI shell & views.
//!
//! Submodules (`vault_runtime`, `sync_runtime`, `settings_runtime`, `terminal_runtime`,
//! `workspace_runtime`, `sftp_runtime`, `rdp_vnc_runtime`, `sidepanel_runtime`) are
//! wired here as Wave 3 authors complete them.

#[cfg(test)]
mod electron;

#[allow(dead_code)]
pub mod rdp_vnc_runtime;
#[allow(dead_code)]
pub mod settings_runtime;
pub(crate) mod app_update;
#[cfg(unix)]
pub(crate) mod mcp_clients;
#[cfg(unix)]
pub(crate) mod mcp_skill;
#[allow(dead_code)]
pub mod sftp_runtime;
#[allow(dead_code)]
pub mod plugin_host_views;
#[cfg(all(test, feature = "ui-tests", target_os = "macos"))]
pub(crate) mod plugin_test_memory;
pub mod sidepanel_runtime;
#[allow(dead_code)]
pub mod sync_runtime;
#[allow(dead_code)]
pub mod terminal_runtime;
#[allow(dead_code)]
pub mod vault_runtime;
#[allow(dead_code)]
pub mod workspace_runtime;

#[allow(unused_imports)]
use {
    async_channel as _, bytes as _, chrono as _, dirs as _, image as _, parking_lot as _,
    serde_json as _, tokio_util as _, uuid as _,
};

pub(crate) mod merge_fields;
pub mod command_history;

pub mod cloud_connections;

pub(crate) mod web_search;

pub(crate) mod local_shell;
pub(crate) mod local_stats;

pub(crate) mod serial_device;
pub mod crash_logs;
