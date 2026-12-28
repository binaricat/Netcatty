//! Pure domain rules for System Manager side panel tabs, process states, and container states.
//!
//! 1:1 port of official:
//! - `domain/systemManager/processState.ts`
//! - `domain/systemManager/containerState.ts`
//! - `domain/systemManager/systemTarget.ts`

use netcatty_transport::system_manager::ExtendedSystemCapabilities;

use super::super::state::SystemManagerTab;

// ---------------------------------------------------------------------------
// Process State (`domain/systemManager/processState.ts`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessFlags {
    pub is_stopped: bool,
    pub is_zombie: bool,
    pub is_running: bool,
    pub is_sleeping: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemStatusTone {
    Success,
    Warning,
    Muted,
}

/// Classify a process `stat` string (`R`, `R+`, `Rl`, `RN`, `S`, `Sl`, `D`, `T`, `Z`, etc.).
pub fn get_process_flags(stat: &str) -> ProcessFlags {
    let is_zombie = stat.bytes().any(|b| b.eq_ignore_ascii_case(&b'z'));
    let is_stopped = stat.bytes().any(|b| b.eq_ignore_ascii_case(&b't'));
    let is_running = stat.bytes().any(|b| b.eq_ignore_ascii_case(&b'r'));
    let is_sleeping = stat
        .bytes()
        .any(|b| b.eq_ignore_ascii_case(&b's') || b.eq_ignore_ascii_case(&b'd'))
        && !is_stopped
        && !is_zombie;
    ProcessFlags {
        is_stopped,
        is_zombie,
        is_running,
        is_sleeping,
    }
}

pub fn is_process_running(stat: &str) -> bool {
    get_process_flags(stat).is_running
}

pub fn get_process_tone(stat: &str) -> SystemStatusTone {
    let flags = get_process_flags(stat);
    if flags.is_zombie {
        SystemStatusTone::Muted
    } else if flags.is_stopped {
        SystemStatusTone::Warning
    } else if flags.is_running {
        SystemStatusTone::Success
    } else {
        SystemStatusTone::Muted
    }
}

pub fn get_process_status_label_key(stat: &str) -> &'static str {
    let flags = get_process_flags(stat);
    if flags.is_zombie {
        "systemManager.processes.state.zombie"
    } else if flags.is_stopped {
        "systemManager.processes.state.stopped"
    } else if flags.is_running {
        "systemManager.processes.state.running"
    } else {
        "systemManager.processes.state.sleeping"
    }
}

pub fn format_kb(kb: u64) -> String {
    let (unit, suffix) = if kb >= 1024 * 1024 {
        (1024 * 1024, "GB")
    } else if kb >= 1024 {
        (1024, "MB")
    } else {
        return format!("{kb} KB");
    };
    let tenths = (u128::from(kb) * 10 + unit / 2) / unit;
    format!("{}.{:01} {suffix}", tenths / 10, tenths % 10)
}

// ---------------------------------------------------------------------------
// Container State (`domain/systemManager/containerState.ts`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContainerFlags {
    pub is_running: bool,
    pub is_paused: bool,
}

/// Paused must win over `/up/i` ("Up 5 minutes (Paused)"), and machine-readable `state`
/// is checked alongside human-readable `status`.
pub fn get_container_flags(state: &str, status: &str) -> ContainerFlags {
    let status_lower = status.to_ascii_lowercase();
    let is_paused = state.eq_ignore_ascii_case("paused") || status_lower.contains("paused");
    let is_running = !is_paused
        && (state.eq_ignore_ascii_case("running") || status_lower.contains("up"));
    ContainerFlags {
        is_running,
        is_paused,
    }
}

pub fn get_container_tone(state: &str, status: &str) -> SystemStatusTone {
    let flags = get_container_flags(state, status);
    if flags.is_paused {
        SystemStatusTone::Warning
    } else if flags.is_running {
        SystemStatusTone::Success
    } else {
        SystemStatusTone::Muted
    }
}

// ---------------------------------------------------------------------------
// System Target & Detect-First Tab Visibility (`domain/systemManager/systemTarget.ts`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SystemHostHint {
    pub device_type: Option<String>,
    pub distro: Option<String>,
    pub os: Option<String>,
}

fn is_network_distro(distro: Option<&str>) -> bool {
    let Some(raw) = distro else {
        return false;
    };
    let lower = raw.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "network-device"
            | "cisco"
            | "juniper"
            | "mikrotik"
            | "routeros"
            | "huawei"
            | "arista"
            | "fortinet"
            | "fortios"
            | "paloalto"
            | "ubiquiti"
            | "unifi"
            | "edgeos"
            | "vyos"
            | "openwrt"
            | "pfsense"
            | "opnsense"
            | "f5"
            | "h3c"
            | "ruijie"
    )
}

fn resolve_hint_os(host: Option<&SystemHostHint>) -> Option<&'static str> {
    let host = host?;
    if let Some(os) = host.os.as_deref() {
        let lower = os.trim().to_ascii_lowercase();
        if lower == "linux" {
            return Some("linux");
        }
        if lower == "macos" || lower == "darwin" {
            return Some("macos");
        }
        if lower == "windows" || lower == "win32" {
            return Some("windows");
        }
    }
    if let Some(distro) = host.distro.as_deref() {
        let lower = distro.trim().to_ascii_lowercase();
        if lower.is_empty() || is_network_distro(Some(&lower)) {
            return None;
        }
        if lower == "macos" || lower == "darwin" || lower == "apple" {
            return Some("macos");
        }
        if lower.starts_with("win") {
            return Some("windows");
        }
        return Some("linux");
    }
    None
}

pub fn is_network_device_target(host: Option<&SystemHostHint>) -> bool {
    if let Some(h) = host {
        if h.device_type
            .as_deref()
            .is_some_and(|d| d.eq_ignore_ascii_case("network"))
        {
            return true;
        }
        if is_network_distro(h.distro.as_deref()) {
            return true;
        }
    }
    false
}

pub fn is_definite_linux_target(
    host: Option<&SystemHostHint>,
    capabilities: Option<&ExtendedSystemCapabilities>,
) -> bool {
    if let Some(os) = capabilities
        .map(|c| c.target_os.as_str())
        .filter(|os| !os.is_empty() && *os != "unknown")
    {
        return os == "linux";
    }
    if is_network_device_target(host) {
        return false;
    }
    resolve_hint_os(host) == Some("linux")
}

pub fn should_show_processes_tab(
    host: Option<&SystemHostHint>,
    capabilities: Option<&ExtendedSystemCapabilities>,
) -> bool {
    if is_network_device_target(host) {
        return matches!(
            capabilities.map(|c| c.target_os.as_str()),
            Some("linux" | "darwin" | "win32")
        );
    }
    true
}

pub fn should_show_tmux_tab(
    host: Option<&SystemHostHint>,
    capabilities: Option<&ExtendedSystemCapabilities>,
) -> bool {
    if is_network_device_target(host) {
        return capabilities.is_some_and(|c| c.has_tmux);
    }
    if is_definite_linux_target(host, capabilities) {
        return true;
    }
    if capabilities.is_some_and(|c| c.target_os == "darwin") {
        return true;
    }
    resolve_hint_os(host) == Some("macos")
}

pub fn has_container_source(capabilities: Option<&ExtendedSystemCapabilities>) -> bool {
    capabilities.is_some_and(|c| c.has_docker || c.has_podman || c.has_nerdctl || c.has_kubectl)
}

pub fn should_show_docker_tab(
    host: Option<&SystemHostHint>,
    capabilities: Option<&ExtendedSystemCapabilities>,
) -> bool {
    if has_container_source(capabilities) {
        return true;
    }
    if is_network_device_target(host) {
        return false;
    }
    is_definite_linux_target(host, capabilities)
}

pub fn should_show_gpu_tab(capabilities: Option<&ExtendedSystemCapabilities>) -> bool {
    capabilities.is_some_and(|c| c.has_nvidia_smi || c.has_npu_smi)
}

pub fn should_show_ports_tab(capabilities: Option<&ExtendedSystemCapabilities>) -> bool {
    capabilities.is_some_and(|c| c.has_ss || c.has_netstat || c.has_lsof)
}

pub fn allow_system_manager_mutations(host: Option<&SystemHostHint>) -> bool {
    !is_network_device_target(host)
}

pub fn should_show_services_tab(capabilities: Option<&ExtendedSystemCapabilities>) -> bool {
    capabilities.is_some_and(|c| c.has_systemctl)
}

pub fn should_collect_server_stats(
    host: Option<&SystemHostHint>,
    capabilities: Option<&ExtendedSystemCapabilities>,
) -> bool {
    if is_network_device_target(host) {
        return false;
    }
    if let Some(os) = capabilities
        .map(|c| c.target_os.as_str())
        .filter(|os| !os.is_empty() && *os != "unknown")
    {
        return os == "linux" || os == "darwin";
    }
    matches!(resolve_hint_os(host), Some("linux" | "macos"))
}

pub fn build_system_manager_tabs(
    host: Option<&SystemHostHint>,
    capabilities: Option<&ExtendedSystemCapabilities>,
) -> Vec<SystemManagerTab> {
    let mut tabs = vec![SystemManagerTab::Overview];
    if should_show_processes_tab(host, capabilities) {
        tabs.push(SystemManagerTab::Processes);
    }
    if should_show_ports_tab(capabilities) {
        tabs.push(SystemManagerTab::Ports);
    }
    if should_show_services_tab(capabilities) {
        tabs.push(SystemManagerTab::Services);
    }
    if should_show_tmux_tab(host, capabilities) {
        tabs.push(SystemManagerTab::Tmux);
    }
    if should_show_docker_tab(host, capabilities) {
        tabs.push(SystemManagerTab::Docker);
    }
    if should_show_gpu_tab(capabilities) {
        tabs.push(SystemManagerTab::Gpu);
    }
    tabs
}

#[cfg(test)]
/// Interactive command popup launch descriptor matching Electron
/// `components/systemManager/openInteractiveTerminal.ts:29-57` (`sidepanel-779`, `sidepanel-780`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandPopupSourceSession {
    pub protocol: String,
    pub mosh_enabled: bool,
    pub et_enabled: bool,
    pub startup_command: String,
    pub reuse_connection_from_session_id: Option<String>,
}

#[cfg(test)]
/// Returns `true` if `parent_protocol` represents a direct reusable SSH session
/// (never reusing Mosh, Eternal Terminal, Telnet, Serial, or Local transports).
pub fn can_reuse_terminal_connection_for_popup(
    parent_protocol: Option<&str>,
    mosh_enabled: bool,
    et_enabled: bool,
) -> bool {
    if mosh_enabled || et_enabled {
        return false;
    }
    matches!(
        parent_protocol.map(str::trim).map(str::to_ascii_lowercase).as_deref(),
        None | Some("") | Some("ssh")
    )
}

#[cfg(test)]
/// Build the source-session config for a System Manager interactive command popup:
/// forces `protocol = "ssh"`, `mosh_enabled = false`, `et_enabled = false` for
/// SSH/Mosh/ET/undefined parents so Docker/K8s/Tmux popups always open cleanly
/// over SSH even when launched from a Mosh or ET terminal, and sets
/// `reuse_connection_from_session_id` only when the parent SSH connection can be reused.
pub fn build_command_popup_source_session(
    parent_session_id: &str,
    parent_protocol: Option<&str>,
    parent_mosh_enabled: bool,
    parent_et_enabled: bool,
    startup_command: impl Into<String>,
) -> CommandPopupSourceSession {
    let normalized = parent_protocol
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let is_remote_shell = normalized.is_empty()
        || matches!(normalized.as_str(), "ssh" | "mosh" | "et" | "eternalterminal");
    let protocol = if is_remote_shell {
        "ssh".to_string()
    } else {
        normalized
    };
    let reuse = can_reuse_terminal_connection_for_popup(
        parent_protocol,
        parent_mosh_enabled,
        parent_et_enabled,
    ) && !parent_session_id.trim().is_empty();

    CommandPopupSourceSession {
        protocol,
        mosh_enabled: false,
        et_enabled: false,
        startup_command: startup_command.into(),
        reuse_connection_from_session_id: reuse.then(|| parent_session_id.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linux_caps() -> ExtendedSystemCapabilities {
        ExtendedSystemCapabilities {
            target_os: "linux".into(),
            has_tmux: true,
            has_docker: true,
            has_podman: false,
            has_nerdctl: false,
            has_kubectl: false,
            has_nvidia_smi: false,
            has_npu_smi: false,
            has_ss: true,
            has_netstat: false,
            has_lsof: false,
            has_systemctl: true,
            distro: Some("ubuntu".into()),
            probed_at: 0,
        }
    }

    #[test]
    fn process_flags_handle_compound_stat_codes_and_precedence() {
        for stat in ["R", "R+", "Rl", "RN", "r+"] {
            let f = get_process_flags(stat);
            assert!(f.is_running, "stat {stat} should be running");
            assert!(!f.is_stopped && !f.is_zombie);
            assert_eq!(get_process_tone(stat), SystemStatusTone::Success);
            assert_eq!(
                get_process_status_label_key(stat),
                "systemManager.processes.state.running"
            );
        }

        let stopped = get_process_flags("Tl");
        assert!(stopped.is_stopped);
        assert!(!stopped.is_sleeping);
        assert_eq!(get_process_tone("T+"), SystemStatusTone::Warning);
        assert_eq!(
            get_process_status_label_key("T"),
            "systemManager.processes.state.stopped"
        );

        let zombie = get_process_flags("Z+");
        assert!(zombie.is_zombie);
        assert!(!zombie.is_sleeping);
        assert_eq!(get_process_tone("Z"), SystemStatusTone::Muted);
        assert_eq!(
            get_process_status_label_key("Z"),
            "systemManager.processes.state.zombie"
        );

        let sleeping = get_process_flags("Ssl");
        assert!(sleeping.is_sleeping);
        assert!(!sleeping.is_running);
        assert_eq!(
            get_process_status_label_key("Ds"),
            "systemManager.processes.state.sleeping"
        );
    }

    #[test]
    fn container_flags_prefer_paused_over_up_status() {
        let paused = get_container_flags("paused", "Up 5 minutes (Paused)");
        assert!(paused.is_paused);
        assert!(!paused.is_running);
        assert_eq!(
            get_container_tone("paused", "Up 5 minutes (Paused)"),
            SystemStatusTone::Warning
        );

        let paused_by_text = get_container_flags("", "Up 10m (Paused)");
        assert!(paused_by_text.is_paused);
        assert!(!paused_by_text.is_running);

        let running = get_container_flags("running", "Up 2 hours");
        assert!(running.is_running);
        assert!(!running.is_paused);
        assert_eq!(
            get_container_tone("running", "Up 2 hours"),
            SystemStatusTone::Success
        );

        let stopped = get_container_flags("exited", "Exited (0) 3 minutes ago");
        assert!(!stopped.is_running && !stopped.is_paused);
        assert_eq!(
            get_container_tone("exited", "Exited (0)"),
            SystemStatusTone::Muted
        );
    }

    #[test]
    fn detect_first_tab_visibility_matches_official_rules() {
        // Bare unknown host before probe: only Overview + Processes.
        let before_probe = build_system_manager_tabs(None, None);
        assert_eq!(
            before_probe,
            vec![SystemManagerTab::Overview, SystemManagerTab::Processes]
        );

        // Linux with ss + systemctl + tmux + docker, no GPU:
        let caps = linux_caps();
        assert_eq!(
            build_system_manager_tabs(None, Some(&caps)),
            vec![
                SystemManagerTab::Overview,
                SystemManagerTab::Processes,
                SystemManagerTab::Ports,
                SystemManagerTab::Services,
                SystemManagerTab::Tmux,
                SystemManagerTab::Docker,
            ]
        );
        assert!(!should_show_gpu_tab(Some(&caps)));

        // GPU tab appears on either nvidia-smi or npu-smi.
        let mut with_npu = caps.clone();
        with_npu.has_npu_smi = true;
        assert!(should_show_gpu_tab(Some(&with_npu)));
        assert!(build_system_manager_tabs(None, Some(&with_npu)).contains(&SystemManagerTab::Gpu));

        // macOS without systemctl or docker: Overview, Processes, Ports (lsof), Tmux.
        let mac_caps = ExtendedSystemCapabilities {
            target_os: "darwin".into(),
            has_lsof: true,
            ..Default::default()
        };
        assert_eq!(
            build_system_manager_tabs(None, Some(&mac_caps)),
            vec![
                SystemManagerTab::Overview,
                SystemManagerTab::Processes,
                SystemManagerTab::Ports,
                SystemManagerTab::Tmux,
            ]
        );
        assert!(should_collect_server_stats(None, Some(&mac_caps)));

        // Network appliance: mutations disabled, no stats, tabs strictly detect-first.
        let router = SystemHostHint {
            device_type: Some("network".into()),
            distro: Some("cisco".into()),
            os: None,
        };
        assert!(!allow_system_manager_mutations(Some(&router)));
        assert!(!should_collect_server_stats(Some(&router), None));
        assert_eq!(
            build_system_manager_tabs(Some(&router), None),
            vec![SystemManagerTab::Overview]
        );
    }

    #[::core::prelude::v1::test]
    fn command_popup_source_session_forces_ssh_for_mosh_and_et_and_reuses_ssh() {
        let ssh = build_command_popup_source_session(
            "sess-ssh-1",
            Some("ssh"),
            false,
            false,
            "docker logs -f api",
        );
        assert_eq!(ssh.protocol, "ssh");
        assert!(!ssh.mosh_enabled);
        assert!(!ssh.et_enabled);
        assert_eq!(
            ssh.reuse_connection_from_session_id.as_deref(),
            Some("sess-ssh-1")
        );

        let mosh = build_command_popup_source_session(
            "sess-mosh-1",
            Some("mosh"),
            true,
            false,
            "tmux attach -t dev",
        );
        assert_eq!(mosh.protocol, "ssh");
        assert!(!mosh.mosh_enabled);
        assert!(!mosh.et_enabled);
        assert_eq!(mosh.reuse_connection_from_session_id, None);

        let et = build_command_popup_source_session(
            "sess-et-1",
            Some("et"),
            false,
            true,
            "kubectl logs pod-a",
        );
        assert_eq!(et.protocol, "ssh");
        assert!(!et.mosh_enabled);
        assert!(!et.et_enabled);
        assert_eq!(et.reuse_connection_from_session_id, None);

        let local = build_command_popup_source_session(
            "sess-local-1",
            Some("local"),
            false,
            false,
            "htop",
        );
        assert_eq!(local.protocol, "local");
        assert_eq!(local.reuse_connection_from_session_id, None);
    }
}
