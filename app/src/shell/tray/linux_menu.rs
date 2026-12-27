use super::*;
use crate::chrome::vault::port_forwarding::ForwardRuleType;
use linux::{Choice, Menu};
use netcatty_transport::types::PortForwardStatus;

pub(super) fn snapshot(cx: &App) -> Menu {
    let mut menu = Menu::default();
    let Some(owner) = cx.global::<Tray>().owner.upgrade() else {
        return menu;
    };
    let shell = owner.read(cx);
    if shell.app_locked {
        return menu;
    }
    for tab in &shell.tabs {
        if let Some(ws) = shell.workspace_controller.get_workspace(&tab.id) {
            for id in ws.read(cx).root.collect_session_ids() {
                if let Some(session) = shell.workspace_controller.sessions.get_session(&id) {
                    let session = session.read(cx);
                    let status = match session.status {
                        netcatty_terminal::SessionStatus::Connected => "Connected",
                        netcatty_terminal::SessionStatus::Connecting
                        | netcatty_terminal::SessionStatus::Reconnecting => "Connecting",
                        _ => "Disconnected",
                    };
                    menu.sessions.push((
                        format!("  {}  ({status})", session.label),
                        Choice::Session(tab.id.clone(), id),
                    ));
                }
            }
        } else if tab.kind.remote_desktop_protocol().is_some() {
            let status = match tab.status {
                SessionStatus::Connected => "Connected",
                SessionStatus::Connecting => "Connecting",
                _ => "Disconnected",
            };
            menu.sessions.push((
                format!("  {}  ({status})", tab.title),
                Choice::Session(tab.id.clone(), tab.id.clone()),
            ));
        }
    }
    let forwarding = &shell.vault_subpages.port_forwarding;
    for rule in &forwarding.rules {
        let status = forwarding
            .live
            .get(&rule.id)
            .map(|s| s.status)
            .unwrap_or(if rule.active {
                PortForwardStatus::Active
            } else {
                PortForwardStatus::Inactive
            });
        let label = if rule.label.is_empty() {
            rule.remote_target.as_ref().map_or_else(
                || rule.local_port.to_string(),
                |to| format!("{} → {to}", rule.local_port),
            )
        } else {
            rule.label.clone()
        };
        let kind = match rule.rule_type {
            ForwardRuleType::Local => "L",
            ForwardRuleType::Remote => "R",
            ForwardRuleType::Dynamic => "D",
        };
        let status = match status {
            PortForwardStatus::Active => "Active",
            PortForwardStatus::Connecting | PortForwardStatus::Reconnecting => "Connecting",
            PortForwardStatus::Inactive => "Inactive",
            PortForwardStatus::Error => "Error",
        };
        menu.forwards.push((
            format!("  [{kind}] {label}  ({status})"),
            (status != "Connecting").then(|| Choice::Forward(rule.id.clone(), status != "Active")),
        ));
    }
    menu
}

pub(super) fn refresh(cx: &mut App) {
    if let Some(icon) = cx.try_global::<Tray>().and_then(|t| t.icon.as_ref()) {
        icon.update(snapshot(cx));
    }
}

pub(super) fn act(choice: Choice, cx: &mut App) {
    let tray = cx.global::<Tray>();
    let main = tray.main;
    let Some(owner) = tray.owner.upgrade() else {
        return;
    };
    match choice {
        Choice::Main => show_main(cx),
        Choice::Quit => {
            if owner.update(cx, |s, cx| {
                let dirty = s.editor_state.check_dirty_editors_for_quit(Messages::current(cx));
                if dirty {
                    s.flush_editor_actions(cx);
                    cx.notify();
                }
                dirty
            }) || main.update(cx, |_, w, cx| guard_chat_copies(&owner, w, cx)).unwrap_or(true) {
                show_main(cx)
            } else {
                transfer_quit::from_tray(cx)
            }
        }
        _ if owner.read(cx).app_locked => show_main(cx),
        Choice::Session(tab, id) => jump(&owner, main, tab, id, cx),
        Choice::Forward(id,start) => {
            show_main(cx);
            toggle_forward(&owner, id, start, cx);
        }
    }
}
