//! System Manager side-panel tool (`components/systemManager/*.tsx` 1:1 parity):
//! Exact 7 official tabs (`Overview`, `Processes`, `Ports`, `Services`, `Tmux`, `Docker`, `GPU`),
//! with Kubernetes pods integrated as a Container Runtime inside the `Docker` tab matching
//! `DockerManagerTab.tsx` + `KubernetesPodsPanel.tsx`.

pub(crate) mod tab_layout;
mod confirm_dialog;
mod container_picker;
mod container_rows;
mod images;
mod list_row;
mod overview;
mod poll_list;
mod port_dialog;
mod process_viewport;
use list_row::{list_action, list_badge, list_row, process_detail};
pub(crate) mod domain;
pub(crate) mod gpu_badge;
pub(crate) mod polling;
pub(crate) mod port_forward_quick;
#[cfg(test)]
pub(crate) mod process_cache;
pub(crate) mod telemetry;
#[cfg(all(test, feature = "ui-tests"))]
mod tests;
mod tmux_prompts;
mod tmux_view;
use tmux_view::render_tmux_tab;
use std::cmp::Ordering;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_forms::{NcInput, NcInputSize};
use netcatty_ui::prelude::{NcPopover, RADIUS_MD, RADIUS_SM};

use crate::chrome::protocol_visuals::{AMBER_500, EMERALD_500, ROSE_500};
use crate::theme::{MONO_FONT_FAMILY, NetcattyTokens};
use crate::ui_bridge::{UiInputRegistry, to_ui_tokens};


use super::ai_chat::SidePanelDispatcher;
use super::state::{
    DockerFilter, DockerRuntimeKind, DockerSubTab, PortsFilter, ProcessFilter, ProcessRow,
    ProcessSortField, ServicesFilter, SidePanelAction, SystemConfirmAction,
    SystemDockerContainerOp, SystemKubePodOp, SystemManagerPanelState, SystemManagerTab,
    SystemSessionState,
};

mod panel_shell;
mod controls;
mod processes_ports_services;
mod containers_view;
mod gpu_view;

pub use panel_shell::render_system_manager_panel;
pub(crate) use panel_shell::{container_matches, system_filter_query, visible_system_tabs};
#[allow(unused_imports)]
use self::{
    containers_view::*, controls::*, gpu_view::*, panel_shell::*, processes_ports_services::*,
};

#[cfg(test)]
#[path = "system_manager/process_order_tests.rs"]
mod process_order_tests;
