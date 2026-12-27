mod protocol_config;
pub(super) mod work_surface;

use super::*;
use crate::chrome::vault::aside::*;
use netcatty_domain::models::{
    Host, HostAuthMethod, HostChainConfig, HostTotpConfig,
    ProxyConfig, ProxyType, RdpResolutionMode, RdpSecurityMode,
};
use std::collections::BTreeMap;

pub(super) struct HostFormInitial {
    queue_baseline: netcatty_domain::host_connect_scripts::QueueBaseline,
    pub(super) draft: HostAsideInteractiveState,
    _input_subscriptions: Vec<Subscription>,
    legacy_telnet_primary: bool,
    ssh_port_on_open: String,
    inherited_telnet_password: bool,
    icon: HostIconPickerState,
    brand: String,
    pub(super) detected_distro: &'static str,
    password: String,
    text: BTreeMap<&'static str, String>,
}
// HostDetailsPanel and SerialHostDetailsPanel both use JavaScript String.trim().
fn optional_notes(value: &str) -> Option<String> {
    let value = crate::chrome::vault::notes::trim_note_field(value);
    (!value.is_empty()).then(|| value.to_owned())
}

fn optional(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}
fn parse_num<T: std::str::FromStr>(value: &str, key: &str) -> Result<Option<T>, String> {
    if value.trim().is_empty() {
        Ok(None)
    } else {
        value
            .trim()
            .parse()
            .map(Some)
            .map_err(|_| format!("Invalid value for {key}"))
    }
}

mod providers;
mod hydrate;
mod save;
mod serial_local;

#[cfg(test)]
#[path = "host_form/host_form_tests.rs"]
mod host_form_tests;

#[cfg(all(test,feature="ui-tests"))]
mod icon_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod script_queue_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod proxy_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod login_method_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod authenticator_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod plugin_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod group_picker_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod protocol_desktop_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod encoding_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod font_size_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod algorithm_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod keepalive_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod help_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod escape_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod help_focus_tests;

#[cfg(all(test, feature = "ui-tests", unix))]
mod local_startup_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod inheritance_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod notes_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod protocol_hint_tests;
