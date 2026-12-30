//! Wire `domain/closedTabHistory.ts` into tab close / Cmd|Ctrl+Shift+T reopen.

use super::*;
use crate::runtime::workspace_runtime::RestoredWorkspace;
use netcatty_domain::closed_tab_history::{
    create_closed_session_entry, create_closed_workspace_entry, materialize_closed_tab_entry,
    pop_closed_tab_entry, push_closed_tab_entry, ClosedTabEntry, ClosedWorkspaceTabEntry,
    CreateClosedSessionOptions, CreateClosedWorkspaceOptions, LiveHostRefresh,
    MaterializeClosedTabOptions, ReopenClosedTabMaterialized, DEFAULT_CLOSED_TAB_HISTORY_LIMIT,
    LOCAL_TERMINAL_HOST_ID,
};
use netcatty_domain::workspace::{
    SplitDirection as DomainSplitDirection, WorkspaceNode, WorkspaceViewMode as DomainViewMode,
};
use netcatty_terminal::workspace::{
    SplitDirection as TerminalSplitDirection, SplitWorkspaceNode,
    WorkspaceViewMode as TerminalViewMode,
};
use std::collections::{BTreeMap, HashSet};

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn to_domain_direction(direction: TerminalSplitDirection) -> DomainSplitDirection {
    direction.to_domain()
}

fn to_terminal_direction(direction: DomainSplitDirection) -> TerminalSplitDirection {
    TerminalSplitDirection::from_domain(direction)
}

fn to_domain_view_mode(mode: TerminalViewMode) -> DomainViewMode {
    match mode {
        TerminalViewMode::Split => DomainViewMode::Split,
        TerminalViewMode::Focus => DomainViewMode::Focus,
    }
}

fn to_terminal_view_mode(mode: DomainViewMode) -> TerminalViewMode {
    match mode {
        DomainViewMode::Split => TerminalViewMode::Split,
        DomainViewMode::Focus => TerminalViewMode::Focus,
    }
}

fn to_domain_root(node: &SplitWorkspaceNode) -> WorkspaceNode {
    match node {
        SplitWorkspaceNode::Pane { id, session_id } => WorkspaceNode::Pane {
            id: id.clone(),
            session_id: session_id.clone(),
        },
        SplitWorkspaceNode::Split {
            id,
            direction,
            children,
            sizes,
        } => WorkspaceNode::Split {
            id: id.clone(),
            direction: to_domain_direction(*direction),
            children: children.iter().map(to_domain_root).collect(),
            sizes: sizes.clone(),
        },
    }
}

fn to_terminal_root(node: &WorkspaceNode) -> SplitWorkspaceNode {
    match node {
        WorkspaceNode::Pane { id, session_id } => SplitWorkspaceNode::Pane {
            id: id.clone(),
            session_id: session_id.clone(),
        },
        WorkspaceNode::Split {
            id,
            direction,
            children,
            sizes,
        } => SplitWorkspaceNode::Split {
            id: id.clone(),
            direction: to_terminal_direction(*direction),
            children: children.iter().map(to_terminal_root).collect(),
            sizes: sizes.clone(),
        },
    }
}

fn restored_from_closed_workspace(entry: &ClosedWorkspaceTabEntry) -> RestoredWorkspace {
    let mut panes = BTreeMap::new();
    for session in &entry.sessions {
        panes.insert(session.tab_id.clone(), session.clone());
    }
    RestoredWorkspace {
        root: to_terminal_root(&entry.root),
        focused_session_id: entry.focused_session_id.clone().unwrap_or_default(),
        view_mode: to_terminal_view_mode(entry.view_mode),
        focus_session_order: entry.focus_session_order.clone(),
        local_mount_order: Vec::new(),
        awaiting_reconnect: Vec::new(),
        explicit_workspace: entry.explicit_workspace || entry.sessions.len() > 1,
        generated_title: entry.generated_title == Some(true),
        panes,
        custom_name: (entry.auto_title != Some(true)
            && entry.generated_title != Some(true)
            && !entry.title.is_empty()).then(|| entry.title.clone()),
        anchor_chat_id: entry.anchor_chat_id.clone(),
        session_names: entry.session_names.clone(),
        session_charsets: entry.session_charsets.clone(),
        session_font_sizes: entry.session_font_sizes.clone(),
    }
}

fn restored_from_closed_session(
    session: &netcatty_domain::models::settings::SessionRestoreTab,
) -> RestoredWorkspace {
    let sid = session.tab_id.clone();
    RestoredWorkspace {
        root: SplitWorkspaceNode::pane(sid.clone()),
        focused_session_id: sid.clone(),
        view_mode: TerminalViewMode::Split,
        focus_session_order: Vec::new(),
        local_mount_order: Vec::new(),
        awaiting_reconnect: Vec::new(),
        explicit_workspace: false,
        generated_title: false,
        panes: BTreeMap::from([(sid, session.clone())]),
        custom_name: None,
        anchor_chat_id: None,
        session_names: BTreeMap::new(),
        session_charsets: BTreeMap::new(),
        session_font_sizes: BTreeMap::new(),
    }
}

impl NetcattyShell {
    pub(super) fn record_closed_tab_history(&mut self, tab_id: &str, cx: &App) {
        let Some(tab) = self.tabs.iter().find(|tab| tab.id == tab_id).cloned() else {
            return;
        };
        if matches!(tab.kind, WorkTabKind::Log) {
            return;
        }
        let closed_at_ms = now_ms();
        if matches!(tab.kind, WorkTabKind::Rdp | WorkTabKind::Vnc) {
            let protocol = match tab.kind {
                WorkTabKind::Rdp => "rdp",
                WorkTabKind::Vnc => "vnc",
                _ => unreachable!(),
            };
            let selected_port = self
                .selected_protocol_ports
                .get(tab_id)
                .map(|(_, port)| *port);
            let source = self.desktop_targets.get(tab_id).and_then(|t| t.clone_source());
            let selected_port = source.as_ref().and_then(|d| d.target.port).or(selected_port);
            let pane = netcatty_domain::models::settings::SessionRestoreTab {
                desktop_companion: source.as_ref().and_then(|d| d.companion.clone()),
                ephemeral_host: tab.host_id.is_none(),
                require_fresh_connection: source.as_ref().is_some_and(|d| d.require_fresh_connection),
                network_target: source.map(|d| d.target),
                ssh_transport: None,
                serial_config: None,
                local: Default::default(),
                tab_id: tab.id.clone(),
                selected_port,
                title: tab.title.clone(),
                protocol: protocol.to_owned(),
                host_id: tab.host_id.clone(),
                address: tab.address.clone(),
                distro: tab.distro.clone(),
                last_cwd: None,
            };
            let entry = create_closed_session_entry(
                &pane,
                tab_id,
                closed_at_ms,
                CreateClosedSessionOptions::default(),
            )
            .map(ClosedTabEntry::Session);
            self.closed_tab_history = push_closed_tab_entry(
                std::mem::take(&mut self.closed_tab_history),
                entry,
                DEFAULT_CLOSED_TAB_HISTORY_LIMIT,
            );
            return;
        }
        let Some(saved) = self.snapshot_terminal_workspace(tab_id, cx) else {
            return;
        };
        let is_workspace = saved.explicit_workspace
            || saved.root.pane_count() > 1
            || self.workspace_tab_ids.contains(tab_id);
        let entry = if is_workspace {
            let options = CreateClosedWorkspaceOptions {
                closed_at_ms,
                title: saved
                    .custom_name
                    .clone()
                    .filter(|title| !title.is_empty())
                    .unwrap_or_else(|| tab.title.clone()),
                auto_title: Some(saved.custom_name.is_none()),
                generated_title: Some(saved.generated_title),
                view_mode: to_domain_view_mode(saved.view_mode),
                snippet_id: None,
                focused_session_id: (!saved.focused_session_id.is_empty())
                    .then(|| saved.focused_session_id.clone()),
                focus_session_order: saved.focus_session_order.clone(),
                session_font_sizes: saved.session_font_sizes.clone(),
                session_charsets: saved.session_charsets.clone(),
                session_names: saved.session_names.clone(),
                explicit_workspace: saved.explicit_workspace || saved.root.pane_count() > 1,
                anchor_chat_id: saved.anchor_chat_id.clone(),
            };
            let sessions = saved.panes.values().cloned().collect::<Vec<_>>();
            create_closed_workspace_entry(&to_domain_root(&saved.root), sessions, options).map(
                |mut entry| {
                    entry.source_id = tab_id.to_owned();
                    ClosedTabEntry::Workspace(entry)
                },
            )
        } else {
            let Some((sid, pane)) = saved.panes.iter().next() else {
                return;
            };
            create_closed_session_entry(
                pane,
                tab_id,
                closed_at_ms,
                CreateClosedSessionOptions {
                    last_cwd: pane.last_cwd.as_deref(),
                },
            )
            .map(|mut entry| {
                entry.font_size = saved.session_font_sizes.get(sid).copied();
                entry.charset = saved.session_charsets.get(sid).cloned();
                entry.custom_name = saved.session_names.get(sid).cloned();
                ClosedTabEntry::Session(entry)
            })
        };
        self.closed_tab_history = push_closed_tab_entry(
            std::mem::take(&mut self.closed_tab_history),
            entry,
            DEFAULT_CLOSED_TAB_HISTORY_LIMIT,
        );
    }

    fn available_host_ids_for_reopen(&self) -> HashSet<String> {
        let mut ids = HashSet::new();
        if let Some(vault) = self.vault_runtime.as_ref() {
            for host in &vault.payload().hosts {
                ids.insert(host.id.clone());
            }
        }
        ids
    }

    fn live_hosts_for_reopen(&self) -> BTreeMap<String, LiveHostRefresh> {
        let mut hosts = BTreeMap::new();
        if let Some(vault) = self.vault_runtime.as_ref() {
            for host in &vault.payload().hosts {
                hosts.insert(
                    host.id.clone(),
                    LiveHostRefresh {
                        label: host.label.clone(),
                        hostname: host.hostname.clone(),
                        username: host.username.clone(),
                        port: host.port,
                    },
                );
            }
        }
        hosts
    }

    fn mount_reopened_workspace(
        &mut self,
        tab_id: String,
        title: String,
        kind: WorkTabKind,
        host_id: Option<String>,
        address: Option<String>,
        distro: Option<String>,
        saved: RestoredWorkspace,
        local: Option<netcatty_domain::models::settings::RestoredLocalShell>,
        cx: &mut Context<Self>,
    ) {
        if saved.explicit_workspace || saved.root.pane_count() > 1 {
            self.workspace_tab_ids.insert(tab_id.clone());
        }
        if let Some(local) = local {
            self.local_sessions.insert(tab_id.clone(), local);
        }
        if let Some((protocol, port)) = saved
            .panes
            .values()
            .next()
            .and_then(|pane| HostProtocol::from_name(&pane.protocol).zip(pane.selected_port))
        {
            self.selected_protocol_ports
                .insert(tab_id.clone(), (protocol, port));
        }
        let tab = WorkTabItem {
            id: tab_id.clone(),
            title,
            kind,
            distro,
            host_id,
            address,
            status: SessionStatus::Connecting,
        };
        self.tabs.push(tab.clone());
        if tab.kind.remote_desktop_protocol().is_some() {
            if let Some(target) = saved.panes.values().next()
                .and_then(super::remote_desktop_launch::DesktopSessionTarget::restore_clone)
            {
                self.desktop_targets.insert(tab_id.clone(), target);
            }
        } else {
            self.restored_workspaces.insert(tab_id.clone(), saved);
        }
        self.set_active_tab_id(tab_id);
        self.ensure_live_session_for_tab(&tab, cx);
        self.persist_session_tabs(cx);
        cx.notify();
    }

    pub(super) fn reopen_last_closed_tab(&mut self, cx: &mut Context<Self>) -> bool {
        if self.app_locked {
            return false;
        }
        let available = self.available_host_ids_for_reopen();
        let (entry, next) = pop_closed_tab_entry(
            std::mem::take(&mut self.closed_tab_history),
            Some(&available),
        );
        self.closed_tab_history = next;
        let Some(entry) = entry else {
            return false;
        };
        let hosts = self.live_hosts_for_reopen();
        let Some(materialized) = materialize_closed_tab_entry(
            entry,
            MaterializeClosedTabOptions {
                hosts_by_id: Some(&hosts),
            },
        ) else {
            return false;
        };
        match materialized {
            ReopenClosedTabMaterialized::Session { tab_id, session, font_size, charset, custom_name } => {
                let kind = if session.protocol == "local" {
                    WorkTabKind::Local
                } else if session.protocol == "rdp" {
                    WorkTabKind::Rdp
                } else if session.protocol == "vnc" {
                    WorkTabKind::Vnc
                } else {
                    WorkTabKind::Ssh
                };
                let local = (session.protocol == "local").then(|| session.local.clone());
                let host_id = session.host_id.clone().filter(|id| {
                    !id.is_empty() && id != LOCAL_TERMINAL_HOST_ID
                });
                let address = session.address.clone();
                let distro = session.distro.clone();
                let title = custom_name.clone().unwrap_or_else(|| session.title.clone());
                let mut saved = restored_from_closed_session(&session);
                if let Some(name) = custom_name {
                    saved.session_names.insert(session.tab_id.clone(), name);
                }
                if let Some(encoding) = charset {
                    saved.session_charsets.insert(session.tab_id.clone(), encoding);
                }
                if let Some(size) = font_size {
                    saved.session_font_sizes.insert(session.tab_id.clone(), size);
                }
                self.mount_reopened_workspace(
                    tab_id, title, kind, host_id, address, distro, saved, local, cx,
                );
                true
            }
            ReopenClosedTabMaterialized::Workspace { tab_id, entry } => {
                let primary = entry.sessions.first().cloned();
                let kind = primary
                    .as_ref()
                    .map(|session| {
                        if session.protocol == "local" {
                            WorkTabKind::Local
                        } else {
                            WorkTabKind::Ssh
                        }
                    })
                    .unwrap_or(WorkTabKind::Local);
                let host_id = primary
                    .as_ref()
                    .and_then(|session| session.host_id.clone())
                    .filter(|id| !id.is_empty() && id != LOCAL_TERMINAL_HOST_ID);
                let address = primary.as_ref().and_then(|session| session.address.clone());
                let distro = primary.as_ref().and_then(|session| session.distro.clone());
                let local = primary
                    .as_ref()
                    .filter(|session| session.protocol == "local")
                    .map(|session| session.local.clone());
                let title = entry.title.clone();
                let saved = restored_from_closed_workspace(&entry);
                self.mount_reopened_workspace(
                    tab_id, title, kind, host_id, address, distro, saved, local, cx,
                );
                true
            }
        }
    }

    pub(super) fn on_reopen_closed_tab_action(
        &mut self,
        _: &ReopenClosedTabAction,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = self.reopen_last_closed_tab(cx);
    }
}

#[cfg(all(test, feature = "ui-tests", unix))]
mod tests {
    use super::super::terminal_emulation_tests::wait;
    use super::super::ui_test_support::window;
    use super::*;
    use gpui_kit::test::TestWindowExt;

    #[::core::prelude::v1::test]
    fn repeated_tab_close_releases_terminal_and_workspace_views() {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = window(root.path());
        let mut closed = Vec::new();
        for _ in 0..12 {
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| s.start_local_tab(None, cx));
                w.render_frame(cx);
            });
            let (tab, workspace, terminal) = ui.read(|cx| {
                let s = shell.read(cx);
                let id = &s.active_tab_id;
                let view = s.workspace_controller.get_workspace(id).unwrap();
                let sid = &view.read(cx).root.collect_session_ids()[0];
                let terminal = s.workspace_controller.sessions.get_session(sid).unwrap();
                (id.clone(), view.downgrade(), terminal.downgrade())
            });
            closed.push((workspace, terminal));
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| s.close_tab(&tab, cx));
                w.render_frame(cx);
            });
            ui.run_until_parked();
        }
        wait(&mut ui, "closed tabs should retain only their reopen metadata", |_| {
            closed.iter().all(|(view, session)| {
                view.upgrade().is_none() && session.upgrade().is_none()
            })
        });
    }

    #[::core::prelude::v1::test]
    fn reopen_closed_tab_keeps_each_terminal_encoding_under_fresh_ids() {
        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(root.path());
        app.background_executor.allow_parking();
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            for count in [1, 3] {
                s.start_local_tab(None, cx);
                for _ in 1..count {
                    s.on_split_action(true, cx);
                }
                let tab = s.active_tab_id.clone();
                let ws = s.workspace_controller.get_workspace(&tab).unwrap();
                let original = ws.read(cx).root.collect_session_ids();
                assert_eq!(original.len(), count);
                let charsets = ["gb18030", "windows-1252", "utf-8"];
                for (id, charset) in original.iter().zip(charsets) {
                    let session = ws.read(cx).session(id, cx).unwrap();
                    session.update(cx, |s, cx| s.set_encoding(charset, cx));
                }
                drop(ws);
                s.close_tab(&tab, cx);
                assert!(s.reopen_last_closed_tab(cx));
                let restored = s.workspace_controller.get_workspace(&s.active_tab_id).unwrap();
                let ids = restored.read(cx).root.collect_session_ids();
                assert_eq!(ids.len(), count);
                for (id, charset) in ids.iter().zip(charsets) {
                    assert!(!original.contains(id));
                    let session = restored.read(cx).session(id, cx).unwrap();
                    assert_eq!(session.read(cx).encoding, charset, "panes={count}");
                }
            }
            s.workspace_controller.close_all(cx);
        }));
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn reopen_closed_tab_restores_last_local_shell_lifo() {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = window(root.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| s.on_new_local_shell_action(&NewLocalShellAction, w, cx));
            w.render_frame(cx);
        });
        wait(&mut ui, "local tab opens", |ui| {
            ui.update(|_, cx| {
                shell
                    .read(cx)
                    .tabs
                    .iter()
                    .any(|tab| tab.kind == WorkTabKind::Local)
            })
        });
        let closed_id = ui.update(|_, cx| {
            shell
                .read(cx)
                .tabs
                .iter()
                .rev()
                .find(|tab| tab.kind == WorkTabKind::Local)
                .map(|tab| tab.id.clone())
                .expect("local tab")
        });
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| s.close_tab(&closed_id, cx));
            w.render_frame(cx);
        });
        wait(&mut ui, "local tab closed into history", |ui| {
            ui.update(|_, cx| {
                let shell = shell.read(cx);
                !shell.tabs.iter().any(|tab| tab.id == closed_id) && !shell.closed_tab_history.is_empty()
            })
        });
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.on_reopen_closed_tab_action(&ReopenClosedTabAction, w, cx)
            });
            w.render_frame(cx);
        });
        wait(&mut ui, "reopened local tab mounts", |ui| {
            ui.update(|_, cx| {
                let shell = shell.read(cx);
                shell
                    .tabs
                    .iter()
                    .any(|tab| tab.kind == WorkTabKind::Local && tab.id != closed_id)
                    && shell.closed_tab_history.is_empty()
            })
        });
    }
}
