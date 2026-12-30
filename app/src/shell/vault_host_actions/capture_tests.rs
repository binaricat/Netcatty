//! Headless, offline Metal captures. Only ephemeral, synthetic data.
use super::*;
use netcatty_domain::models::Host;

use gpui_kit::{test::TestWindowExt, HeadlessAppContext};

#[::core::prelude::v1::test]
#[ignore = "set NETCATTY_HOSTS_CAPTURE to an output directory on macOS"]
fn hosts_parity_capture() {
    capture(false, "NETCATTY_HOSTS_CAPTURE");
}

#[::core::prelude::v1::test]
#[ignore = "set NETCATTY_VAULT_CAPTURE to an output directory on macOS"]
fn vault_subpages_capture() {
    capture(true, "NETCATTY_VAULT_CAPTURE");
    capture(true, "NETCATTY_VAULT_PAIRED");
}

#[::core::prelude::v1::test]
#[ignore = "set NETCATTY_QUICK_CAPTURE to an output directory on macOS"]
fn quick_connect_capture() {
    capture(false, "NETCATTY_QUICK_CAPTURE");
}

#[::core::prelude::v1::test]
#[ignore = "set NETCATTY_COLLECTION_CAPTURE to an output directory on macOS"]
fn vault_collection_capture() {
    capture(false, "NETCATTY_COLLECTION_CAPTURE");
}

#[::core::prelude::v1::test]
#[ignore = "set NETCATTY_INHERIT_CAPTURE to an output directory on macOS"]
fn host_group_defaults_capture() {
    capture(false, "NETCATTY_INHERIT_CAPTURE");
}

#[::core::prelude::v1::test]
#[ignore = "set NETCATTY_GROUP_CAPTURE to an output directory on macOS"]
fn vault_group_editor_capture() {
    capture(false, "NETCATTY_GROUP_CAPTURE");
}

#[::core::prelude::v1::test]
#[ignore = "set NETCATTY_CERTS_CAPTURE on macOS"]
fn known_hosts_parity_capture() {
    capture(false, "NETCATTY_CERTS_CAPTURE");
}

#[::core::prelude::v1::test]
#[ignore = "set NETCATTY_SSH_ADVANCED_CAPTURE to an output directory on macOS"]
fn ssh_advanced_capture() {
    capture(false, "NETCATTY_SSH_ADVANCED_CAPTURE");
}

fn capture(subpages: bool, output: &str) {
    let ssh_advanced = output == "NETCATTY_SSH_ADVANCED_CAPTURE";
    let serial_editor = std::env::var("NETCATTY_CAPTURE_PAGE").as_deref() == Ok("serial-edit");
    let certs = output == "NETCATTY_CERTS_CAPTURE";
    let paired = output == "NETCATTY_VAULT_PAIRED";
    let standalone = std::env::var("NETCATTY_CAPTURE_PAGE").as_deref() == Ok("standalone");
    if standalone && !paired { return; }
    let arabic = std::env::var("NETCATTY_CAPTURE_PAGE").as_deref() == Ok("ar-vault");
    let key_nav = subpages && std::env::var("NETCATTY_CAPTURE_PAGE").as_deref() == Ok("key-nav");
    let fido_nav = subpages && std::env::var("NETCATTY_CAPTURE_PAGE").as_deref() == Ok("fido-nav");
    let key_empty = fido_nav || subpages && std::env::var("NETCATTY_CAPTURE_PAGE").as_deref() == Ok("key-empty");
    if (arabic || key_nav || key_empty) && paired { return; }
    let language = if arabic { "ar" } else { "en" };
    let editing_group = output == "NETCATTY_GROUP_CAPTURE";
    let rdp_group = editing_group && std::env::var("NETCATTY_CAPTURE_PAGE").as_deref() == Ok("rdp-share");
    let inheritance = editing_group || output == "NETCATTY_INHERIT_CAPTURE";
    let collection = output == "NETCATTY_COLLECTION_CAPTURE";
    let overflow = collection && std::env::var("NETCATTY_CAPTURE_PAGE").as_deref() == Ok("overflow");
    let workspace = collection && std::env::var("NETCATTY_CAPTURE_PAGE").as_deref() == Ok("workspace");
    let imports = collection && std::env::var("NETCATTY_CAPTURE_PAGE").as_deref() == Ok("imports");
    let quick = output == "NETCATTY_QUICK_CAPTURE";
    use crate::chrome::vault::{
        keychain::{KeychainAction as K, KeychainAside as A},
        proxies::ProxiesAction as P,
    };
    let out = std::path::PathBuf::from(std::env::var_os(if paired { "NETCATTY_VAULT_CAPTURE" } else { output }).unwrap());
    std::fs::create_dir_all(&out).unwrap();
    let isolated = tempfile::tempdir().unwrap();
    let root = isolated.path();
    let mut app = HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(crate::assets::AppAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    app.allow_parking();
    let (handle, shell) = app.update(|cx| {
        cx.set_global(crate::chrome::vault::aside::SerialPortFixture(Vec::new()));
        cx.set_global(ui_test_support::OfflineHome(root.to_owned()));
        cx.set_global(
            crate::chrome::side_panel::ai_chat::codex_model::FixtureHome(root.join("codex")),
        );
        cx.set_global(
            crate::chrome::side_panel::ai_chat::agent_discovery::FixtureDirectory(
                root.join("agents"),
            ),
        );
        gpui_kit::init(cx);
        crate::assets::register_startup_fonts(cx);
        netcatty_ui::init_markdown_editor(cx);
        UiInputRegistry::init(cx);
        ResizeLayoutGlobal::init(cx);
        TokioRuntime::init(cx);
        cx.set_reduce_motion(true);
        let appearance = crate::theme::init_appearance(cx);
        let mut settings = SettingsRuntime::open_in_dir(root.to_owned()).unwrap();
        settings
            .update_settings(|s| { s.ui_language = language.into(); if collection { s.host_click_behavior="select".into(); s.show_only_ungrouped_hosts_in_root=true; } })
            .unwrap();
        let mut vault = VaultRuntime::open_in_dir(root.to_owned(), true).unwrap();
        if subpages && !key_empty {
            let mut data=vault.payload().clone();
            let fixture=serde_json::json!({"keys":[{"id":"k","label":"Lab Key","type":"ED25519","source":"imported","category":"key","privateKey":"synthetic-placeholder","created":1_700_000_000_000_i64}],"identities":[{"id":"i","label":"Lab Operator","username":"demo","authMethod":"key","keyId":"k","created":1_700_000_000_000_i64}],"proxy_profiles":[{"id":"p","label":"Lab Proxy","config":{"type":"socks5","host":"proxy.invalid","port":1080},"createdAt":1_700_000_000_000_i64}]}
);
            data.keys=serde_json::from_value(fixture["keys"].clone()).unwrap();
            if paired {
                let key = &mut data.keys[0];
                if standalone { key.private_key.clear(); }
                key.category = netcatty_domain::models::KeyCategory::Certificate;
                key.certificate = Some("synthetic-certificate".into());
                key.public_key = Some("ssh-ed25519 synthetic-public lab@example.invalid".into());
            }
            data.identities=serde_json::from_value(fixture["identities"].clone()).unwrap();
            data.proxy_profiles=serde_json::from_value(fixture["proxy_profiles"].clone()).unwrap();
            vault.replace_payload(data).unwrap();
        }
        if certs {
            use crate::chrome::remote_desktop_pane::known_certs::{CertProtocol,FixtureCertificateStore,KnownRemoteDesktopCertStore};
            let mut pins = KnownRemoteDesktopCertStore::in_memory();
            for (proto,host,port,hex,subject,from,to,at) in [
                (CertProtocol::Rdp,"lab.test",3389,"AB","CN=lab.test","2025-01-01","2030-01-01",1_700_000_000_000_u64),
                (CertProtocol::Vnc,"::1",5900,"CD","CN=IPv6","2020-01-01","2021-01-01",1_600_000_000_000),
            ] {
                pins.trust(proto,host,port,&hex.repeat(32),Some(subject.into()),Some("CN=Lab CA".into()),Some(from.into()),Some(to.into()),at).unwrap();
            }
            cx.set_global(FixtureCertificateStore(parking_lot::RwLock::new(pins)));
        }
        let (main, shell) = gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    if fido_nav { size(px(1040.), px(480.)) } else if key_nav { size(px(1040.), px(560.)) } else { size(px(1250.), px(900.)) },
                ))),
                ..Default::default()
            },
            cx,
            |w, cx| {
                cx.new(|cx| {
                    NetcattyShell::with_storage(appearance, Some(vault), Some(settings), w, cx)
                })
            },
        )
        .unwrap();

        shell.update(cx, |s, cx| {
            s.appearance
                .update(cx, |store, cx| store.set_ui_language(language, cx));
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.hosts = [
                ("a", "Atlas", "atlas.invalid"),
                ("b", "Boreal", "boreal.invalid"),
                ("c", "Canary", "canary.invalid"),
            ]
            .into_iter()
            .map(|(id, label, hostname)| Host {
                id: id.into(),
                label: label.into(),
                hostname: hostname.into(),
                username: "root".into(),
                port: Some(22),
                ..Default::default()
            })
            .collect();
            if serial_editor {
                let host = &mut data.hosts[0];
                host.hostname = "/dev/ttyUSB4".into();
                host.protocol = Some(serde_json::from_str(r#""serial""#).unwrap());
                host.username = "operator".into();
                host.port = Some(9600);
                host.serial_config = Some(serde_json::from_value(serde_json::json!({
                    "path": "/dev/ttyUSB4", "baudRate": 9600
                })).unwrap());
            }
            if inheritance {
                data.hosts[0].group = Some("Lab".into());
                data.group_configs.push(serde_json::from_value(serde_json::json!({
                    "path":"Lab","hostChain":{"hostIds":["b"]},
                    "startupCommand":"cd /srv/atlas\npwd", "startupCommandRunMode":"lineDelay"
                })).unwrap());
            }
            if rdp_group {
                data.group_configs = serde_json::from_value(serde_json::json!([{
                    "path":"Lab","rdpConfig":{"port":3391,"useHostCredentials":true,"domain":"EXAMPLE"}
                }])).unwrap();
            }
            if collection {
                data.hosts[0].pinned=Some(true);
                data.hosts[0].group=Some("Lab".into());
                data.hosts[1].group=Some("Lab".into());
                data.hosts[1].last_connected_at=Some(100);
                for (id,label) in [("d","Delta"),("e","Echo")] {
                    data.hosts.push(Host{id:id.into(),label:label.into(),hostname:format!("{}.invalid",label.to_lowercase()),
                        group:(id=="d").then(||"Lab".into()),username:"root".into(),port:Some(22),..Default::default()});
                }
            }
            if quick {
                data.hosts[0].pinned = Some(true);
                data.hosts[1].last_connected_at = Some(100);
                data.identities = serde_json::from_value(serde_json::json!([
                    {"id":"i","label":"Operator","username":"ops@asset","authMethod":"key","keyId":"missing","created":1},
                    {"id":"ii","label":"Operator backup","username":"ops@asset","authMethod":"key","keyId":"missing","created":1},
                    {"id":"iii","label":"Audit","username":"ops@asset","authMethod":"key","keyId":"missing","created":1},
                    {"id":"iv","label":"Operator hidden","username":"ops","authMethod":"key","keyId":"missing","created":1}
                ])).unwrap();
            }
            vault.replace_payload(data).unwrap();
            s.ungrouped_hosts = vault
                .to_ui_host_groups()
                .into_iter()
                .find(|g| g.path.is_empty())
                .unwrap()
                .hosts;
            s.groups.clear();
            if collection || inheritance {s.groups=vault.to_ui_host_groups().into_iter().filter(|g|!g.path.is_empty()).collect();}
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.vault_view_mode = VaultViewMode::Grid;
            cx.notify();
        });
        (main.into(), shell)
    });
    let pages: &[&str] = if quick && std::env::var("NETCATTY_CAPTURE_PAGE").as_deref() == Ok("switcher") {
        &["switcher"]
    } else if overflow { &["overflow", "end"] } else if workspace { &["create", "selected", "filtered", "empty"] } else if imports { &["format", "securecrt", "finalshell", "ssh", "encoding", "destination", "existing", "new", "parsing", "saving", "complete", "failed"] } else if ssh_advanced { &["ssh-advanced", "ssh-sftp"] } else if fido_nav { &["keys", "generate"] } else if key_empty { &["keys", "import", "generate"] } else if key_nav { &["keys", "import"] } else if serial_editor { &["serial-edit", "serial-advanced"] } else if certs { &["ssh","grid","list","detail"] } else if arabic && subpages { &["keys", "import"] } else if arabic { &["vault", "ssh"] } else if paired { &["paired-details","paired-export"] } else if rdp_group { &["rdp-share"] } else if editing_group { &["menu","subgroup","delete","details","jump"] } else if inheritance { &["startup","jump","direct"] } else if collection { &["grid","list","tree"] } else if quick { &["featured","presets","search","missing"] } else if subpages {
        &[
            "keys",
            "key-view",
            "key-menu",
            "generate",
            "generate-types",
            "generate-rsa",
            "generate-fido",
            "import",
            "certificate",
            "identity",
            "identity-credentials",
            "identity-edit",
            "identity-actions",
            "key-details",
            "key-actions",
            "key-export",
            "key-advanced",
            "key-edit",
            "key-delete",
            "proxy",
            "proxy-view",
            "proxy-new",
            "proxy-ident",
            "proxy-command",
            "proxy-edit",
        ]
    } else {
        &[
            "vault", "list", "context", "group", "serial", "menu", "ssh", "telnet", "rdp", "vnc",
            "local", "edit",
        ]
    };
    for &name in pages {
        app.update_window(handle, |_, w, cx| {
            shell.update(cx, |s, cx| {
                s.vault_view_mode = if name == "list" {
                    VaultViewMode::List
                } else {
                    VaultViewMode::Grid
                };
                s.host_context_menu = None;
                if s.vault_modal.is_some() {
                    s.handle_vault_action(VaultAction::CloseModal, w, cx);
                }
                if overflow {
                    if name == "overflow" {
                        for i in 0..22 {
                            let id = format!("overflow-{i}");
                            let record = serde_json::from_value(serde_json::json!({
                                "id":id,"hostId":"a","hostLabel":"Recording","hostname":format!("node-{i}.invalid"),
                                "username":"user","protocol":"ssh","startTime":1740000000000_i64+i,
                                "localUsername":"user","localHostname":"local","saved":true,"terminalData":"line\r\n"
                            })).unwrap();
                            s.vault_runtime.as_mut().unwrap().record_connection_log(record).unwrap();
                        }
                        s.refresh_connection_history();
                        for i in 0..22 {
                            s.open_log_replay(&format!("overflow-{i}"),w,cx);
                        }
                        s.select_tab(VAULT_TAB_ID.into(), w,cx);
                    }
                    cx.notify();
                    return;
                }
                if workspace {
                    if name == "create" {
                        assert!(s.open_new_workspace_picker(w, cx));
                    }
                    cx.notify();
                    return;
                }
                if imports {
                    use crate::chrome::vault::import_dialog::{ImportProgress, ImportStage};
                    if matches!(name, "format" | "securecrt" | "finalshell" | "ssh" | "encoding" | "destination" | "existing" | "new") {
                        use netcatty_domain::importers::ImportFormat;
                        s.handle_vault_action(VaultAction::OpenModal(VaultModal::Import), w, cx);
                        let format = match name {
                            "securecrt" => Some(ImportFormat::SecureCrt),
                            "finalshell" => Some(ImportFormat::FinalShell),
                            "ssh" => Some(ImportFormat::OpenSshConfig),
                            "encoding" => Some(ImportFormat::MobaxtermIni),
                            _ => None,
                        };
                        if let Some(format) = format {
                            s.handle_vault_action(VaultAction::SelectImportFormat(format), w, cx);
                        } else if matches!(name, "destination" | "existing" | "new") {
                            s.handle_vault_action(VaultAction::SetImportStep(
                                crate::chrome::vault::import_dialog::ImportStep::Destination), w, cx);
                            use crate::chrome::vault::import_dialog::GroupMode;
                            if name == "existing" {
                                s.handle_vault_action(VaultAction::SetImportGroupMode(GroupMode::Existing), w, cx);
                                s.handle_vault_action(VaultAction::SelectImportGroup("Lab".into()), w, cx);
                            } else if name == "new" {
                                s.handle_vault_action(VaultAction::SetImportGroupMode(GroupMode::New), w, cx);
                            }
                        }
                    } else {
                        let (stage, percent) = match name {
                            "parsing" => (ImportStage::Parsing, 35),
                            "saving" => (ImportStage::Saving, 85),
                            "complete" => (ImportStage::Complete { imported: 3, skipped: 1, duplicates: 0 }, 100),
                            _ => (ImportStage::Failed(crate::chrome::i18n::Messages::current(cx)
                                .format("vault.import.toast.noEntries", &[("format", "SecureCRT")])), 60),
                        };
                        s.vault_import_progress = Some(ImportProgress {
                            stage, percent, format: "SecureCRT", selection: "Sessions".into(),
                            current: "Production.ini".into(), total: 4, completed: 2,
                        });
                    }
                    cx.notify();
                    return;
                }
                if certs {
                    use crate::chrome::vault::known_hosts::KnownHostsTab;
                    s.vault_nav_section = VaultNavSection::KnownHosts;
                    s.refresh_desktop_certificates(cx);
                    let state = &mut s.vault_subpages.known_hosts;
                    state.list_mode = name == "list";
                    state.active_tab = if name == "ssh" {KnownHostsTab::SshKeys} else {KnownHostsTab::RemoteDesktopCerts};
                    if name == "detail" {
                        let focus = std::array::from_fn(|_|cx.focus_handle());
                        w.focus(&focus[0],cx);
                        state.inspecting = Some(("rdp:lab.test:3389".into(),focus));
                    }
                    cx.notify();
                    return;
                }
                if subpages {
                    use VaultSubpageAction::{Keychain, Proxies};
                    let mut dispatch = |a| s.handle_vault_action(a, w, cx);
                    if name == "proxy" {
                        dispatch(VaultAction::Subpage(Keychain(K::CancelDelete)));
                    }
                    if name == "keys" || name == "proxy" || name == "paired-details" {
                        dispatch(VaultAction::SelectNavSection(if name == "keys" || paired {
                            VaultNavSection::Keychain
                        } else {
                            VaultNavSection::Proxies
                        }));
                    }
                    let action = match name {
                        "key-menu" => Some(Keychain(K::ToggleNewKeyMenu)),
                        "generate-rsa" => Some(Keychain(K::SelectGenerateAlgo("RSA"))),
                        "generate-fido" => Some(Keychain(K::SelectGenerateAlgo("ED25519-SK"))),
                        "proxy-command" => Some(Proxies(P::SelectDraftKind(
                            crate::chrome::vault::proxies::ProxyKind::ProxyCommand,
                        ))),
                        "generate" => Some(Keychain(K::OpenAside(A::Generate))),
                        "import" => Some(Keychain(K::OpenAside(A::Import))),
                        "certificate" => Some(Keychain(K::OpenAside(A::Import))),
                        "identity" | "identity-credentials" => Some(Keychain(K::OpenAside(A::Identity(None)))),
                        "paired-details" | "key-details" | "key-actions" | "key-delete" => Some(Keychain(K::OpenAside(A::ViewPublic(0)))),
                        "paired-export" | "key-export" | "key-advanced" => Some(Keychain(K::OpenAside(A::ExportToHost(0)))),
                        "key-edit" => Some(Keychain(K::OpenAside(A::Edit(0)))),
                        "identity-edit" | "identity-actions" => Some(Keychain(K::OpenAside(A::Identity(Some(0))))),
                        "proxy-new" => Some(Proxies(P::OpenCreate)),
                        "proxy-edit" => Some(Proxies(P::OpenEdit("p".into()))),
                        _ => None,
                    };
                    if let Some(action) = action {
                        dispatch(VaultAction::Subpage(action));
                        if name == "identity-credentials" {
                            dispatch(VaultAction::Subpage(Keychain(K::ToggleIdentityCredPopover)));
                        }
                        if name == "key-advanced" {
                            dispatch(VaultAction::Subpage(Keychain(K::ToggleExportAdvanced)));
                        }
                        if name == "key-delete" {
                            dispatch(VaultAction::Subpage(Keychain(K::RequestDeleteKey("k".into()))));
                        }
                        if matches!(name, "key-actions" | "identity-actions") {
                            dispatch(VaultAction::Subpage(Keychain(K::ToggleAsideMenu)));
                        }
                    }
                }
                match name {
                    "import" if key_nav => {
                        let state = &mut s.vault_subpages.keychain;
                        state.apply(K::PopulateImportFromFile {
                            label: "Offline key".into(),
                            private_key: "synthetic-material".into(),
                            rev: state.form_rev,
                        });
                    }
                    "menu" if editing_group => {
                        crate::chrome::vault::VaultUiOverlayState::update(s.input_owner, cx, |state| {
                            state.group_menu = Some(("Lab".into(), point(px(307.), px(191.))));
                        });
                    }
                    "subgroup" if editing_group => {
                        crate::chrome::vault::VaultUiOverlayState::update(s.input_owner, cx, |state| state.group_menu = None);
                        s.handle_vault_action(VaultAction::NewSubgroup("Lab".into()), w, cx);
                    }
                    "delete" if editing_group => {
                        s.handle_vault_action(VaultAction::RequestRemoveGroups(vec!["Lab".into()], false), w, cx);
                    }
                    "details" | "rdp-share" if editing_group => {
                        crate::chrome::vault::VaultUiOverlayState::update(s.input_owner, cx, |state| state.delete_group = None);
                        s.open_group_form("Lab", w, cx);
                    }
                    "startup" => s.open_edit_host_aside("a", w, cx),
                    "jump" => s.handle_vault_action(
                        VaultAction::OpenHostAsideSubPanel(crate::chrome::vault::aside::HostAsideSubPanel::JumpChain), w, cx,
                    ),
                    "direct" => {
                        HostAsideInteractiveState::update(s.input_owner, cx, |d| {
                            d.jump_hops.clear();
                            d.jump_overridden = true;
                        });
                        s.handle_vault_action(VaultAction::PopHostAsideSubPanel, w, cx);
                    }
                    "list" if collection => {
                        s.vault_sort_mode=VaultSortMode::Za;
                        s.vault_focused_item=None;
                    }
                    "tree" if collection => {
                        s.vault_sort_mode=VaultSortMode::Az;
                        s.vault_view_mode=VaultViewMode::Tree;
                        s.vault_focused_item=None;
                        s.vault_tree_expanded_paths.insert("Lab".into());
                    }
                    "switcher" => {
                        s.handle_overlay_action(OverlayAction::OpenQuickSwitcher, w, cx);
                    }
                    "presets" => {
                        s.vault_search_input.update(cx, |input,cx| input.set_value("ops@asset@jump.invalid",w,cx));
                        s.handle_vault_connect_click(w,cx);
                    }
                    "search" => {
                        s.handle_quick_wizard(OverlayAction::QuickConnectSetIdentityDropdown(true),w,cx);
                        s.quick_connect.identity_search.as_ref().unwrap().update(cx,|field,cx| {
                            field.set_value("oper",w,cx);
                            cx.emit(InputEvent::Change);
                        });
                    }
                    "missing" => {
                        s.handle_quick_wizard(OverlayAction::QuickConnectSelectIdentity(Some("i".into())), w, cx);
                        for _ in 0..2 {
                            s.handle_quick_wizard(OverlayAction::QuickConnectContinue, w, cx);
                        }
                    }
                    "context" => {
                        s.handle_vault_action(VaultAction::OpenHostContextMenu("a".into()), w, cx);
                        s.host_context_menu.as_mut().unwrap().anchor = point(px(340.), px(194.));
                    }
                    "group" => {
                        s.handle_vault_action(VaultAction::OpenModal(VaultModal::NewGroup), w, cx)
                    }
                    "menu" => s.vault_dropdown = Some(VaultDropdown::NewHost),
                    "ssh" => s.open_new_host_aside(HostProtocol::Ssh, w, cx),
                    "telnet" => s.select_host_protocol_tab(HostProtocol::Telnet, w, cx),
                    "rdp" => s.open_new_host_aside(HostProtocol::Rdp, w, cx),
                    "vnc" => s.open_new_host_aside(HostProtocol::Vnc, w, cx),
                    "local" => s.open_new_local_shell_aside(w, cx),
                    "serial" => {
                        s.handle_vault_action(VaultAction::OpenModal(VaultModal::Serial), w, cx)
                    }
                    "serial-advanced" => {
                        crate::chrome::vault::aside::HostAsideInteractiveState::update(s.input_owner, cx, |form| {
                            form.serial_aside_options.advanced_open = true;
                        });
                    }
                    "edit" | "serial-edit" | "ssh-advanced" | "ssh-sftp" => s.open_edit_host_aside("a", w, cx),
                    _ => {}
                }
                cx.notify();
            })
        })
        .unwrap();
        let click_y = match name {
            "key-view" | "proxy-view" => Some(64.),
            "generate-types" => Some(237.),
            "proxy-ident" => Some(485.),
            _ => None,
        };
        for frame in 0..6 {
            if frame == 2 {
                if let Some(y) = click_y {
                    pointer(
                        &mut app,
                        handle,
                        if name.ends_with("-view") {
                            1206.
                        } else {
                            1040.
                        },
                        y,
                    );
                }
            }
            app.run_until_parked();
            app.update_window(handle, |_, w, cx| {
                if frame == 2 && overflow {
                    if name == "overflow" {
                        let trigger = shell.read(cx).tab_overflow.trigger_bounds.get().unwrap();
                        eprintln!("COMPARE overflow {trigger:?}");
                        shell.update(cx, |s,cx|s.handle_top_tabs_action(TopTabsAction::ToggleTabOverflowMenu,w,cx));
                    } else {
                        w.press("end",cx);
                    }
                }
                if frame == 2 && workspace {
                    match name {
                        "selected" => {
                            for key in ["enter", "down", "enter"] { w.press(key, cx); }
                        }
                        "filtered" => w.input("canary", cx),
                        "empty" => { w.press("enter", cx); w.input("z", cx); }
                        _ => {}
                    }
                }
                if frame == 2 && ssh_advanced {
                    // Align the file protocol / external editor selectors with Electron at y=450.
                    let offset = if name == "ssh-sftp" { 499. } else { 2420. };
                    shell.read(cx).host_editor_scroll.set_offset(point(px(0.), -px(offset)));
                    w.refresh();
                }
                if frame == 2 && matches!(name, "startup" | "direct" | "serial-advanced") {
                    shell.read(cx).host_editor_scroll.set_offset(point(px(0.), px(-10000.)));
                    w.refresh();
                }
                w.simulate_next_frame(cx);
                w.render_frame(cx);
            })
            .unwrap();
        }
        if name == "search" {
            app.update_window(handle, |_, _, cx| {
                let state = &shell.read(cx).quick_connect;
                assert!(state.identity_searching);
                assert_eq!(state.identity_text, "oper");
            }).unwrap();
        }
        if key_nav && name == "import" {
            app.update_window(handle, |_, w, cx| {
                let rev = shell.read(cx).vault_subpages.keychain.form_rev;
                let name = format!("vault.keychain.form.{rev}.imp.label");
                let input = UiInputRegistry::input(w.window_handle().window_id(), &name, cx).unwrap();
                w.activate_window();
                input.read(cx).focus_handle(cx).focus(w, cx);
                w.render_frame(cx);
            }).unwrap();
            for _ in 0..8 {
                app.run_until_parked();
                app.update_window(handle, |_, w, cx| {
                    w.render_frame(cx);
                    w.press("tab", cx);
                    w.render_frame(cx);
                }).unwrap();
            }
            app.run_until_parked();
            app.update_window(handle, |_, w, cx| {
                w.render_frame(cx);
                let identity = w.find("keychain-new-identity-btn").bounds();
                let cert = w.find("keychain-import-cert-btn").bounds();
                eprintln!("New Key cert {cert:?} identity {identity:?}");
                assert_eq!(identity.top(), px(89.));
                let save = w.find("keychain-confirm-import").bounds();
                eprintln!("Save button {save:?}");
                assert!((save.top() - px(507.)).abs() <= px(1.));
                assert_eq!(save.size.height, px(44.));
            }).unwrap();
        }
        if fido_nav && name == "generate" {
            app.update_window(handle, |_, w, cx| {
                w.activate_window();
                let rev = shell.read(cx).vault_subpages.keychain.form_rev;
                let label = format!("vault.keychain.form.{rev}.gen.label");
                UiInputRegistry::set_value(&label, "Offline fixture", w, cx);
                UiInputRegistry::focus(&label, w, cx);
                w.render_frame(cx);
            }).unwrap();
            let sequence = ["tab", "space", "down", "down", "enter", "tab", "tab", "tab", "tab", "tab",
                "shift-tab", "shift-tab", "shift-tab", "shift-tab", "shift-tab", "shift-tab",
                "tab", "space", "down", "enter", "tab", "tab", "tab"];
            for (i, stroke) in sequence.into_iter().enumerate() {
                app.run_until_parked();
                app.update_window(handle, |_, w, cx| {
                    w.render_frame(cx);
                    if i == 20 {
                        // A keyboard-activated popup can leave the headless mouse
                        // at the origin. Restore the Electron fixture's pointer.
                        use gpui_kit::InputEvent as _;
                        w.dispatch_event(MouseMoveEvent {
                            position: point(px(674.), px(345.)),
                            ..Default::default()
                        }.to_platform_input(), cx);
                    }
                    w.press(stroke, cx);
                    w.render_frame(cx);
                }).unwrap();
                if i < 19 { continue; }
                app.run_until_parked();
                app.update_window(handle, |_, w, cx| {
                    w.render_frame(cx);
                    let page = &shell.read(cx).vault_subpages.keychain;
                    assert_eq!(page.generate_algo, "ED25519-SK");
                    if i == 20 || i == 21 {
                        assert!(page.fido_option_focus.as_ref().unwrap()[i - 20].is_focused(w));
                    }
                    let save = w.find("keychain-confirm-generate").bounds();
                    eprintln!("step {i} generate {save:?} pointer {:?}", w.mouse_position());
                    // The same scroll offset is retained from the algorithm
                    // through both switches. Only the last Tab reveals Save.
                    let expected = if i == 22 { 415. } else { 501. };
                    assert!((save.top() - px(expected)).abs() <= px(1.), "{save:?}");
                }).unwrap();
                app.capture_screenshot(handle).unwrap().save(out.join(format!("g-fido-{i}.png"))).unwrap();
            }
        }
        if key_empty && !fido_nav {
            app.update_window(handle, |_, w, _| {
                let import = w.find("kc-empty-imp").bounds();
                let generate = w.find("kc-empty-gen").bounds();
                eprintln!("Empty {name} import {import:?} generate {generate:?}");
                assert_eq!(import.size.height, px(40.));
                assert!((import.top() - px(325.)).abs() <= px(1.));
                assert_eq!(generate.left() - import.right(), px(8.));
            }).unwrap();
        }
        let image = app.capture_screenshot(handle).unwrap();
        assert!(image.pixels().any(|p| p != image.get_pixel(0, 0)));
        let prefix = if arabic { "g-ar" } else { "g" };
        let name = match name {
            "paired-details" if standalone => "standalone-details",
            "paired-export" if standalone => "standalone-export",
            "keys" if key_empty => "key-empty",
            "import" if key_empty => "key-empty-import",
            "generate" if key_empty => "key-empty-generate",
            "import" if key_nav => "key-nav",
            other => other,
        };
        image.save(out.join(format!("{prefix}-{name}.png"))).unwrap();
        if key_empty && name == "key-empty-import" {
            // The extra native action is quiet at rest and discoverable anywhere
            // in the header. Measure its own pixels, away from the mouse.
            let bounds = app.update_window(handle, |_, w, _| {
                w.find("keychain-import-advanced").bounds()
            }).unwrap();
            let scale = image.width() as f32 / 1250.;
            let x = (f32::from(bounds.left()) * scale) as u32;
            let y = (f32::from(bounds.top()) * scale) as u32;
            let side = (f32::from(bounds.size.width) * scale) as u32;
            let sample = |bitmap: &image::RgbaImage| {
                let mut pixels = Vec::new();
                for row in y..y + side {
                    for col in x..x + side {
                        pixels.push(*bitmap.get_pixel(col, row));
                    }
                }
                pixels
            };
            let idle = sample(&image);
            let mut move_to = |x: f32, y: f32| {
                use gpui_kit::InputEvent as _;
                app.update_window(handle, |_, w, cx| {
                    w.dispatch_event(MouseMoveEvent {
                        position: point(px(x), px(y)),
                        ..Default::default()
                    }.to_platform_input(), cx);
                }).unwrap();
                app.run_until_parked();
                sample(&app.capture_screenshot(handle).unwrap())
            };
            let hovered = move_to(950., 62.);
            let away = move_to(12., 12.);
            assert_eq!(idle, away);
            let changed = idle.iter().zip(&hovered).filter(|(a, b)| a != b).count();
            eprintln!("Advanced action header hover changed {changed} pixels");
            assert!(changed > 4);
        }
        if click_y.is_some() {
            pointer(&mut app, handle, 840., 97.);
        }
    }
}

fn pointer(app: &mut HeadlessAppContext, handle: AnyWindowHandle, x: f32, y: f32) {
    use gpui_kit::InputEvent as _;
    let position = point(px(x), px(y));
    let button = MouseButton::Left;
    let events = [
        MouseMoveEvent {
            position,
            ..Default::default()
        }
        .to_platform_input(),
        MouseDownEvent {
            position,
            button,
            click_count: 1,
            ..Default::default()
        }
        .to_platform_input(),
        MouseUpEvent {
            position,
            button,
            click_count: 1,
            ..Default::default()
        }
        .to_platform_input(),
    ];
    for event in events {
        app.update_window(handle, |_, w, cx| w.dispatch_event(event, cx))
            .unwrap();
        app.run_until_parked();
    }
}
