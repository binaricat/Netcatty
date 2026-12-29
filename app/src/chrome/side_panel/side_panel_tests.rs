use super::*;

#[cfg(test)]
mod tests {
    use super::state::{AutoOpenSftpHost, AutoOpenSftpHostOptions, ResolveSessionAutoOpenInput};
    use super::state::{AiNoteArtifactPanelIntent, AiSidePanelToggleIntent, DEFAULT_SIDE_PANEL_HEIGHT, DEFAULT_SIDE_PANEL_WIDTH, SidePanelTabRemap, SidePanelToggleIntent, TERMINAL_SIDE_PANEL_MAX_HEIGHT, TERMINAL_SIDE_PANEL_MAX_WIDTH, TERMINAL_SIDE_PANEL_MIN_HEIGHT, TERMINAL_SIDE_PANEL_MIN_WIDTH, clamp_terminal_side_panel_height, clamp_terminal_side_panel_width, close_side_panel_pane_official, domain_tool_id, get_terminal_side_panel_available_height, get_terminal_side_panel_available_width, get_terminal_side_panel_max_height, get_terminal_side_panel_max_width, get_terminal_side_panel_shell_width, is_network_device_auto_open_target, move_side_panel_tab_map, move_side_panel_tab_set, normalize_terminal_side_panel_tab_order, remap_mounted_side_panel_tab_ids, remap_side_panel_tab_map, reorder_terminal_side_panel_tab, resize_side_panel_split, resolve_ai_note_artifact_panel_intent, resolve_ai_side_panel_toggle_intent, resolve_scripts_side_panel_shortcut_intent, resolve_session_side_panel_auto_open, resolve_terminal_side_panel_auto_open, should_auto_open_sftp_for_host, side_panel_layout_has_tool};
    use std::collections::HashSet;

    use super::state::{
        AiAgentKind, AiPermissionMode, AiToolApprovalStatus, HistoryScope, SidePanelAction, SidePanelDock, SidePanelPluginPage, SidePanelState, SidePanelTool, SplitDirection,
        SystemManagerTab, MAX_SIDE_PANEL_PANES, MAX_TERMINAL_FONT_SIZE, MIN_TERMINAL_FONT_SIZE, NOTES_QUICK_INSERTS,
    };

    #[test]
    fn split_respects_eight_pane_cap_and_assigns_unique_tools() {
        let mut state = SidePanelState::new();
        assert_eq!(state.panes.len(), 1);
        assert!(state.can_split());

        for i in 0..12 {
            let dir = if i % 2 == 0 {
                SplitDirection::Horizontal
            } else {
                SplitDirection::Vertical
            };
            state.apply(SidePanelAction::SplitPane(dir));
        }

        assert_eq!(state.panes.len(), MAX_SIDE_PANEL_PANES);
        assert_eq!(MAX_SIDE_PANEL_PANES, 8);
        assert!(!state.can_split());

        let tools: HashSet<SidePanelTool> = state.panes.iter().map(|p| p.tool).collect();
        assert_eq!(tools.len(), 8);
    }

    #[test]
    fn close_pane_updates_focus_and_collapses_cleanly() {
        let mut state = SidePanelState::new();
        state.open_tool(SidePanelTool::Sftp);
        state.apply(SidePanelAction::SplitPane(SplitDirection::Horizontal));
        state.apply(SidePanelAction::SplitPane(SplitDirection::Vertical));
        assert_eq!(state.panes.len(), 3);

        let first_id = state.panes[0].id.clone();
        let second_id = state.panes[1].id.clone();
        let third_id = state.panes[2].id.clone();
        assert_eq!(state.focused_pane_id, third_id);

        // Closing focused last pane shifts focus to the previous pane (second)
        state.apply(SidePanelAction::ClosePane(third_id));
        assert_eq!(state.panes.len(), 2);
        assert_eq!(state.focused_pane_id, second_id);

        // Closing unfocused first pane keeps focus on second
        state.apply(SidePanelAction::ClosePane(first_id));
        assert_eq!(state.panes.len(), 1);
        assert_eq!(state.focused_pane_id, second_id);
        assert!(state.open);

        // Closing the final remaining pane closes the panel while retaining 1 valid pane
        state.apply(SidePanelAction::ClosePane(second_id));
        assert!(!state.open);
        assert_eq!(state.panes.len(), 1);
    }

    #[test]
    fn close_panel_collapses_split_tree_to_focused_pane() {
        let mut state = SidePanelState::new();
        state.open_tool(SidePanelTool::AiCatty);
        state.apply(SidePanelAction::SplitPane(SplitDirection::Horizontal));
        let focused_before = state.focused_pane_id.clone();
        let focused_tool = state.focused_tool();
        assert_eq!(state.panes.len(), 2);

        state.apply(SidePanelAction::ClosePanel);
        assert!(!state.open);
        assert_eq!(state.panes.len(), 1);
        assert_eq!(state.focused_pane_id, focused_before);
        assert_eq!(state.focused_tool(), focused_tool);
    }

    #[test]
    fn open_tool_focuses_existing_pane_instead_of_duplicating() {
        let mut state = SidePanelState::new();
        state.open_tool(SidePanelTool::AiCatty);
        state.apply(SidePanelAction::SplitPane(SplitDirection::Horizontal));
        assert_eq!(state.panes.len(), 2);

        let first_pane_id = state.panes[0].id.clone();
        let second_pane_id = state.panes[1].id.clone();
        assert_eq!(state.focused_pane_id, second_pane_id);

        state.open_tool(SidePanelTool::AiCatty);
        assert_eq!(state.focused_pane_id, first_pane_id);
        assert_eq!(state.panes.len(), 2);

        // FocusPane ignores unknown IDs and accepts valid IDs
        state.apply(SidePanelAction::FocusPane("nonexistent".to_string()));
        assert_eq!(state.focused_pane_id, first_pane_id);
        state.apply(SidePanelAction::FocusPane(second_pane_id.clone()));
        assert_eq!(state.focused_pane_id, second_pane_id);
    }

    #[test]
    fn dock_switching_and_panel_size_clamping() {
        let mut state = SidePanelState::new();
        assert_eq!(state.dock, SidePanelDock::Right);
        assert_eq!(state.panel_size, DEFAULT_SIDE_PANEL_WIDTH);

        state.apply(SidePanelAction::SetDock(SidePanelDock::Left));
        assert_eq!(state.dock, SidePanelDock::Left);
        assert_eq!(state.panel_size, DEFAULT_SIDE_PANEL_WIDTH);

        state.apply(SidePanelAction::SetPanelSize(120.0));
        assert_eq!(state.panel_size, TERMINAL_SIDE_PANEL_MIN_WIDTH);
        assert_eq!(state.panel_width, TERMINAL_SIDE_PANEL_MIN_WIDTH);

        state.available_surface_width = 2000.0;
        state.apply(SidePanelAction::SetPanelSize(2000.0));
        assert_eq!(state.panel_size, TERMINAL_SIDE_PANEL_MAX_WIDTH);

        state.apply(SidePanelAction::SetPanelSize(f32::NAN));
        assert_eq!(state.panel_size, TERMINAL_SIDE_PANEL_MAX_WIDTH);

        // Switching to Bottom switches to independent panel_height without clobbering panel_width
        state.apply(SidePanelAction::SetDock(SidePanelDock::Bottom));
        assert_eq!(state.dock, SidePanelDock::Bottom);
        assert_eq!(state.panel_size, DEFAULT_SIDE_PANEL_HEIGHT);
        assert_eq!(state.panel_width, TERMINAL_SIDE_PANEL_MAX_WIDTH);

        state.available_surface_height = 2000.0;
        state.apply(SidePanelAction::SetPanelSize(100.0));
        assert_eq!(state.panel_height, TERMINAL_SIDE_PANEL_MIN_HEIGHT);
        state.apply(SidePanelAction::SetPanelSize(5000.0));
        assert_eq!(state.panel_height, TERMINAL_SIDE_PANEL_MAX_HEIGHT);
    }

    #[test]
    fn default_side_panel_starts_clean_without_hardcoded_fixtures() {
        let state = SidePanelState::new();
        assert!(state.sftp.cwd.is_empty());
        assert!(state.sftp.entries.is_empty());
        assert!(state.browser.bookmarks.is_empty());
        assert!(state.browser.url.is_empty());
        assert!(state.scripts.snippets.is_empty());
        assert!(state.scripts.runs.is_empty());
        assert!(state.history.entries.is_empty());
        assert!(state.theme_font.themes.is_empty());
        assert!(state.ai.messages.is_empty());
        assert!(state.ai.sessions.is_empty());
        assert!(state.ai.configured_providers.is_empty());
        assert!(state.ai.model_id.is_empty());
        assert_eq!(state.ai.context_usage_pct, None);
        assert!(!state.system.loaded);
        assert!(state.system.overview.hostname.is_empty());
        assert!(state.system.processes.is_empty());
        assert!(state.system.tmux_sessions.is_empty());
        assert!(state.system.docker_containers.is_empty());
        assert!(state.system.docker_images.is_empty());
        assert!(state.system.gpu_devices.is_empty());
        assert!(state.system.listening_ports.is_empty());
        assert!(state.system.services.is_empty());
        assert!(state.system.kube_pods.is_empty());
        assert!(state.notes.notes.is_empty());
    }

    #[test]
    fn toggle_tool_closes_panel_or_focused_pane_on_second_click() {
        let mut state = SidePanelState::new();
        assert!(!state.open);

        // First click opens SFTP
        state.apply(SidePanelAction::ToggleTool(SidePanelTool::Sftp));
        assert!(state.open);
        assert_eq!(state.focused_tool(), Some(SidePanelTool::Sftp));

        // Second click on active single-pane tool closes the side panel
        state.apply(SidePanelAction::ToggleTool(SidePanelTool::Sftp));
        assert!(!state.open);

        // In multi-pane mode, second click on the focused tool closes that pane
        state.apply(SidePanelAction::ToggleTool(SidePanelTool::Sftp));
        state.apply(SidePanelAction::SplitPaneWithTool {
            direction: SplitDirection::Horizontal,
            tool: SidePanelTool::SystemManager,
        });
        assert_eq!(state.panes.len(), 2);
        assert_eq!(state.focused_tool(), Some(SidePanelTool::SystemManager));
        state.apply(SidePanelAction::ToggleTool(SidePanelTool::SystemManager));
        assert!(state.open);
        assert_eq!(state.panes.len(), 1);
        assert_eq!(state.focused_tool(), Some(SidePanelTool::Sftp));
    }

    #[test]
    fn ai_chat_approval_thinking_agent_and_prompt_transitions() {
        use super::state::{AiChatMessage, AiMessageRole, AiToolApproval, ConfiguredAiProvider};

        let mut state = SidePanelState::new();
        assert_eq!(state.ai.agent, AiAgentKind::Catty);
        assert_eq!(state.ai.permission_mode, AiPermissionMode::Confirm);

        // Seed an active streaming assistant message with pending tool approval for unit testing
        state.ai.messages.push(AiChatMessage {
            id: "ai-msg-1".to_string(),
            role: AiMessageRole::User,
            content: "Inspect disk usage".to_string(),
            thinking: None,
            thinking_elapsed_secs: None,
            thinking_expanded: false,
            streaming: false,
            status_text: None,
            error_message: None,
            tool_call: None,
            tool_expanded: false,
            activities: Vec::new(),
            activities_expanded: false,
            token_usage: None,
        });
        state.ai.messages.push(AiChatMessage {
            id: "ai-msg-2".to_string(),
            role: AiMessageRole::Assistant,
            content: String::new(),
            thinking: Some("Checking free disk blocks.".to_string()),
            thinking_elapsed_secs: Some(1),
            thinking_expanded: false,
            streaming: true,
            status_text: Some("Awaiting approval".to_string()),
            error_message: None,
            tool_call: Some(AiToolApproval {
                id: "tc-1".to_string(),
                tool_name: "terminal_execute".to_string(),
                command: "df -h".to_string(),
                risk_level: "read".to_string(),
                status: AiToolApprovalStatus::Pending,
            }),
            tool_expanded: false,
            activities: Vec::new(),
            activities_expanded: false,
            token_usage: None,
        });

        // Thinking block expand / collapse
        assert!(!state.ai.messages[1].thinking_expanded);
        state.apply(SidePanelAction::AiToggleThinking("ai-msg-2".to_string()));
        assert!(state.ai.messages[1].thinking_expanded);

        // Tool-call approval Pending -> Allowed
        assert_eq!(
            state.ai.messages[1].tool_call.as_ref().unwrap().status,
            AiToolApprovalStatus::Pending
        );
        state.apply(SidePanelAction::AiApproveToolCall("ai-msg-2".to_string()));
        assert_eq!(
            state.ai.messages[1].tool_call.as_ref().unwrap().status,
            AiToolApprovalStatus::Allowed
        );
        assert!(!state.ai.messages[1].streaming);

        // Prompt chip with a configured provider appends User + streaming Assistant placeholder
        state.ai.configured_providers.push(ConfiguredAiProvider {
            id: "prov-1".to_string(),
            provider_type: "openai".to_string(),
            name: "Test Provider".to_string(),
            api_key: "sk-test".to_string(),
            base_url: "https://api.example.invalid/v1".to_string(),
            default_model: "model-alpha".to_string(),
            models: vec!["model-alpha".to_string()],
            enabled: true,
        });
        let before = state.ai.messages.len();
        state.apply(SidePanelAction::AiSendPromptChip(
            "Check disk & memory".to_string(),
        ));
        assert_eq!(state.ai.messages.len(), before + 2);
        assert!(state.ai.messages.last().unwrap().streaming);
        assert!(state.ai.messages.last().unwrap().tool_call.is_none());

        // Provider/model selection action updates active provider + model
        state.apply(SidePanelAction::AiSelectProviderModel {
            provider_id: "prov-1".to_string(),
            model_id: "model-alpha".to_string(),
        });
        assert_eq!(state.ai.active_provider_id.as_deref(), Some("prov-1"));
        assert_eq!(state.ai.model_id, "model-alpha");

        // Agent switch, permission mode & history drawer toggle
        state.apply(SidePanelAction::AiSelectAgent(AiAgentKind::Claude));
        assert_eq!(state.ai.agent, AiAgentKind::Claude);

        state.apply(SidePanelAction::AiSetPermissionMode(
            AiPermissionMode::Observer,
        ));
        assert_eq!(state.ai.permission_mode, AiPermissionMode::Observer);

        state.apply(SidePanelAction::AiToggleHistoryDrawer);
        assert!(state.ai.history_drawer_open);
    }

    #[test]
    fn system_manager_supports_all_seven_official_tabs_and_actions() {
        use super::state::{
            DockerContainerRow, KubePodRow, ListeningPortRow, ProcessRow, SystemServiceRow,
            TmuxSessionRow,
        };

        let mut state = SidePanelState::new();
        assert_eq!(SystemManagerTab::ALL.len(), 7);

        // Populate test-local telemetry rows (never in production defaults)
        state.system.loaded = true;
        state.system.processes = vec![
            ProcessRow {
                pid: 101,
                ppid: 1,
                user: "root".into(),
                name: "sshd".into(),
                cpu_pct: 1.2,
                mem_pct: 0.4,
                mem_mb: 24,
                rss_kb: 24_576,
                vsz_kb: 65_536,
                elapsed: "01:02:03".into(),
                state: "Ssl".into(),
            },
            ProcessRow {
                pid: 202,
                ppid: 101,
                user: "app".into(),
                name: "worker".into(),
                cpu_pct: 18.4,
                mem_pct: 2.1,
                mem_mb: 128,
                rss_kb: 131_072,
                vsz_kb: 262_144,
                elapsed: "00:15:00".into(),
                state: "R+".into(),
            },
        ];
        state.system.tmux_sessions = vec![
            TmuxSessionRow {
                name: "db-migration".into(),
                windows: 2,
                attached: false,
                created: "1h ago".into(),
                activity: "active".into(),
            },
            TmuxSessionRow {
                name: "log-tail".into(),
                windows: 1,
                attached: true,
                created: "2h ago".into(),
                activity: "active".into(),
            },
        ];
        state.system.docker_containers = vec![DockerContainerRow {
            id: "c1a2b3".into(),
            name: "api-server".into(),
            image: "alpine:latest".into(),
            status: "Up 1h".into(),
            state: "running".into(),
            ports: "8080/tcp".into(),
            running: true,
            paused: false,
        }];
        state.system.listening_ports = vec![ListeningPortRow {
            proto: "tcp".into(),
            bind_addr: "0.0.0.0".into(),
            port: 8080,
            process: "worker".into(),
            pid: 202,
            forwarded: false,
        }];
        state.system.services = vec![SystemServiceRow {
            unit: "sshd.service".into(),
            description: "OpenSSH server".into(),
            active_state: "active".into(),
            sub_state: "running".into(),
            scope: netcatty_transport::system_manager::ServiceScope::System,
            active: true,
            enabled: true,
        }];
        state.system.kube_pods = vec![KubePodRow {
            namespace: "default".into(),
            name: "worker-pod-0".into(),
            ready: "0/1".into(),
            status: "CrashLoopBackOff".into(),
            restarts: 2,
            age: "10m".into(),
            node: "node-1".into(),
            containers: vec!["worker".into()],
            shell_containers: vec!["worker".into()],
        }];

        let mut seen_ids = HashSet::new();
        for tab in SystemManagerTab::ALL {
            assert!(seen_ids.insert(tab.id()));
            state.apply(SidePanelAction::SystemSelectTab(*tab));
            assert_eq!(state.system.active_tab, *tab);
        }

        // Processes: signal/kill opens in-app confirmation without faking row removal.
        let proc_count = state.system.processes.len();
        let pid = state.system.processes[0].pid;
        state.apply(SidePanelAction::SystemKillProcess(pid));
        assert_eq!(state.system.processes.len(), proc_count);
        assert_eq!(
            state.system.confirm_action,
            Some(super::state::SystemConfirmAction::SignalProcess {
                pid,
                signal: "KILL",
            })
        );
        state.apply(SidePanelAction::SystemConfirmCancel);
        assert!(state.system.confirm_action.is_none());

        // Only a completed backend query may change reported tmux sessions.
        let before = state.system.tmux_sessions.clone();
        state.apply(SidePanelAction::SystemAttachTmux("db-migration".into()));
        state.apply(SidePanelAction::SystemKillTmux("log-tail".into()));
        assert_eq!(state.system.tmux_sessions, before);

        // Docker: container actions do not fake local state before backend completes.
        let cid = state.system.docker_containers[0].id.clone();
        assert!(state.system.docker_containers[0].running);
        state.apply(SidePanelAction::SystemToggleDockerContainer(cid.clone()));
        assert!(state.system.docker_containers[0].running);
        state.apply(SidePanelAction::SystemRestartDockerContainer(cid));
        assert!(state.system.docker_containers[0].running);

        // Ports: toggle forward
        let port = state.system.listening_ports[0].port;
        let was_fwd = state.system.listening_ports[0].forwarded;
        state.apply(SidePanelAction::SystemTogglePortForward(port));
        assert_eq!(state.system.listening_ports[0].forwarded, !was_fwd);

        // Services: toggle & restart open confirmation with unit scope without faking active state.
        let unit = state.system.services[0].unit.clone();
        state.apply(SidePanelAction::SystemToggleService(unit.clone()));
        assert!(state.system.services[0].active);
        assert_eq!(
            state.system.confirm_action,
            Some(super::state::SystemConfirmAction::ServiceAction {
                unit: unit.clone(),
                scope: netcatty_transport::system_manager::ServiceScope::System,
                action: netcatty_transport::types::SystemdAction::Stop,
            })
        );
        state.apply(SidePanelAction::SystemRestartService(unit.clone()));
        assert_eq!(
            state.system.confirm_action,
            Some(super::state::SystemConfirmAction::ServiceAction {
                unit,
                scope: netcatty_transport::system_manager::ServiceScope::System,
                action: netcatty_transport::types::SystemdAction::Restart,
            })
        );

        // Kubernetes: delete opens destructive confirmation without faking pod restarts/status.
        let pod_name = state.system.kube_pods[0].name.clone();
        let prev_restarts = state.system.kube_pods[0].restarts;
        state.apply(SidePanelAction::SystemDeleteKubePod(pod_name.clone()));
        assert_eq!(state.system.kube_pods[0].restarts, prev_restarts);
        assert_eq!(state.system.kube_pods[0].status, "CrashLoopBackOff");
        assert_eq!(
            state.system.confirm_action,
            Some(super::state::SystemConfirmAction::KubeDeletePod { pod_name })
        );
    }

    #[test]
    fn system_manager_detect_first_tabs_runtime_and_k8s_scope_transitions() {
        use super::state::{DockerFilter, DockerImageRow, DockerRuntimeKind, SystemConfirmAction};
        use super::system_manager::visible_system_tabs;
        use netcatty_transport::system_manager::ExtendedSystemCapabilities;

        let mut state = SidePanelState::new();
        // Unknown host before probing: do not offer sections requiring tool/OS detection.
        assert_eq!(visible_system_tabs(&state.system), vec![SystemManagerTab::Overview, SystemManagerTab::Processes]);
        assert!(!visible_system_tabs(&state.system).contains(&SystemManagerTab::Gpu));

        // Once capabilities arrive, tabs follow official detect-first visibility.
        state.system.capabilities = Some(ExtendedSystemCapabilities {
            target_os: "linux".into(),
            has_ss: true,
            has_systemctl: false,
            has_tmux: true,
            has_podman: true,
            has_nvidia_smi: false,
            has_npu_smi: false,
            ..Default::default()
        });
        let tabs = visible_system_tabs(&state.system);
        assert!(tabs.contains(&SystemManagerTab::Ports));
        assert!(!tabs.contains(&SystemManagerTab::Services));
        assert!(!tabs.contains(&SystemManagerTab::Gpu));
        assert!(tabs.contains(&SystemManagerTab::Docker));

        // Multi-runtime switching supports Nerdctl & resets transient confirm state.
        state.system.docker_images = vec![DockerImageRow {
            id: "sha256:abc123def456".into(),
            repository: "nginx".into(),
            tag: "alpine".into(),
            size: "42 MB".into(),
            created: "2 days ago".into(),
        }];
        state.apply(SidePanelAction::SystemRemoveDockerImage(
            "sha256:abc123def456".into(),
        ));
        assert_eq!(state.system.docker_images.len(), 1);
        assert_eq!(
            state.system.confirm_action,
            Some(SystemConfirmAction::DockerRemoveImage {
                image_id: "sha256:abc123def456".into(),
                repository: "nginx".into(),
                tag: "alpine".into(),
                label: "nginx:alpine".into(),
            })
        );
        state.apply(SidePanelAction::SystemSetDockerRuntime(
            DockerRuntimeKind::Nerdctl,
        ));
        assert_eq!(state.system.docker_runtime, DockerRuntimeKind::Nerdctl);
        assert!(state.system.confirm_action.is_none());

        state.apply(SidePanelAction::SystemSetDockerFilter(DockerFilter::Paused));
        assert_eq!(state.system.docker_filter, DockerFilter::Paused);

        // K8s context/namespace switches clear stale pod rows.
        state.apply(SidePanelAction::SystemSelectKubeContext("prod-eks".into()));
        assert_eq!(state.system.kube_context.as_deref(), Some("prod-eks"));
        assert!(state.system.kube_namespace.is_none());
        state.apply(SidePanelAction::SystemSelectKubeNamespace("payments".into()));
        assert_eq!(state.system.kube_namespace.as_deref(), Some("payments"));
    }

    #[test]
    fn other_six_tools_state_transitions_work_cleanly() {
        use super::state::{HistoryEntry, SftpEntry};

        let mut state = SidePanelState::new();

        // SFTP parent + open dir (explicit test directory)
        state.sftp.cwd = "/srv/app/releases".to_string();
        state.sftp.entries = vec![SftpEntry {
            name: "releases".into(),
            is_dir: true,
            size_label: "--".into(),
            permissions: "drwxr-xr-x".into(),
            modified: "now".into(),
        }].into();
        state.apply(SidePanelAction::SftpNavigateParent);
        assert_eq!(state.sftp.cwd, "/srv/app");
        state.apply(SidePanelAction::SftpOpenEntry("releases".to_string()));
        assert_eq!(state.sftp.cwd, "/srv/app/releases");

        // Host Browser bookmark + back/forward + SOCKS5
        state.apply(SidePanelAction::BrowserAddBookmark {
            title: "Docs".to_string(),
            url: "http://127.0.0.1:8000".to_string(),
        });
        state.apply(SidePanelAction::BrowserAddBookmark {
            title: "Metrics".to_string(),
            url: "http://127.0.0.1:9090".to_string(),
        });
        let first_url = state.browser.bookmarks[0].url.clone();
        let second_url = state.browser.bookmarks[1].url.clone();
        state.apply(SidePanelAction::BrowserOpenBookmark(first_url));
        state.apply(SidePanelAction::BrowserOpenBookmark(second_url.clone()));
        assert_eq!(state.browser.url, second_url);
        assert!(state.browser.can_go_back());
        state.apply(SidePanelAction::BrowserBack);
        assert!(state.browser.can_go_forward());
        state.apply(SidePanelAction::BrowserForward);
        assert_eq!(state.browser.url, second_url);
        state.apply(SidePanelAction::BrowserToggleSocks5);
        assert!(!state.browser.socks5_proxy_active,"a click alone cannot establish the network route");

        // Scripts library -> create -> run -> stop + record toggle
        state.apply(SidePanelAction::ScriptsCreateSnippet {
            name: "Health Check".to_string(),
            package_path: "Ops".to_string(),
            command: "uptime".to_string(),
            is_script: true,
        });
        let snip_id = state.scripts.snippets[0].id.clone();
        state.apply(SidePanelAction::ScriptsRunSnippet(snip_id));
        assert!(state.scripts.runs.is_empty(),"the panel cannot report a run before a transport starts it");
        state.apply(SidePanelAction::ScriptsToggleRecord);
        assert!(state.scripts.recording);

        state.history.global_entries.push(HistoryEntry{id:"h".into(),command:"date".into(),host_label:"local".into(),timestamp:None});
        state.apply(SidePanelAction::HistorySetScope(HistoryScope::Global));
        state.apply(SidePanelAction::HistoryClear);
        assert!(state.history.rows().is_empty());

        // Theme & font size clamping + follow app toggle
        state.apply(SidePanelAction::ThemeSelect("dracula".to_string()));
        assert!(!state.theme_font.follow_app_theme);
        state.apply(SidePanelAction::ThemeFontSizeDelta(50.0));
        assert_eq!(state.theme_font.font_size, MAX_TERMINAL_FONT_SIZE);
        state.apply(SidePanelAction::ThemeFontSizeDelta(-50.0));
        assert_eq!(state.theme_font.font_size, MIN_TERMINAL_FONT_SIZE);
        state.apply(SidePanelAction::ThemeToggleFollowApp);
        assert!(state.theme_font.follow_app_theme);

        // Notes edit toggle and quick insert against a Vault projection.
        state.notes.notes.push(super::state::HostNote { id: "note".into(), ..Default::default() });
        state.notes.selected_note_id = "note".into();
        state.apply(SidePanelAction::NotesToggleEditMode);
        assert!(state.notes.edit_mode);
        let snippet = NOTES_QUICK_INSERTS[0].1;
        state.apply(SidePanelAction::NotesQuickInsert(snippet));
        assert!(state.notes.notes[0].content.contains(snippet));
        state.apply(SidePanelAction::NotesToggleEditMode);
        assert!(!state.notes.edit_mode);
    }

    #[test]
    fn ai_menus_fork_stop_attachments_and_tool_inputs_state_transitions() {
        use super::state::{AiChatMessage, AiMessageRole, AiToolApproval};

        let mut state = SidePanelState::new();
        state.ai.messages.push(AiChatMessage {
            id: "ai-msg-1".to_string(),
            role: AiMessageRole::User,
            content: "Check host".to_string(),
            thinking: None,
            thinking_elapsed_secs: None,
            thinking_expanded: false,
            streaming: false,
            status_text: None,
            error_message: None,
            tool_call: None,
            tool_expanded: false,
            activities: Vec::new(),
            activities_expanded: false,
            token_usage: None,
        });
        state.ai.messages.push(AiChatMessage {
            id: "ai-msg-2".to_string(),
            role: AiMessageRole::Assistant,
            content: String::new(),
            thinking: None,
            thinking_elapsed_secs: None,
            thinking_expanded: false,
            streaming: true,
            status_text: Some("Awaiting approval".to_string()),
            error_message: None,
            tool_call: Some(AiToolApproval {
                id: "tc-1".to_string(),
                tool_name: "terminal_execute".to_string(),
                command: "uname -a".to_string(),
                risk_level: "read".to_string(),
                status: AiToolApprovalStatus::Pending,
            }),
            tool_expanded: false,
            activities: Vec::new(),
            activities_expanded: false,
            token_usage: None,
        });

        // Exclusive popover toggles
        state.apply(SidePanelAction::AiToggleAgentMenu);
        assert!(state.ai.agent_menu_open);
        state.apply(SidePanelAction::AiTogglePermissionMenu);
        assert!(!state.ai.agent_menu_open);
        assert!(state.ai.permission_menu_open);
        state.apply(SidePanelAction::AiSetThinkingLevel("high".to_string()));
        assert_eq!(state.ai.thinking_level, "high");

        // Attachments + Always Allow + Stop + Fork + Undo
        state.apply(SidePanelAction::AiAddAttachment("@test-host".to_string()));
        assert_eq!(state.ai.attachments, vec!["@test-host".to_string()]);
        state.apply(SidePanelAction::AiRemoveAttachment(0));
        assert!(state.ai.attachments.is_empty());

        assert!(state.ai.is_streaming());
        state.apply(SidePanelAction::AiAlwaysAllowToolCall("ai-msg-2".to_string()));
        assert!(!state.ai.is_streaming());
        assert_eq!(
            state.ai.messages[1].tool_call.as_ref().unwrap().status,
            AiToolApprovalStatus::Allowed
        );

        let sess_before = state.ai.sessions.len();
        state.apply(SidePanelAction::AiForkFromMessage("ai-msg-2".to_string()));
        assert_eq!(state.ai.sessions.len(), sess_before + 1);
        state.apply(SidePanelAction::AiUndoLastTurn);
        assert!(state.ai.messages.is_empty());

        // Host Browser Add Bookmark
        let bm_before = state.browser.bookmarks.len();
        state.apply(SidePanelAction::BrowserAddBookmark {
            title: "Jaeger UI".to_string(),
            url: "http://127.0.0.1:16686".to_string(),
        });
        assert_eq!(state.browser.bookmarks.len(), bm_before + 1);
        assert_eq!(
            state.browser.bookmarks.last().unwrap().url,
            "http://127.0.0.1:16686/"
        );
        assert_eq!(state.browser.bookmarks.last().unwrap().glyph, "J");

        // History search + Insert vs Run, System filter, Notes content edit
        state.apply(SidePanelAction::HistorySetSearch("sshd".into()));
        assert_eq!(state.history.search_query,"sshd");

        state.apply(SidePanelAction::SystemSetFilter("postgres".to_string()));
        assert_eq!(state.system.filter_query, "postgres");

        let note_id = "note".to_string();
        state.notes.notes.push(super::state::HostNote { id: note_id.clone(), ..Default::default() });
        state.apply(SidePanelAction::NotesUpdateContent {
            note_id,
            content: "# Updated Runbook\n- Live edited".to_string(),
        });
        assert!(state.notes.notes[0].content.contains("Live edited"));
    }

    #[test]
    fn toolbar_dynamic_availability_keeps_order_and_a_reachable_default() {
        use super::state::{SidePanelTabLayout, ToolbarItemPlacement::*};
        let mut state = SidePanelState::new();
        state.tab_layout = SidePanelTabLayout::load(&serde_json::json!({"order":["notes","history","ai"]}));
        state.focused_session_protocol = Some("vnc".into());
        let available = state.available_domain_tools();
        assert_eq!(available.iter().map(domain_tool_id).collect::<Vec<_>>(), ["notes", "ai"]);
        state.tab_layout.move_item("ai", -1, &available);
        assert_eq!(state.tab_layout.value()["order"][1], "history");
        assert_eq!(state.tab_layout.value()["order"][0], "ai");
        state.tab_layout.set_placement("notes", Hide, &available);
        state.tab_layout.set_placement("ai", Hide, &available);
        assert_eq!(state.tab_layout.partition(&available).0, vec![SidePanelTool::Notes.into()]);
        state.remote_desktop_companion_sftp = true;
        assert_eq!(state.available_domain_tools().len(), 3);
        state.focused_session_protocol = Some("ssh".into());
        assert_eq!(state.available_domain_tools().len(), 8);
        assert_eq!(state.tab_layout.value()["placement"]["ai"], "hide");
    }

    #[test]
    fn toolbar_overflow_math_and_active_tool_promotion() {
        use super::state::{
            get_terminal_side_panel_max_shown_tools, partition_side_panel_tools,
            SidePanelToolbarPopover,
        };

        assert_eq!(get_terminal_side_panel_max_shown_tools(240.0), 1);
        assert_eq!(get_terminal_side_panel_max_shown_tools(280.0), 2);
        assert_eq!(get_terminal_side_panel_max_shown_tools(320.0), 4);
        assert_eq!(get_terminal_side_panel_max_shown_tools(360.0), 5);
        assert_eq!(get_terminal_side_panel_max_shown_tools(420.0), 7);
        assert_eq!(get_terminal_side_panel_max_shown_tools(440.0), 8);
        assert!(get_terminal_side_panel_max_shown_tools(720.0) >= 8);

        let (visible, overflow) = partition_side_panel_tools(
            SidePanelTool::ALL,
            Some(SidePanelTool::Notes),
            4,
        );
        assert_eq!(visible.len(), 4);
        assert_eq!(overflow.len(), 4);
        assert!(visible.contains(&SidePanelTool::Notes));
        assert!(!overflow.contains(&SidePanelTool::Notes));

        let mut state = SidePanelState::new();
        state.apply(SidePanelAction::ToggleToolbarPopover(
            SidePanelToolbarPopover::DockSelect,
        ));
        assert_eq!(
            state.toolbar_popover,
            Some(SidePanelToolbarPopover::DockSelect)
        );
        state.apply(SidePanelAction::SetDock(SidePanelDock::Left));
        assert_eq!(state.dock, SidePanelDock::Left);
        assert_eq!(state.toolbar_popover, None);

        state.apply(SidePanelAction::SplitPaneWithTool {
            direction: SplitDirection::Vertical,
            tool: SidePanelTool::SystemManager,
        });
        assert_eq!(state.panes.len(), 2);
        assert_eq!(state.focused_tool(), Some(SidePanelTool::SystemManager));
    }

    #[test]
    fn system_manager_sort_filter_and_scripts_tree_transitions() {
        use super::state::{
            DockerFilter, DockerRuntimeKind, DockerSubTab, PortsFilter, ProcessFilter,
            ProcessSortField, ScriptsNewItemMode, ServicesFilter,
        };

        let mut state = SidePanelState::new();
        state.apply(SidePanelAction::SystemSetProcessFilter(
            ProcessFilter::Running,
        ));
        assert_eq!(state.system.process_filter, ProcessFilter::Running);
        state.apply(SidePanelAction::SystemSetProcessSort(ProcessSortField::Mem));
        assert_eq!(state.system.process_sort, ProcessSortField::Mem);
        assert!(!state.system.process_sort_asc);
        state.apply(SidePanelAction::SystemSetProcessSort(ProcessSortField::Mem));
        assert!(state.system.process_sort_asc);

        state.apply(SidePanelAction::SystemSetPortsFilter(PortsFilter::Tcp));
        assert_eq!(state.system.ports_filter, PortsFilter::Tcp);
        state.apply(SidePanelAction::SystemSetServicesFilter(
            ServicesFilter::Running,
        ));
        assert_eq!(state.system.services_filter, ServicesFilter::Running);
        state.apply(SidePanelAction::SystemSetDockerRuntime(
            DockerRuntimeKind::Kubernetes,
        ));
        assert_eq!(state.system.docker_runtime, DockerRuntimeKind::Kubernetes);
        state.apply(SidePanelAction::SystemSetDockerSubTab(DockerSubTab::Images));
        assert_eq!(state.system.docker_sub_tab, DockerSubTab::Images);
        state.apply(SidePanelAction::SystemSetDockerFilter(
            DockerFilter::Stopped,
        ));
        assert_eq!(state.system.docker_filter, DockerFilter::Stopped);

        // Scripts tree collapse/expand, multi-select delete, and create
        state.apply(SidePanelAction::ScriptsOpenNewItem(
            ScriptsNewItemMode::Package,
        ));
        state.apply(SidePanelAction::ScriptsCreatePackage("Deploy".to_string()));
        assert!(state.scripts.all_packages().contains(&"Deploy".to_string()));
        state.apply(SidePanelAction::ScriptsCollapseAllPackages);
        assert!(state.scripts.expanded_packages.is_empty());
        state.apply(SidePanelAction::ScriptsExpandAllPackages);
        assert!(!state.scripts.expanded_packages.is_empty());

        let before = state.scripts.snippets.len();
        state.apply(SidePanelAction::ScriptsCreateSnippet {
            name: "Restart Worker".to_string(),
            package_path: "Deploy".to_string(),
            command: "systemctl restart worker".to_string(),
            is_script: true,
        });
        assert_eq!(state.scripts.snippets.len(), before + 1);
        let new_id = state.scripts.snippets.last().unwrap().id.clone();
        state.apply(SidePanelAction::ScriptsToggleMultiSelect);
        state.apply(SidePanelAction::ScriptsToggleSelectSnippet(new_id));
        state.apply(SidePanelAction::ScriptsDeleteSelected);
        assert_eq!(state.scripts.snippets.len(), before+1,"the backend must confirm deletion before removal");
    }

    #[test]
    fn script_package_name_validation_matches_sidebar_dialog() {
        use super::state::validate_script_package_name;
        let packages = vec!["Ops/部署".to_string()];
        assert_eq!(validate_script_package_name("  ", &packages), Err("snippets.renameDialog.error.empty"));
        for invalid in ["/", "a b", "a//b", "a.b"] {
            assert_eq!(validate_script_package_name(invalid, &packages), Err("snippets.renameDialog.error.invalidChars"));
        }
        assert_eq!(validate_script_package_name("ops/部署/", &packages), Err("snippets.renameDialog.error.duplicate"));
        assert_eq!(validate_script_package_name(" /新包/a-b_2/ ", &packages), Ok("/新包/a-b_2".into()));
    }

    // -----------------------------------------------------------------------
    // Ported Official Batch 1 Tests (`sidePanelLayout.test.ts`,
    // `terminalSidePanelWidth.test.ts`, `terminalSidePanelAutoOpen.test.ts`,
    // `workspaceSidePanelTabRemap.test.ts`, `TerminalLayerSidePanelSection.test.ts`)
    // -----------------------------------------------------------------------

    #[test]
    fn official_side_panel_layout_tree_splits_bounds_close_and_resize() {
        use netcatty_domain::side_panel::{
            can_split_side_panel_pane_at_size, collect_side_panel_panes, create_side_panel_layout,
            focus_side_panel_pane, get_side_panel_node_minimum_pixels,
            get_side_panel_split_resize_bounds, select_side_panel_tool, split_side_panel_pane,
            BuiltinSidePanelTool, SidePanelNode, SidePanelTool as DomainTool,
        };
        use netcatty_domain::workspace::SplitDirection as DomainDir;

        // 1. Panes smaller than 2 minimum cells (161px) cannot split
        assert!(!can_split_side_panel_pane_at_size(160.0));
        assert!(can_split_side_panel_pane_at_size(161.0));
        let layout = create_side_panel_layout(
            DomainTool::Builtin(BuiltinSidePanelTool::Notes),
            "pane-notes".into(),
        );
        let too_small = split_side_panel_pane(
            &layout,
            "pane-notes",
            DomainTool::Builtin(BuiltinSidePanelTool::Ai),
            DomainDir::Vertical,
            "pane-ai".into(),
            "split-root".into(),
            160.0,
        );
        assert_eq!(too_small, layout);

        // 2. Nested 3-pane vertical split preserves 242px minimum and bounds
        let layout = split_side_panel_pane(
            &layout,
            "pane-notes",
            DomainTool::Builtin(BuiltinSidePanelTool::Ai),
            DomainDir::Vertical,
            "pane-ai".into(),
            "split-root".into(),
            420.0,
        );
        let layout = split_side_panel_pane(
            &layout,
            "pane-ai",
            DomainTool::Builtin(BuiltinSidePanelTool::System),
            DomainDir::Vertical,
            "pane-system".into(),
            "split-nested".into(),
            210.0,
        );
        assert_eq!(
            get_side_panel_node_minimum_pixels(&layout.root, DomainDir::Vertical),
            242.0
        );
        assert_eq!(
            get_side_panel_node_minimum_pixels(&layout.root, DomainDir::Horizontal),
            80.0
        );
        let (_first_min, first_max) =
            get_side_panel_split_resize_bounds(&layout.root, 0, 1.0, 419.0).unwrap();
        assert!(first_max < 0.62);
        assert!((1.0 - first_max) * 419.0 >= 161.0);

        // 3. Repeated nested mixed H/V splits + resize normalization + invalid rejection
        let mut mixed = create_side_panel_layout(
            DomainTool::Builtin(BuiltinSidePanelTool::Notes),
            "pane-notes".into(),
        );
        mixed = split_side_panel_pane(
            &mixed,
            "pane-notes",
            DomainTool::Builtin(BuiltinSidePanelTool::Ai),
            DomainDir::Vertical,
            "pane-ai".into(),
            "split-root".into(),
            400.0,
        );
        mixed = split_side_panel_pane(
            &mixed,
            "pane-ai",
            DomainTool::Builtin(BuiltinSidePanelTool::System),
            DomainDir::Horizontal,
            "pane-system".into(),
            "split-nested".into(),
            400.0,
        );
        let resized = resize_side_panel_split(&mixed, "split-root", &[3.0, 1.0]);
        if let SidePanelNode::Split { sizes, .. } = &resized.root {
            assert!((sizes[0] - 0.75).abs() < 1e-5);
            assert!((sizes[1] - 0.25).abs() < 1e-5);
        } else {
            panic!("expected split root");
        }
        assert!(side_panel_layout_has_tool(
            Some(&resized),
            &DomainTool::Builtin(BuiltinSidePanelTool::Ai)
        ));
        // Invalid negative/NaN/wrong-length sizes are rejected without mutating
        let rejected = resize_side_panel_split(&resized, "split-root", &[0.0, 1.0]);
        assert_eq!(rejected, resized);
        let rejected_len = resize_side_panel_split(&resized, "split-root", &[1.0]);
        assert_eq!(rejected_len, resized);

        // 4. Shared tool selection replaces focused pane or focuses existing
        let focused = focus_side_panel_pane(&mixed, "pane-notes");
        let replaced =
            select_side_panel_tool(&focused, DomainTool::Builtin(BuiltinSidePanelTool::Sftp));
        assert_eq!(replaced.focused_pane_id, "pane-notes");
        let focused_existing =
            select_side_panel_tool(&replaced, DomainTool::Builtin(BuiltinSidePanelTool::Ai));
        assert_eq!(focused_existing.focused_pane_id, "pane-ai");

        // 5. Closing panes collapses single-child splits and picks removed_index.min(len-1)
        let without_ai = close_side_panel_pane_official(&mixed, "pane-ai").unwrap();
        assert_eq!(collect_side_panel_panes(&without_ai.root).len(), 2);
        assert_eq!(without_ai.focused_pane_id, "pane-system");
        let single = close_side_panel_pane_official(&without_ai, "pane-system").unwrap();
        assert!(matches!(single.root, SidePanelNode::Pane { .. }));
        assert_eq!(single.focused_pane_id, "pane-notes");
        assert!(close_side_panel_pane_official(&single, "pane-notes").is_none());

        // 6. Dock position validator
        assert_eq!(SidePanelDock::from_id("bottom"), Some(SidePanelDock::Bottom));
        assert_eq!(SidePanelDock::from_id("top"), None);
    }

    #[test]
    fn official_width_and_height_clamping_rules() {
        assert_eq!(
            get_terminal_side_panel_max_width(2000.0),
            TERMINAL_SIDE_PANEL_MAX_WIDTH
        );
        assert_eq!(
            clamp_terminal_side_panel_width(1400.0, 2000.0, TERMINAL_SIDE_PANEL_MIN_WIDTH),
            TERMINAL_SIDE_PANEL_MAX_WIDTH
        );
        assert_eq!(get_terminal_side_panel_available_width(780.0, 220.0), 560.0);
        assert_eq!(
            get_terminal_side_panel_max_width(560.0),
            TERMINAL_SIDE_PANEL_MIN_WIDTH
        );
        assert_eq!(
            clamp_terminal_side_panel_width(680.0, 560.0, TERMINAL_SIDE_PANEL_MIN_WIDTH),
            TERMINAL_SIDE_PANEL_MIN_WIDTH
        );
        assert_eq!(get_terminal_side_panel_max_width(1000.0), 680.0);
        assert_eq!(
            clamp_terminal_side_panel_width(900.0, 1000.0, TERMINAL_SIDE_PANEL_MIN_WIDTH),
            680.0
        );
        assert_eq!(
            clamp_terminal_side_panel_width(100.0, 1000.0, TERMINAL_SIDE_PANEL_MIN_WIDTH),
            TERMINAL_SIDE_PANEL_MIN_WIDTH
        );
        assert_eq!(clamp_terminal_side_panel_width(280.0, 1000.0, 401.0), 401.0);
        assert_eq!(
            clamp_terminal_side_panel_width(280.0, 600.0, 401.0),
            TERMINAL_SIDE_PANEL_MIN_WIDTH
        );

        // Bottom dock height clamping + terminal 240px floor always wins
        assert_eq!(get_terminal_side_panel_available_height(1000.0, 200.0), 800.0);
        assert_eq!(get_terminal_side_panel_max_height(1000.0), 760.0);
        assert_eq!(
            clamp_terminal_side_panel_height(900.0, 1000.0, TERMINAL_SIDE_PANEL_MIN_HEIGHT),
            760.0
        );
        assert_eq!(
            clamp_terminal_side_panel_height(100.0, 1000.0, TERMINAL_SIDE_PANEL_MIN_HEIGHT),
            TERMINAL_SIDE_PANEL_MIN_HEIGHT
        );
        assert_eq!(
            clamp_terminal_side_panel_height(300.0, 1000.0, 500.0),
            500.0
        );
        assert_eq!(
            clamp_terminal_side_panel_height(5000.0, 4000.0, TERMINAL_SIDE_PANEL_MIN_HEIGHT),
            TERMINAL_SIDE_PANEL_MAX_HEIGHT
        );
        assert_eq!(get_terminal_side_panel_max_height(244.0), 4.0);
        assert_eq!(
            clamp_terminal_side_panel_height(560.0, 244.0, TERMINAL_SIDE_PANEL_MIN_HEIGHT),
            4.0
        );
        assert_eq!(
            clamp_terminal_side_panel_height(560.0, 220.0, TERMINAL_SIDE_PANEL_MIN_HEIGHT),
            0.0
        );
    }

    #[test]
    fn official_auto_open_rules_including_network_devices_and_ssh_banners() {
        assert_eq!(
            resolve_terminal_side_panel_auto_open(false, SidePanelTool::Scripts, true, true),
            None
        );
        assert_eq!(
            resolve_terminal_side_panel_auto_open(true, SidePanelTool::Scripts, false, false),
            Some(SidePanelTool::Scripts)
        );
        assert_eq!(
            resolve_terminal_side_panel_auto_open(true, SidePanelTool::Sftp, false, true),
            None
        );
        // Official default tab order has AI last
        assert_eq!(SidePanelTool::ALL[0], SidePanelTool::Sftp);
        assert_eq!(SidePanelTool::ALL[7], SidePanelTool::AiCatty);

        // Network device distro & SSH vendor banner detection
        for distro in [
            "cisco", "juniper", "huawei", "h3c", "hpe", "mikrotik", "fortinet", "paloalto",
            "zyxel", "ruijie",
        ] {
            let host = AutoOpenSftpHost {
                distro: Some(distro.into()),
                ..Default::default()
            };
            assert!(is_network_device_auto_open_target(Some(&host), None), "{distro}");
            assert!(!should_auto_open_sftp_for_host(Some(&host), None), "{distro}");
        }
        for banner in [
            "SSH-2.0-Cisco-1.25",
            "SSH-2.0-Huawei-1.5",
            "SSH-2.0-Comware-7.1",
            "SSH-2.0-ROSSSH",
            "-",
        ] {
            let opts = AutoOpenSftpHostOptions {
                remote_ssh_version: Some(banner),
                ..Default::default()
            };
            assert!(!should_auto_open_sftp_for_host(None, Some(&opts)), "{banner}");
        }
        let openssh = AutoOpenSftpHostOptions {
            remote_ssh_version: Some("SSH-2.0-OpenSSH_9.6"),
            ..Default::default()
        };
        assert!(should_auto_open_sftp_for_host(None, Some(&openssh)));

        // Explicit opt-in overrides network-device suppression, but not telnet/serial
        let net_host = AutoOpenSftpHost {
            device_type: Some("network".into()),
            auto_open_sftp_panel: Some(true),
            ..Default::default()
        };
        assert_eq!(
            resolve_session_side_panel_auto_open(&ResolveSessionAutoOpenInput {
                protocol: Some("ssh"),
                session_auto_open_side_panel: None,
                host: Some(&net_host),
                remote_ssh_version: None,
                device_class: None,
                terminal_enabled: false,
                terminal_tab: SidePanelTool::Scripts,
                local_enabled: false,
                local_tab: SidePanelTool::Scripts,
                legacy_sftp_enabled: false,
            }),
            Some(SidePanelTool::Sftp)
        );
        assert_eq!(
            resolve_session_side_panel_auto_open(&ResolveSessionAutoOpenInput {
                protocol: Some("telnet"),
                session_auto_open_side_panel: Some("sftp"),
                host: Some(&net_host),
                remote_ssh_version: None,
                device_class: None,
                terminal_enabled: true,
                terminal_tab: SidePanelTool::HostBrowser,
                local_enabled: false,
                local_tab: SidePanelTool::Scripts,
                legacy_sftp_enabled: true,
            }),
            None
        );
        // Non-SFTP tabs still auto-open on network devices
        let net_no_optin = AutoOpenSftpHost {
            device_type: Some("network".into()),
            ..Default::default()
        };
        assert_eq!(
            resolve_session_side_panel_auto_open(&ResolveSessionAutoOpenInput {
                protocol: Some("ssh"),
                session_auto_open_side_panel: None,
                host: Some(&net_no_optin),
                remote_ssh_version: None,
                device_class: None,
                terminal_enabled: true,
                terminal_tab: SidePanelTool::Scripts,
                local_enabled: false,
                local_tab: SidePanelTool::Scripts,
                legacy_sftp_enabled: true,
            }),
            Some(SidePanelTool::Scripts)
        );
    }

    #[test]
    fn official_workspace_tab_remap_promote_demote_and_ownership() {
        use std::collections::{HashMap, HashSet};

        let mut source = HashMap::new();
        source.insert("term-a".to_string(), "ai".to_string());
        source.insert("term-b".to_string(), "sftp".to_string());

        let promote = SidePanelTabRemap::Promote {
            from_tab_ids: vec!["term-a".into(), "term-b".into()],
            to_tab_id: "ws-1".into(),
            preferred_from_tab_id: Some("term-a".into()),
        };
        let promoted = remap_side_panel_tab_map(&source, &promote);
        assert_eq!(promoted.get("ws-1").map(|s| s.as_str()), Some("ai"));
        assert_eq!(promoted.get("term-a").map(|s| s.as_str()), Some("ai"));

        // Demote overwrites stale preferred member entry
        let mut ws_map = HashMap::new();
        ws_map.insert("ws-1".to_string(), "notes".to_string());
        ws_map.insert("term-a".to_string(), "ai".to_string());
        let demote = SidePanelTabRemap::Demote {
            from_tab_id: "ws-1".into(),
            to_tab_ids: vec!["term-a".into(), "term-b".into()],
            preferred_to_tab_id: Some("term-a".into()),
        };
        let demoted = remap_side_panel_tab_map(&ws_map, &demote);
        assert_eq!(demoted.get("term-a").map(|s| s.as_str()), Some("notes"));

        // move_side_panel_tab_map deletes source key
        let moved = move_side_panel_tab_map(&source, &promote);
        assert_eq!(moved.get("ws-1").map(|s| s.as_str()), Some("ai"));
        assert!(!moved.contains_key("term-a"));

        // move_side_panel_tab_set respects owner_tab_ids
        let mut marker = HashSet::new();
        marker.insert("term-b".to_string());
        let mut owners = HashSet::new();
        owners.insert("term-a".to_string());
        owners.insert("term-b".to_string());
        let moved_set = move_side_panel_tab_set(&marker, &promote, Some(&owners));
        assert!(moved_set.contains("term-b"));
        assert!(!moved_set.contains("ws-1"));

        // remap_mounted_side_panel_tab_ids
        let mounted = remap_mounted_side_panel_tab_ids(&["term-a".into()], &promote);
        assert_eq!(mounted, vec!["term-a".to_string(), "ws-1".to_string()]);
    }

    #[test]
    fn official_per_tab_isolation_tab_order_magnify_toggle_and_font_weight() {
        use netcatty_domain::side_panel::{BuiltinSidePanelTool, SidePanelTool as DomainTool};

        // 1. Per-tab layout isolation
        let mut state = SidePanelState::new();
        state.switch_active_tab("tab-a");
        state.open_tool(SidePanelTool::Sftp);
        state.apply(SidePanelAction::SplitPaneWithTool {
            direction: SplitDirection::Vertical,
            tool: SidePanelTool::Notes,
        });
        assert!(state.open);
        assert_eq!(state.active_pane_count(), 2);

        state.switch_active_tab("tab-b");
        assert!(!state.open);
        state.open_tool(SidePanelTool::History);
        assert!(state.open);
        assert_eq!(state.active_pane_count(), 1);
        assert_eq!(state.focused_tool(), Some(SidePanelTool::History));

        state.switch_active_tab("tab-a");
        assert!(state.open);
        assert_eq!(state.active_pane_count(), 2);
        assert_eq!(state.focused_tool(), Some(SidePanelTool::Notes));

        // 2. External trigger toggles closed on 2nd click; Cmd+\ remembers last tab
        state.apply(SidePanelAction::ToggleExternalTool(SidePanelTool::Notes));
        assert!(!state.open);
        assert!(state.last_closed_needs_terminal_refocus);
        state.apply(SidePanelAction::ToggleSidePanel {
            fallback_tool: SidePanelTool::Scripts,
        });
        assert!(state.open);
        assert_eq!(state.focused_tool(), Some(SidePanelTool::Notes));

        // 3. Magnify + dismiss_active_popovers restores overlay
        let pane_id = state.focused_pane_id.clone();
        state.apply(SidePanelAction::MagnifyPane(pane_id));
        assert!(state.magnified_pane_for_active_tab().is_some());
        assert!(state.dismiss_active_popovers());
        assert!(state.magnified_pane_for_active_tab().is_none());

        // 4. Tab order normalize, reorder before/after, plugin auto-insert after sftp, require_reachable
        let norm = normalize_terminal_side_panel_tab_order(Some(&["scripts", "bad-tab"]));
        assert_eq!(domain_tool_id(&norm[0]), "scripts");
        assert_eq!(domain_tool_id(&norm[1]), "sftp");
        assert_eq!(norm.len(), 8);

        let default_order: Vec<DomainTool> = SidePanelTool::ALL.iter().map(|t| (*t).into()).collect();
        let moved_before = reorder_terminal_side_panel_tab(&default_order, "notes", "scripts", false);
        assert_eq!(domain_tool_id(&moved_before[2]), "notes");
        assert_eq!(domain_tool_id(&moved_before[3]), "scripts");

        let moved_after = reorder_terminal_side_panel_tab(&default_order, "scripts", "ai", true);
        assert_eq!(domain_tool_id(moved_after.last().unwrap()), "scripts");

        let plugin_tool = DomainTool::PluginView("plugin-view:db-inspector".into());
        state.tab_layout.sync_plugin_tools(&[plugin_tool.clone()]);
        assert_eq!(state.tab_layout.order[1], plugin_tool);

        // 5. Remote desktop protocol filters toolbar to AI + Notes + plugin pages (+ companion SFTP)
        state.plugin_pages.push(SidePanelPluginPage {
            tool: plugin_tool.clone(),
            plugin_id: "db".into(),
            view_id: "inspector".into(),
            plugin_name: "DB".into(),
            title: "Inspector".into(),
        });
        state.focused_session_protocol = Some("rdp".into());
        state.remote_desktop_companion_sftp = false;
        let desktop_tools = state.available_domain_tools();
        assert!(desktop_tools.contains(&DomainTool::Builtin(BuiltinSidePanelTool::Ai)));
        assert!(desktop_tools.contains(&DomainTool::Builtin(BuiltinSidePanelTool::Notes)));
        assert!(desktop_tools.contains(&plugin_tool));
        assert!(!desktop_tools.iter().any(|tool| matches!(
            tool,
            DomainTool::Builtin(
                BuiltinSidePanelTool::Sftp
                    | BuiltinSidePanelTool::Browser
                    | BuiltinSidePanelTool::Scripts
                    | BuiltinSidePanelTool::History
                    | BuiltinSidePanelTool::Theme
                    | BuiltinSidePanelTool::System
            )
        )));
        state.remote_desktop_companion_sftp = true;
        let with_sftp = state.available_domain_tools();
        assert!(with_sftp.contains(&DomainTool::Builtin(BuiltinSidePanelTool::Sftp)));
        assert!(with_sftp.contains(&plugin_tool));
        assert_eq!(with_sftp.len(), 4);
        state.focused_session_protocol = Some("VNC".into());
        assert!(state.is_focused_remote_desktop());
        assert!(state.available_domain_tools().contains(&plugin_tool));

        // 6. Shell width helper (AI force-hide + preview)
        assert_eq!(
            get_terminal_side_panel_shell_width(
                Some(&DomainTool::Builtin(BuiltinSidePanelTool::Ai)),
                true,
                true,
                None,
                420.0
            ),
            0.0
        );
        assert_eq!(
            get_terminal_side_panel_shell_width(
                Some(&DomainTool::Builtin(BuiltinSidePanelTool::Sftp)),
                true,
                true,
                Some(512.0),
                420.0
            ),
            512.0
        );

        // 7. Theme font size 10..=32 + font weight 100..=900
        assert_eq!(state.theme_font.font_size, 14.0);
        state.apply(SidePanelAction::ThemeFontSizeDelta(50.0));
        assert_eq!(state.theme_font.font_size, 32.0);
        state.apply(SidePanelAction::ThemeSetFontWeight(700));
        assert_eq!(state.theme_font.font_weight, 700);
        assert!(state.theme_font.font_weight_overridden);
        state.apply(SidePanelAction::ThemeResetFontWeight);
        assert_eq!(state.theme_font.font_weight, 400);
        assert!(!state.theme_font.font_weight_overridden);

        // 8. Toggle & AI Note Artifact intents
        assert_eq!(
            resolve_ai_side_panel_toggle_intent(Some(&DomainTool::Builtin(
                BuiltinSidePanelTool::Ai
            ))),
            AiSidePanelToggleIntent::CloseTerminalSidePanel
        );
        assert_eq!(
            resolve_scripts_side_panel_shortcut_intent(Some(&DomainTool::Builtin(
                BuiltinSidePanelTool::Scripts
            ))),
            SidePanelToggleIntent::Close
        );
        assert_eq!(
            resolve_ai_note_artifact_panel_intent(
                Some("tab-1"),
                Some(&DomainTool::Builtin(BuiltinSidePanelTool::Ai)),
                "note-42"
            ),
            AiNoteArtifactPanelIntent::OpenNotesSidePanel {
                tab_id: "tab-1".into(),
                note_id: "note-42".into(),
                return_panel: Some(DomainTool::Builtin(BuiltinSidePanelTool::Ai)),
            }
        );
    }
}

#[::core::prelude::v1::test]
fn panel_preset_mounts_background_tools_without_switching_focus() {
    use super::state::{SidePanelState, SidePanelTool};
    use netcatty_domain::side_panel::preset;
    let mut state = SidePanelState::default();
    state.switch_active_tab("a");
    state.open_tool(SidePanelTool::Notes);
    let layout = preset::decode(r#"{"version":1,"layout":{"focusedPaneId":"y","root":{"id":"s","type":"split","direction":"horizontal","sizes":[0.3,0.7],"children":[{"id":"x","type":"pane","tool":"sftp"},{"id":"y","type":"pane","tool":"history"}]}}}"#).unwrap();
    state.mount_initial_layout("b".into(), layout.clone());
    state.mount_initial_layout("a".into(), layout);
    assert_eq!(state.active_tab_id, "a");
    assert_eq!(state.panes[0].tool, SidePanelTool::Notes);
    state.switch_active_tab("b");
    assert_eq!(state.focused_pane_id, "y");
    assert_eq!(state.panes.len(), 2);
    assert_eq!(state.mounted_tabs_by_tool[&SidePanelTool::Sftp], ["b"]);
}

#[::core::prelude::v1::test]
fn per_tab_system_manager_state_is_retained_across_tab_switches_and_pruned() {
    use super::state::{SidePanelState, SystemManagerTab};
    let mut state = SidePanelState::default();
    let saved = serde_json::json!({"order": ["processes", "overview"]});
    state.system.tab_layout = saved.clone();
    state.switch_active_tab("tab-a");
    state.system.active_tab = SystemManagerTab::Processes;
    state.system.filter_query = "nginx".into();

    state.switch_active_tab("tab-b");
    assert_eq!(state.system.tab_layout, saved);
    let updated = serde_json::json!({"order": [], "placement": {"ports": "collapse"}});
    state.apply(super::state::SidePanelAction::SystemSetTabLayout(updated.clone()));
    assert_eq!(state.system.active_tab, SystemManagerTab::Overview);
    assert!(state.system.filter_query.is_empty());
    state.system.active_tab = SystemManagerTab::Docker;
    state.system.filter_query = "redis".into();

    // Switching back to tab-a restores its exact SystemManager subtab & search.
    state.switch_active_tab("tab-a");
    assert_eq!(state.system.tab_layout, updated);
    assert_eq!(state.system.active_tab, SystemManagerTab::Processes);
    assert_eq!(state.system.filter_query, "nginx");

    // Switching back to tab-b restores Docker subtab & search.
    state.switch_active_tab("tab-b");
    assert_eq!(state.system.active_tab, SystemManagerTab::Docker);
    assert_eq!(state.system.filter_query, "redis");

    // Pruning removes closed tab-a's retained snapshot.
    let valid: std::collections::HashSet<String> = ["tab-b".to_string()].into_iter().collect();
    state.prune_tabs(&valid);
    assert!(!state.tab_system_states.contains_key("tab-a"));
}

#[::core::prelude::v1::test]
fn toolbar_popover_keyboard_stepping_clamps_and_resets_on_close() {
    use super::state::{SidePanelAction, SidePanelState, SidePanelToolbarPopover};
    let mut state = SidePanelState::default();
    state.apply(SidePanelAction::ToggleToolbarPopover(
        SidePanelToolbarPopover::DockSelect,
    ));
    assert_eq!(state.popover_selected_index, Some(1));

    state.apply(SidePanelAction::StepToolbarPopover(1));
    assert_eq!(state.popover_selected_index, Some(2));
    state.apply(SidePanelAction::StepToolbarPopover(5));
    assert_eq!(state.popover_selected_index, Some(2)); // DockSelect has 3 items (0..=2)
    state.apply(SidePanelAction::StepToolbarPopover(-10));
    assert_eq!(state.popover_selected_index, Some(0));

    state.apply(SidePanelAction::StepToolbarPopover(1));
    assert_eq!(state.popover_selected_index, Some(1));
    assert!(state.dismiss_active_popovers());
    assert!(state.toolbar_popover.is_none());
    assert_eq!(state.popover_selected_index, None);
}

#[::core::prelude::v1::test]
fn sftp_sidebar_host_picker_query_updates_and_resets_on_switch() {
    use super::state::{SidePanelAction, SidePanelState};
    let mut state = SidePanelState::default();
    state.apply(SidePanelAction::SftpToggleHostPicker);
    assert!(state.sftp.host_picker_open);
    state.apply(SidePanelAction::SftpSetHostPickerQuery("prod".into()));
    assert_eq!(state.sftp.host_picker_query, "prod");

    state.apply(SidePanelAction::SftpSwitchHost(Some("host-1".into())));
    assert!(!state.sftp.host_picker_open);
    assert!(state.sftp.host_picker_query.is_empty());
}

#[::core::prelude::v1::test]
fn per_tab_ai_and_sftp_sidebar_states_and_multi_tabs_stay_isolated() {
    use super::state::{SidePanelState, SidePanelTabRemap};
    let mut state = SidePanelState::default();
    state.switch_active_tab("term-1");
    state.ai.model_id = "claude-sonnet-4".into();
    state.sftp.cwd = "/var/www".into();
    let tab2 = state.sftp.add_sidebar_tab("Logs", Some("host-1".into()));
    state.sftp.cwd = "/var/log".into();
    assert_eq!(state.sftp.sidebar_tabs.len(), 2);

    // Switch back to tab 1 within term-1 SFTP sidebar -> restores /var/www.
    assert!(state.sftp.select_sidebar_tab("sftp-tab-1"));
    assert_eq!(state.sftp.cwd, "/var/www");
    assert!(state.sftp.select_sidebar_tab(&tab2));
    assert_eq!(state.sftp.cwd, "/var/log");

    // Switch to term-2 -> completely isolated AI & SFTP state.
    state.switch_active_tab("term-2");
    assert_eq!(state.sftp.sidebar_tabs.len(), 1);
    assert!(state.sftp.cwd.is_empty());
    state.ai.model_id = "gpt-5".into();
    state.sftp.cwd = "/home/ops".into();

    // Workspace remap moves term-1 -> ws-1 preserving retained AI + SFTP snapshots.
    let remap = SidePanelTabRemap::Promote {
        from_tab_ids: vec!["term-1".into()],
        to_tab_id: "ws-1".into(),
        preferred_from_tab_id: None,
    };
    state.apply_workspace_tab_remap(&remap);
    state.switch_active_tab("ws-1");
    assert_eq!(state.ai.model_id, "claude-sonnet-4");
    assert_eq!(state.sftp.sidebar_tabs.len(), 2);
    assert_eq!(state.sftp.cwd, "/var/log");

    // Closing active sidebar tab restores neighbor cwd; cannot close last tab.
    assert!(state.sftp.close_sidebar_tab(&tab2));
    assert_eq!(state.sftp.cwd, "/var/www");
    assert!(!state.sftp.close_sidebar_tab("sftp-tab-1"));
}

#[::core::prelude::v1::test]
fn side_panel_toggle_shortcut_uses_host_aware_sftp_or_scripts_fallback_sidepanel_055() {
    use super::state::{SidePanelState, SidePanelTool};

    // 1. SSH host with no remembered last_tab -> opens Sftp (not AiCatty).
    let mut state = SidePanelState::default();
    state.switch_active_tab("ssh-tab");
    state.focused_session_protocol = Some("ssh".into());
    state.toggle_side_panel_for_tab(SidePanelTool::AiCatty);
    assert!(state.open);
    assert_eq!(state.focused_tool(), Some(SidePanelTool::Sftp));

    // Closing remembers Sftp; toggling again reopens Sftp on SSH.
    state.toggle_side_panel_for_tab(SidePanelTool::AiCatty);
    assert!(!state.open);
    state.toggle_side_panel_for_tab(SidePanelTool::AiCatty);
    assert!(state.open);
    assert_eq!(state.focused_tool(), Some(SidePanelTool::Sftp));

    // 2. Local terminal with no remembered last_tab -> opens Scripts (not AiCatty).
    state.switch_active_tab("local-tab");
    state.focused_session_protocol = Some("local".into());
    state.toggle_side_panel_for_tab(SidePanelTool::AiCatty);
    assert!(state.open);
    assert_eq!(state.focused_tool(), Some(SidePanelTool::Scripts));

    // 3. Switching back to remembered Sftp tab after protocol becomes local falls back to Scripts.
    state.switch_active_tab("ssh-tab");
    state.toggle_side_panel_for_tab(SidePanelTool::AiCatty); // closes
    assert!(!state.open);
    state.focused_session_protocol = Some("local".into());
    state.toggle_side_panel_for_tab(SidePanelTool::AiCatty);
    assert!(state.open);
    assert_eq!(state.focused_tool(), Some(SidePanelTool::Scripts));

    // 4. Remote desktop without companion SFTP falls back to AiCatty; with companion SFTP opens Sftp.
    state.switch_active_tab("rdp-tab");
    state.focused_session_protocol = Some("rdp".into());
    state.remote_desktop_companion_sftp = false;
    state.toggle_side_panel_for_tab(SidePanelTool::AiCatty);
    assert!(state.open);
    assert_eq!(state.focused_tool(), Some(SidePanelTool::AiCatty));
    state.toggle_side_panel_for_tab(SidePanelTool::AiCatty); // closes
    state.switch_active_tab("rdp-companion-tab");
    state.focused_session_protocol = Some("rdp".into());
    state.remote_desktop_companion_sftp = true;
    state.toggle_side_panel_for_tab(SidePanelTool::AiCatty);
    assert!(state.open);
    assert_eq!(state.focused_tool(), Some(SidePanelTool::Sftp));
}

#[::core::prelude::v1::test]
fn switch_active_tab_preserves_window_scoped_ai_context_while_isolating_per_tab_state() {
    use super::state::{AiPermissionMode, SidePanelState};
    let mut state = SidePanelState::default();
    state.ai.vault_dir = Some(std::path::PathBuf::from("/tmp/vault"));
    state.ai.settings_dir = Some(std::path::PathBuf::from("/tmp/settings"));
    state.ai.permission_mode = AiPermissionMode::Auto;
    state.ai.model_id = "claude-sonnet-4".into();
    state.ai.active_session_id = "chat-default".into();

    state.switch_active_tab("vault");
    assert_eq!(state.ai.vault_dir.as_deref(), Some(std::path::Path::new("/tmp/vault")));
    assert_eq!(state.ai.settings_dir.as_deref(), Some(std::path::Path::new("/tmp/settings")));
    assert_eq!(state.ai.permission_mode, AiPermissionMode::Auto);
    assert!(state.ai.model_id.is_empty());
    assert!(state.ai.active_session_id.is_empty());

    // Changing global permission mode on tab B carries back when returning to tab A.
    state.ai.permission_mode = AiPermissionMode::Observer;
    state.ai.model_id = "gpt-5".into();
    state.switch_active_tab("default");
    assert_eq!(state.ai.vault_dir.as_deref(), Some(std::path::Path::new("/tmp/vault")));
    assert_eq!(state.ai.permission_mode, AiPermissionMode::Observer);
    assert_eq!(state.ai.model_id, "claude-sonnet-4");
    assert_eq!(state.ai.active_session_id, "chat-default");
}


