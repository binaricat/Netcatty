//! The installed application's shared device-local v1 session snapshot.
//! Only launch fields from domain/sessionRestore.ts are eligible. No connection
//! handles, commands, credentials or authentication/pool state cross the boundary.
use super::*;
use crate::runtime::workspace_runtime::RestoredWorkspace;
use netcatty_terminal::workspace::{SplitDirection, SplitWorkspaceNode as Node, WorkspaceViewMode};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashSet};

fn electron_node(node: &Node) -> Value {
    match node {
        Node::Pane { .. } => json!(node),
        Node::Split {
            id,
            direction,
            children,
            sizes,
        } => json!({
            "type":"split", "id":id, "sizes":sizes,
            "direction":match direction { SplitDirection::Horizontal => "vertical", SplitDirection::Vertical => "horizontal" },
            "children":children.iter().map(electron_node).collect::<Vec<_>>()
        }),
    }
}

pub(super) fn encode(snapshot: &SessionRestoreSnapshot<RestoredWorkspace>) -> Value {
    let mut sessions = Vec::new();
    let mut groups = Vec::new();
    for tab in &snapshot.tabs {
        let ws = snapshot.workspaces.get(&tab.tab_id);
        let group = ws.filter(|w| w.explicit_workspace || w.panes.len() > 1);
        let mut append = |id: &str, sid: &str, pane: &SessionRestoreTab| {
            let target = pane.network_target.as_ref();
            let ssh = pane.ssh_transport.as_ref();
            let host = pane.host_id.as_deref().unwrap_or("local-terminal");
            let mut row = json!({
                "id":id, "hostId":host, "hostLabel":if pane.title.is_empty() { host } else { &pane.title },
                "hostname":target.map(|t| t.hostname.as_str()).or(pane.address.as_deref()).filter(|s| !s.is_empty()).unwrap_or("localhost"),
                "username":target.map(|t| t.username.as_str()).unwrap_or_default(),
                "status":"disconnected", "restoreState":"restored-disconnected", "protocol":pane.protocol,
                "port":pane.selected_port.or_else(|| target.and_then(|t| t.port)),
                "moshEnabled":ssh.and_then(|s| s.mosh_enabled), "etEnabled":ssh.and_then(|s| s.et_enabled),
                "requireFreshConnection":pane.require_fresh_connection, "serialConfig":pane.serial_config,
                "lastCwd":pane.last_cwd, "localStartDir":pane.local.local_start_dir,
                "localShellName":pane.local.local_shell_name, "localShellIcon":pane.local.local_shell_icon,
                "workspaceId":group.map(|_| &tab.tab_id), "customName":ws.and_then(|w| w.session_names.get(sid)),
                "fontSize":ws.and_then(|w| w.session_font_sizes.get(sid)), "charset":ws.and_then(|w| w.session_charsets.get(sid))
            });
            if let Some(companion) = &pane.desktop_companion {
                row["remoteDesktopCompanion"] = true.into();
                row[format!("{}Config", pane.protocol)] = json!(companion)[&pane.protocol].clone();
            }
            row.as_object_mut().unwrap().retain(|_, v| !v.is_null());
            sessions.push(row);
        };
        if let Some(w) = group {
            for sid in w.root.collect_session_ids() {
                if let Some(pane) = w.panes.get(&sid) {
                    append(&sid, &sid, pane);
                }
            }
            groups.push(json!({
                "id":tab.tab_id, "title":w.custom_name.as_ref().unwrap_or(&tab.title), "root":electron_node(&w.root),
                "autoTitle":w.custom_name.is_none(), "generatedTitle":w.generated_title, "viewMode":w.view_mode,
                "focusedSessionId":w.focused_session_id, "focusSessionOrder":w.focus_session_order, "anchorChatId":w.anchor_chat_id
            }));
        } else if let Some(w) = ws {
            append(
                &tab.tab_id,
                &w.focused_session_id,
                w.panes.get(&w.focused_session_id).unwrap_or(tab),
            );
        } else {
            append(&tab.tab_id, &tab.tab_id, tab);
        }
    }
    json!({"version":1, "savedAt":snapshot.saved_at_ms, "activeTabId":snapshot.active_tab_id.as_deref().unwrap_or("vault"),
        "tabOrder":snapshot.tabs.iter().map(|t| &t.tab_id).collect::<Vec<_>>(), "sessions":sessions, "workspaces":groups})
}

fn text(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| !s.is_empty() && !s.contains('\0'))
}

fn tab_id(v: &Value) -> Option<&str> {
    text(v).filter(|id| !matches!(*id, "vault" | "sftp"))
}

fn session(row: &Value) -> Option<SessionRestoreTab> {
    if row["ephemeralHost"] == true
        || row["externalMcpOwned"] == true
        || (row["hiddenFromTabs"] == true && row["poppedOut"] != true)
    {
        return None;
    }
    let id = tab_id(&row["id"])?;
    let host = text(&row["hostId"])?;
    let label = text(&row["hostLabel"])?;
    let hostname = text(&row["hostname"])?;
    let username = row["username"].as_str()?;
    let protocol = text(&row["protocol"]).unwrap_or("ssh");
    let network = match protocol {
        "local" | "serial" => false,
        "ssh" | "mosh" | "et" | "telnet" | "rdp" | "vnc" => true,
        _ => return None,
    };
    let port = row["port"]
        .as_u64()
        .and_then(|p| u16::try_from(p).ok())
        .filter(|p| *p > 0);
    let mut fields = json!({
        "tabId": id, "hostId": host, "protocol": protocol,
        "title": text(&row["customName"]).unwrap_or(label),
        "address": hostname, "lastCwd": text(&row["lastCwd"]),
        "requireFreshConnection": row["requireFreshConnection"] == true
    });
    if protocol == "local" && matches!(row["shellType"].as_str(), Some("powershell" | "cmd")) {
        fields["lastCwd"] = Value::Null;
    }
    if network {
        if row["remoteDesktopCompanion"] == true && matches!(protocol, "rdp" | "vnc") {
            let config = &row[format!("{protocol}Config")];
            fields["desktopCompanion"] = json!({
                (protocol): if config.is_object() { config.clone() } else { json!({}) }
            });
        }
        fields["networkTarget"] = json!({"hostname": hostname, "username": username, "port": port});
        fields["selectedPort"] = json!(port);
        if matches!(protocol, "ssh" | "mosh" | "et") {
            fields["sshTransport"] = json!({
                "protocol": protocol, "moshEnabled": row["moshEnabled"].as_bool(),
                "etEnabled": row["etEnabled"].as_bool()
            });
        }
    } else if protocol == "serial" {
        fields["serialConfig"] = row["serialConfig"].clone();
    } else {
        // A shell executable and its argv can themselves be a one-shot command.
        for name in ["localShellName", "localShellIcon", "localStartDir"] {
            if let Some(s) = row[name]
                .as_str()
                .filter(|s| !s.contains('\0') && (name != "localStartDir" || !s.is_empty()))
            {
                fields[name] = s.into();
            }
        }
    }
    // Native deserialization additionally allowlists device settings and SSH flags.
    serde_json::from_value(fields).ok()
}

fn layout(
    node: &Value,
    allowed: &mut BTreeSet<String>,
    aliases: &BTreeMap<String, String>,
) -> Option<Node> {
    let id = text(&node["id"])?.to_owned();
    match node["type"].as_str()? {
        "pane" => {
            let source = text(&node["sessionId"])?;
            let session_id =
                allowed.take(aliases.get(source).map(String::as_str).unwrap_or(source))?;
            Some(Node::Pane { id, session_id })
        }
        "split" => {
            let direction = match node["direction"].as_str()? {
                // Electron names the divider, GPUI names the layout axis.
                "horizontal" => SplitDirection::Vertical,
                "vertical" => SplitDirection::Horizontal,
                _ => return None,
            };
            let source = node["children"].as_array()?;
            let weights = node["sizes"].as_array().filter(|rows| {
                rows.len() == source.len()
                    && rows.iter().all(|v| v.as_f64().is_some_and(|n| n > 0.))
            });
            let mut children = vec![];
            let mut sizes = vec![];
            for (index, child) in source.iter().enumerate() {
                if let Some(child) = layout(child, allowed, aliases) {
                    children.push(child);
                    sizes.push(weights.and_then(|v| v[index].as_f64()).unwrap_or(1.));
                }
            }
            match children.len() {
                0 => None,
                1 => children.pop(),
                n => {
                    let total: f64 = sizes.iter().sum();
                    let mut sizes: Vec<f32> = sizes.iter().map(|s| (s / total) as f32).collect();
                    if sizes.iter().any(|v| !v.is_finite() || *v <= 0.) {
                        sizes.fill(1. / n as f32);
                    }
                    Some(Node::Split {
                        id,
                        direction,
                        children,
                        sizes,
                    })
                }
            }
        }
        _ => None,
    }
}

fn remember_display(ws: &mut RestoredWorkspace, sid: &str, row: &Value) {
    use netcatty_domain::terminal_encoding::{
        is_supported_terminal_encoding, normalize_terminal_encoding,
    };
    if let Some(cs) = text(&row["charset"]).filter(|cs| is_supported_terminal_encoding(cs)) {
        ws.session_charsets
            .insert(sid.into(), normalize_terminal_encoding(Some(cs)).into());
    }
    if let Some(name) = text(&row["customName"]) {
        ws.session_names.insert(sid.into(), name.into());
    }
    if row["fontSizeOverride"] != false {
        if let Some(size) = row["fontSize"]
            .as_f64()
            .filter(|v| (1. ..=256.).contains(v))
        {
            ws.session_font_sizes.insert(sid.into(), size as f32);
        }
    }
}

pub(super) fn convert(raw: &str) -> Option<SessionRestoreSnapshot<RestoredWorkspace>> {
    let data: Value = serde_json::from_str(raw).ok()?;
    if data["version"] != 1 {
        return None;
    }
    let sessions = data["sessions"].as_array()?;
    let groups = data["workspaces"].as_array()?;
    let order = data["tabOrder"].as_array()?;
    let active = data["activeTabId"].as_str()?;
    if order.iter().any(|id| !id.is_string())
        || sessions.iter().any(|s| {
            ["id", "hostId", "hostLabel", "hostname", "username"]
                .iter()
                .any(|k| !s[*k].is_string())
        })
        || groups
            .iter()
            .any(|g| !g["id"].is_string() || !g["root"].is_object())
    {
        return None;
    }
    let mut seen = HashSet::new();
    let mut grouped = BTreeMap::<&str, BTreeMap<String, (SessionRestoreTab, &Value)>>::new();
    let mut workspaces = BTreeMap::new();
    let mut available = BTreeMap::new();
    let mut insertion = vec![];
    for row in sessions {
        if !seen.insert(row["id"].as_str()?) {
            continue;
        }
        let Some(tab) = session(row) else { continue };
        let id = tab.tab_id.clone();
        if let Some(group) = text(&row["workspaceId"]) {
            grouped.entry(group).or_default().insert(id, (tab, row));
            continue;
        }
        if !matches!(tab.protocol.as_str(), "vnc" | "rdp") {
            let mut ws = RestoredWorkspace::from_single_tab(&tab);
            let sid = ws.focused_session_id.clone();
            // Standalone sessions have no stored pane ID. Reopening the same
            // tab must not manufacture a different workspace on every read.
            if let Node::Pane { id: pane, .. } = &mut ws.root {
                *pane = format!("pane-{id}");
            }
            remember_display(&mut ws, &sid, row);
            workspaces.insert(id.clone(), ws);
        }
        insertion.push(id.clone());
        available.insert(id, tab);
    }
    // Standalone tabs own a synthetic sess-<tab> ID in GPUI. An Electron
    // workspace member may already use that ID in the same session registry.
    let reserved: HashSet<_> = workspaces
        .values()
        .map(|ws| ws.focused_session_id.clone())
        .collect();
    let mut alias_ids = (0..)
        .map(|n| format!("restored-pane-{n}"))
        .filter(|id| !seen.contains(id.as_str()) && !reserved.contains(id));
    for group in groups {
        let Some(id) = tab_id(&group["id"]) else {
            continue;
        };
        if available.contains_key(id) {
            continue;
        }
        let mut members = grouped.remove(id).unwrap_or_default();
        let aliases: BTreeMap<_, _> = members
            .keys()
            .filter(|sid| reserved.contains(*sid))
            .map(|sid| (sid.clone(), alias_ids.next().unwrap()))
            .collect();
        for (old, new) in &aliases {
            let (mut pane, row) = members.remove(old)?;
            pane.tab_id.clone_from(new);
            members.insert(new.clone(), (pane, row));
        }
        let source = &group["root"];
        let root = if source["type"] == "split"
            && source["children"].as_array().is_some_and(Vec::is_empty)
        {
            Node::Split {
                id: text(&source["id"])
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("root-{id}")),
                direction: if source["direction"] == "vertical" {
                    SplitDirection::Horizontal
                } else {
                    SplitDirection::Vertical
                },
                children: vec![],
                sizes: vec![],
            }
        } else if let Some(tree) = layout(source, &mut members.keys().cloned().collect(), &aliases)
        {
            tree
        } else {
            continue;
        };
        let ids = root.collect_session_ids();
        let title = text(&group["title"])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Workspace");
        let mut tab = empty_workspace_tab(id.into(), title.into());
        if let Some((pane, _)) = ids.first().and_then(|sid| members.get(sid)) {
            tab.host_id.clone_from(&pane.host_id);
            tab.address.clone_from(&pane.address);
        }
        let mut ws = RestoredWorkspace::from_single_tab(&tab);
        ws.panes.clear();
        ws.explicit_workspace = true;
        ws.root = root;
        ws.focused_session_id = text(&group["focusedSessionId"])
            .map(|sid| aliases.get(sid).map(String::as_str).unwrap_or(sid))
            .filter(|sid| ids.iter().any(|id| id == sid))
            .map(str::to_owned)
            .or_else(|| ids.first().cloned())
            .unwrap_or_default();
        if group["viewMode"] == "focus" {
            ws.view_mode = WorkspaceViewMode::Focus;
        }
        ws.generated_title = group["generatedTitle"] == true;
        if !group["autoTitle"].as_bool().unwrap_or(title == "Workspace") && !ws.generated_title {
            ws.custom_name = Some(title.into());
        }
        ws.anchor_chat_id = text(&group["anchorChatId"]).map(str::to_owned);
        for sid in ids {
            let (pane, row) = members.remove(&sid)?;
            remember_display(&mut ws, &sid, row);
            ws.panes.insert(sid, pane);
        }
        let mut ordered = HashSet::new();
        ws.focus_session_order = group["focusSessionOrder"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(text)
            .map(|sid| aliases.get(sid).map(String::as_str).unwrap_or(sid))
            .filter(|sid| ws.panes.contains_key(*sid) && ordered.insert(*sid))
            .map(str::to_owned)
            .collect();
        insertion.push(id.into());
        available.insert(id.to_owned(), tab);
        workspaces.insert(id.to_owned(), ws);
    }
    for ws in workspaces.values_mut() {
        ws.awaiting_reconnect = ws.panes.keys().cloned().collect();
    }
    let selected = if matches!(
        active,
        crate::model::VAULT_TAB_ID | crate::model::SFTP_TAB_ID
    ) || available.contains_key(active)
    {
        active
    } else {
        order
            .iter()
            .filter_map(text)
            .find(|id| available.contains_key(*id))
            .unwrap_or(crate::model::VAULT_TAB_ID)
    };
    let tabs = order
        .iter()
        .filter_map(text)
        .chain(insertion.iter().map(String::as_str))
        .filter_map(|id| available.remove(id))
        .collect();
    Some(SessionRestoreSnapshot {
        tabs,
        workspaces,
        active_tab_id: Some(selected.to_owned()),
        saved_at_ms: data["savedAt"]
            .as_i64()
            .unwrap_or_else(|| Utc::now().timestamp_millis()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = include_str!("../electron/session-v1.json");

    #[test]
    fn electron_tabs_preserve_protocols_layout_and_user_names() {
        let snapshot = convert(SAMPLE).unwrap();
        assert_eq!(snapshot, convert(SAMPLE).unwrap());
        assert_eq!(
            snapshot
                .tabs
                .iter()
                .map(|t| t.tab_id.as_str())
                .collect::<Vec<_>>(),
            ["grid", "local", "empty", "desk", "serial"]
        );
        assert_eq!(snapshot.saved_at_ms, 123456);
        let grid = &snapshot.workspaces["grid"];
        assert_eq!(grid.view_mode, WorkspaceViewMode::Focus);
        assert_eq!(grid.focused_session_id, "b");
        assert_eq!(grid.focus_session_order, ["b", "a"]);
        assert!(matches!(&grid.root, Node::Split { sizes, .. } if sizes == &[0.25, 0.75]));
        assert_eq!(grid.custom_name.as_deref(), Some("实验室"));
        assert_eq!(grid.session_names["a"], "研发");
        assert_eq!(grid.session_font_sizes["a"], 19.);
        assert_eq!(grid.panes["a"].selected_port, Some(2222));
        assert!(grid.panes["a"].require_fresh_connection);
        assert_eq!(grid.panes["b"].protocol, "telnet");
        assert!(snapshot.tabs[1].local.local_shell_args.is_none());
        let encoded = encode(&snapshot).to_string();
        let wire: Value = serde_json::from_str(&encoded).unwrap();
        let original: Value = serde_json::from_str(SAMPLE).unwrap();
        assert_eq!(
            wire["workspaces"][1]["root"],
            original["workspaces"][0]["root"]
        );
        assert!(!encoded.contains("localShellArgs"));
        let second = convert(&encoded).unwrap();
        assert_eq!(second.workspaces["grid"].root, grid.root);
        assert_eq!(second.workspaces["grid"].awaiting_reconnect.len(), 2);
        assert_eq!(second.active_tab_id, snapshot.active_tab_id);
        assert_eq!(second.tabs.len(), snapshot.tabs.len());
        assert_eq!(snapshot.tabs[1].last_cwd.as_deref(), Some("/tmp/演示"));
        assert!(!snapshot.workspaces.contains_key("desk"));
        assert_eq!(
            snapshot.tabs[3].network_target.as_ref().unwrap().port,
            Some(3390)
        );
        assert!(snapshot.tabs[4].serial_config.is_some());
    }

    #[test]
    fn prune_stale_and_ephemeral_members_without_importing_credentials_or_commands() {
        let mut raw: Value = serde_json::from_str(SAMPLE).unwrap();
        raw["sessions"][1]["ephemeralHost"] = json!(true);
        raw["sessions"][2]["password"] = json!("secret-value");
        raw["sessions"][2]["startupCommand"] = json!("secret-value");
        raw["sessions"][2]["localShell"] = json!("secret-value");
        raw["sessions"][2]["requireFreshConnection"] = json!("true");
        raw["activeTabId"] = json!("gone");
        raw["tabOrder"] = json!(["missing", "local", "grid", "local"]);
        let restored = convert(&raw.to_string()).unwrap();
        assert_eq!(restored.active_tab_id.as_deref(), Some("local"));
        let ws = &restored.workspaces["grid"];
        assert_eq!(ws.root.collect_session_ids(), ["b"]);
        assert_eq!(ws.focus_session_order, ["b"]);
        assert_eq!(ws.awaiting_reconnect, ["b"]);
        assert!(!ws.panes["b"].require_fresh_connection);
        assert!(
            !serde_json::to_string(&restored)
                .unwrap()
                .contains("secret-value")
        );
        raw["sessions"][2].as_object_mut().unwrap().remove("workspaceId");
        let standalone = convert(&raw.to_string()).unwrap();
        let tab = &standalone.workspaces["b"];
        assert_eq!(tab.awaiting_reconnect, [tab.focused_session_id.as_str()]);
        raw["sessions"][2]["workspaceId"] = json!("grid");
        raw["sessions"][2]["externalMcpOwned"] = json!(true);
        assert!(
            !convert(&raw.to_string())
                .unwrap()
                .workspaces
                .contains_key("grid")
        );
        raw["version"] = json!(2);
        assert!(convert(&raw.to_string()).is_none());
    }

    #[test]
    fn shared_shell_keeps_display_but_not_argv() {
        let mut row = json!({
            "id":"local", "hostId":"h", "hostname":"localhost", "hostLabel":"Lab",
            "username":"", "protocol":"local"
        });
        assert_eq!(session(&row).unwrap().local.local_shell, None);
        row["shellType"] = json!("powershell");
        row["lastCwd"] = json!("/tmp");
        assert!(session(&row).unwrap().last_cwd.is_none());
        row["localShell"] = json!("");
        row["localShellArgs"] = json!([]);
        row["localShellName"] = json!("");
        row["localShellIcon"] = json!("");
        let local = session(&row).unwrap().local;
        assert!(local.local_shell.is_none());
        assert_eq!(local.local_shell_name.as_deref(), Some(""));
        assert_eq!(local.local_shell_icon.as_deref(), Some(""));
        assert!(local.local_shell_args.is_none());
        assert!(local.launch_target.is_none());
    }

    #[test]
    fn desktop_panes_keep_mixed_split_axes_and_nested_proportions() {
        let mut data: Value = serde_json::from_str(SAMPLE).unwrap();
        data["sessions"][3]["workspaceId"] = json!("grid");
        let child = data["workspaces"][1]["root"]["children"][1].clone();
        data["workspaces"][1]["root"]["children"][1] = json!({
            "id":"nested","type":"split","direction":"vertical","sizes":[3,2],
            "children":[child,{"type":"pane","id":"d","sessionId":"desk"}]
        });
        let result = convert(&data.to_string()).unwrap();
        let grid = &result.workspaces["grid"];
        assert_eq!(grid.root.collect_session_ids(), ["a", "b", "desk"]);
        assert_eq!(grid.panes["desk"].protocol, "rdp");
        assert!(!result.tabs.iter().any(|t| t.tab_id == "desk"));
        let Node::Split {
            direction: SplitDirection::Vertical,
            children,
            sizes,
            ..
        } = &grid.root
        else {
            panic!()
        };
        assert_eq!(sizes, &[0.25, 0.75]);
        assert!(
            matches!(&children[1],Node::Split{direction:SplitDirection::Horizontal,sizes,..} if sizes==&[0.6,0.4])
        );
    }

    #[test]
    fn legacy_titles_and_overlapping_session_ids_keep_focus_and_display() {
        let mut data: Value = serde_json::from_str(SAMPLE).unwrap();
        let grid = &mut data["workspaces"][1];
        grid["autoTitle"] = Value::Null;
        grid["title"] = json!("  Lab  ");
        grid["root"]["children"][0]["sessionId"] = json!("sess-local");
        grid["focusedSessionId"] = json!("sess-local");
        grid["focusSessionOrder"][1] = json!("sess-local");
        data["sessions"][1]["id"] = json!("sess-local");
        let snapshot = convert(&data.to_string()).unwrap();
        assert_eq!(snapshot, convert(&data.to_string()).unwrap());
        let ws = &snapshot.workspaces["grid"];
        let sid = &ws.focused_session_id;
        assert_ne!(sid, "sess-local");
        assert_eq!(ws.panes[sid].tab_id, *sid);
        assert_eq!(ws.focus_session_order[1], *sid);
        assert_eq!(ws.session_names[sid], "研发");
        assert_eq!(ws.custom_name.as_deref(), Some("Lab"));
        data["workspaces"][1]["title"] = json!("Workspace");
        assert_eq!(
            convert(&data.to_string()).unwrap().workspaces["grid"].custom_name,
            None
        );
        data["workspaces"][1]["autoTitle"] = json!(false);
        assert_eq!(
            convert(&data.to_string()).unwrap().workspaces["grid"]
                .custom_name
                .as_deref(),
            Some("Workspace")
        );
    }

    #[test]
    fn intentionally_empty_workspace_survives_native_resave_with_anchor() {
        let mut snapshot = convert(SAMPLE).unwrap();
        let root = tempfile::tempdir().unwrap();
        let runtime = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
        let empty = snapshot.workspaces.remove("empty").unwrap();
        let tab = WorkTabItem {
            title: "AI notes".into(),
            id: "empty".into(),
            kind: WorkTabKind::Ssh,
            host_id: None,
            distro: None,
            address: None,
            status: crate::model::SessionStatus::Disconnected,
        };
        runtime
            .save_session_workspaces(
                Some("empty"),
                &[tab],
                &Default::default(),
                &Default::default(),
                &Default::default(),
                BTreeMap::from([("empty".into(), empty)]),
            )
            .unwrap();
        let second = runtime.load_session_restore().unwrap();
        assert_eq!(second.active_tab_id.as_deref(), Some("empty"));
        assert_eq!(second.tabs.len(), 1);
        let ws = &second.workspaces["empty"];
        assert_eq!(ws.anchor_chat_id.as_deref(), Some("chat-empty"));
        assert!(ws.panes.is_empty() && ws.root.collect_session_ids().is_empty());
    }
}

#[cfg(test)]
#[path = "desktop_session/desktop_tests.rs"]
mod desktop_tests;
