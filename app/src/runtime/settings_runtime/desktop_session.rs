//! Read the installed application's device-local session snapshot once.
//! Only launch fields from domain/sessionRestore.ts are eligible. No connection
//! handles, commands, credentials or authentication/pool state cross the boundary.
use super::*;
use crate::runtime::workspace_runtime::RestoredWorkspace;
use netcatty_terminal::workspace::{SplitDirection, SplitWorkspaceNode as Node, WorkspaceViewMode};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashSet};

#[cfg(target_os = "macos")]
impl SettingsRuntime {
    fn session_import_marker(&self) -> PathBuf {
        self.root_dir.join("desktop-session-imported")
    }

    pub(super) fn finish_desktop_session_import(&self) -> Result<(), DomainError> {
        if netcatty_domain::FileVaultStore::desktop_profile_attached(&self.root_dir)
            && !self.session_import_marker().exists()
        {
            write_atomic(&self.session_import_marker(), b"1")?;
        }
        Ok(())
    }

    pub(super) fn seed_desktop_session(&self, path: &Path) -> Result<(), DomainError> {
        use netcatty_domain::FileVaultStore;
        if !FileVaultStore::desktop_profile_attached(&self.root_dir)
            || self.session_import_marker().exists()
        {
            return Ok(());
        }
        // A complete local save wins even if the process stopped before the
        // marker was published. Disabling restore consumes the import too.
        if self.restore_previous_session() && !path.exists() {
            if let Some(snapshot) = FileVaultStore::desktop_session_restore(&self.root_dir)?
                .and_then(|raw| convert(&raw))
            {
                let bytes = serde_json::to_vec_pretty(&snapshot)
                    .map_err(|e| DomainError::Storage(e.to_string()))?;
                write_atomic(path, &bytes)?;
            }
        }
        self.finish_desktop_session_import()
    }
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
        for name in [
            "localShell",
            "localShellName",
            "localShellIcon",
            "localStartDir",
        ] {
            if let Some(s) = row[name]
                .as_str()
                .filter(|s| !s.contains('\0') && (name != "localStartDir" || !s.is_empty()))
            {
                fields[name] = s.into();
            }
        }
        if let Some(args) = row["localShellArgs"].as_array() {
            fields["localShellArgs"] = Value::Array(
                args.iter()
                    .filter(|v| v.as_str().is_some_and(|s| !s.contains('\0')))
                    .cloned()
                    .collect(),
            );
        }
        if fields["localShell"].is_string() {
            // Electron saves the requested shell, before platform defaults.
            fields["launchTarget"] = json!({
                "program": fields["localShell"], "args": fields["localShellArgs"],
                "directory": fields["localStartDir"]
            });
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

#[cfg(any(windows, target_os = "linux"))]
pub(crate) fn import_journals(
    root: &Path,
    payload: &netcatty_domain::models::SyncPayload,
    session: Option<&str>,
    transfers: Option<&str>,
) -> bool {
    // Optional histories are independent. Never turn an unreadable journal
    // into a failed vault upgrade, or replace a native save (even an empty one).
    let transferred = transfers.is_none_or(|raw| {
        crate::runtime::sftp_runtime::import_transfer_history(root, raw).is_ok()
    });
    let path = root.join(SESSION_RESTORE_FILE_NAME);
    let Some(raw) = session else { return transferred };
    if !matches!(path.try_exists(), Ok(false)) || root.join("desktop-session-imported").exists() { return transferred; }
    let Ok(settings) = SettingsRuntime::open_in_dir(root.to_owned()) else { return false };
    if !settings.restore_previous_session() { return transferred; }
    let Ok(mut data) = serde_json::from_str::<Value>(raw) else { return transferred };
    if let Some(rows) = data.get_mut("sessions").and_then(Value::as_array_mut) {
        let hosts: BTreeMap<_, _> = payload.hosts.iter().map(|h| (h.id.as_str(), h)).collect();
        rows.retain_mut(|row| {
            let Some(id) = text(&row["hostId"]) else { return false };
            let local = row["protocol"] == "local";
            if !(local && id == "local-terminal") {
                let Some(host) = hosts.get(id) else { return false };
                if host.desktop_execution_error().is_some()
                    || host.protocol.as_ref().is_some_and(|p| p.built_in().is_none())
                    || (!local && row["hostname"] != host.hostname)
                { return false; }
            }
            // Resolve the current shell when the user reconnects. Electron's
            // executable and argv can themselves be a one-shot command.
            if local {
                row["localShell"] = Value::Null;
                row["localShellArgs"] = Value::Null;
            }
            true
        });
    }
    let Some(mut snapshot) = convert_value(data) else { return transferred };
    for ws in snapshot.workspaces.values_mut() {
        ws.awaiting_reconnect = ws.panes.keys().cloned().collect();
    }
    let Ok(bytes) = serde_json::to_vec_pretty(&snapshot) else { return false };
    write_atomic_checked(&path, &bytes, || matches!(path.try_exists(), Ok(false))).is_ok() && transferred
}

#[cfg(any(test, target_os = "macos"))]
fn convert(raw: &str) -> Option<SessionRestoreSnapshot<RestoredWorkspace>> {
    convert_value(serde_json::from_str(raw).ok()?)
}

fn convert_value(data: Value) -> Option<SessionRestoreSnapshot<RestoredWorkspace>> {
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
            .map(|sid| (sid.clone(), uuid::Uuid::new_v4().to_string()))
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
            Node::empty()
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
    let selected = if active == crate::model::VAULT_TAB_ID || available.contains_key(active) {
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
        assert_eq!(
            snapshot.tabs[1].local.local_shell_args.as_ref().unwrap(),
            &["-l"]
        );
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
        assert!(!ws.panes["b"].require_fresh_connection);
        assert!(!serde_json::to_string(&restored)
            .unwrap()
            .contains("secret-value"));
        raw["sessions"][2]["externalMcpOwned"] = json!(true);
        assert!(!convert(&raw.to_string())
            .unwrap()
            .workspaces
            .contains_key("grid"));
        raw["version"] = json!(2);
        assert!(convert(&raw.to_string()).is_none());
    }

    #[test]
    fn explicit_default_shell_keeps_empty_args_and_display_distinct_from_missing() {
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
        assert_eq!(local.local_shell.as_deref(), Some(""));
        assert_eq!(local.local_shell_name.as_deref(), Some(""));
        assert_eq!(local.local_shell_icon.as_deref(), Some(""));
        assert_eq!(local.local_shell_args, Some(vec![]));
        let target = local.launch_target.unwrap();
        assert!(!target.materialized);
        assert_eq!(target.args, Some(vec![]));
        assert_eq!(target.program.as_deref(), Some(""));
    }

    #[test]
    fn desktop_panes_keep_mixed_split_axes_and_nested_proportions() {
        let mut data:Value=serde_json::from_str(SAMPLE).unwrap();
        data["sessions"][3]["workspaceId"]=json!("grid");
        let child=data["workspaces"][1]["root"]["children"][1].clone();
        data["workspaces"][1]["root"]["children"][1]=json!({
            "id":"nested","type":"split","direction":"vertical","sizes":[3,2],
            "children":[child,{"type":"pane","id":"d","sessionId":"desk"}]
        });
        let result=convert(&data.to_string()).unwrap();
        let grid=&result.workspaces["grid"];
        assert_eq!(grid.root.collect_session_ids(),["a","b","desk"]);
        assert_eq!(grid.panes["desk"].protocol,"rdp");
        assert!(!result.tabs.iter().any(|t|t.tab_id=="desk"));
        let Node::Split{direction:SplitDirection::Vertical,children,sizes,..}=&grid.root else { panic!() };
        assert_eq!(sizes,&[0.25,0.75]);
        assert!(matches!(&children[1],Node::Split{direction:SplitDirection::Horizontal,sizes,..} if sizes==&[0.6,0.4]));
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
