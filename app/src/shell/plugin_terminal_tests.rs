use super::*;
use crate::runtime::plugin_host_views as views;
use crate::shell::ui_test_support::{
    advance_between_actions, click, test_app, wait, window_with_app,
};
use netcatty_domain::models::{Host, HostProtocol as Stored, PluginConnectionConfig};
use netcatty_transport::traits::PluginHostService;
use std::io::Write;

const PROVIDER: &str = "org.example.stream.echo";
const PROTOCOL: &str = "plugin:org.example.stream.echo";

fn package(path: &std::path::Path) {
    let manifest = serde_json::json!({
        "manifestVersion": 1, "id":"org.example.stream","name":"stream","publisher":"example",
        "displayName":"Echo stream","version":"1.0.0","main":{"browser":"browser.js"},
        "engines":{"api":">=0.2.0 <0.3.0","netcatty":">=0.0.0"},
        "activationEvents":[format!("onProvider:{PROVIDER}"),"onProvider:org.example.stream.signin"],
        "permissions":{"required":["provider.connection","provider.authentication"]},
        "contributes":{"providers":[{"id":PROVIDER,"kind":"connection","label":"Echo"},
            {"id":"org.example.stream.signin","kind":"authentication","label":"Sign in"}]}
    });
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("netcatty.plugin.json", options).unwrap();
    writer.write_all(manifest.to_string().as_bytes()).unwrap();
    writer.start_file("browser.js", options).unwrap();
    writer
        .write_all(
            br#"
let sequence = 0;
export default {
    activate(api) {
        api.subscriptions.add(api.providers.register('org.example.stream.signin', 'authentication', ({operation,payload}) => {
            if (operation === 'begin') {
                if (payload.configuration.shortCode)
                    return {status:"challenge",challenge:{id:"expired",kind:"deviceCode",title:"Short code",
                        verificationUri:"https://example.invalid/short",userCode:"TEMP",
                        expiresAt:Date.now()+payload.configuration.shortCode}};
                return {status:"challenge",challenge:{id:"pass",kind:"password",title:"Sign in"}};
            }
            if (operation === 'respond') {
                if (payload.challengeId === "device" && payload.response === true)
                    return {status:"challenge",challenge:{id:"web",kind:"browser",title:"Browser sign in",url:"https://example.invalid/sign-in"}};
                if (payload.challengeId === "web" && payload.response === true)
                    return {status:"challenge",challenge:{id:"realm",kind:"choice",title:"Select realm",multiple:true,
                        choices:[{id:"discard",label:"Other",description:"Temporary"},
                            {id:"other",label:"Other"},{id:"target",label:"Target",
                            description:"\u754c".repeat(2042)+"needle"}]}};
                if (payload.challengeId === "realm" && JSON.stringify(payload.response) === '["other","target"]')
                    return {status:"authenticated"};
                if (payload.challengeId === "identity" && payload.response === "test-user")
                    return {status:"challenge",challenge:{id:"optional",kind:"confirmation",title:"Optional",
                        confirmLabel:"",cancelLabel:" "}};
                if (payload.challengeId === "optional" && payload.response === false)
                    return {status:"challenge",challenge:{id:"continue",kind:"confirmation",title:"Confirm",
                        confirmLabel:"Continue ".repeat(13)+"once",cancelLabel:"Cancel"}};
                if (payload.challengeId === "continue" && payload.response === true)
                    return {status:"challenge",challenge:{id:"device",kind:"deviceCode",title:"Verify device",
                        verificationUri:"http://127.0.0.1:8171/device",userCode:"ABCD",expiresAt:Date.now()+60000}};
                const lease = payload.response;
                if (!["pass","otp"].includes(payload.challengeId) || lease.kind !== "secret-lease" ||
                    typeof lease.id !== "string" || typeof lease.expiresAt !== "number" ||
                    lease.operationId !== payload.operationId ||
                    Object.keys(lease).sort().join(",") !== "expiresAt,id,kind,operationId")
                    throw Error("Expected a one-use opaque lease");
                if (payload.challengeId === "pass")
                    return {status:"challenge",challenge:{id:"otp",kind:"otp",title:"Sign in"}};
                return {status:"challenge",challenge:{id:"identity",kind:"text",title:"Sign in"}};
            }
            if (operation === 'cancel') return;
        }));
        api.subscriptions.add(api.providers.register('org.example.stream.echo', 'connection', {
            validateConfiguration() {return {valid:true,issues:[]}},
            probe() {return {available:true}},
            async open({payload, input, output}) {
                if (payload.configuration.note !== 'private-field' ||
                    payload.credential ||
                    (payload.authenticationProviderId && payload.authenticationProviderId !== "org.example.stream.signin") ||
                    payload.password || payload.username || payload.startupCommand ||
                    payload.columns < 1 || payload.rows < 1) throw Error('Unexpected provider data');
                const source = await input;
                (async () => {
                    for (;;) {
                        const bytes = await source.read();
                        if (!bytes) return;
                        await output.write(bytes);
                    }
                })().catch(() => {});
                return {connectionId:'echo'+(++sequence), status:'connected'};
            },
            resize(){}, signal(){}, close(){}, reconnect(){},
            getStatus(){return {status:'connected'}}
        }));
    }
}
"#,
        )
        .unwrap();
    writer.finish().unwrap();
}

fn saved_host() -> Host {
    Host {
        id: "echo-host".into(),
        label: "Echo".into(),
        hostname: "localhost".into(),
        username: "not-forwarded".into(),
        identity_id: Some("unavailable-identity".into()),
        startup_command: Some("unexpected-startup".into()),
        protocol: Some(Stored::Plugin(PROTOCOL.into())),
        plugin_connection: Some(PluginConnectionConfig {
            provider_id: PROVIDER.into(),
            configuration: serde_json::json!({"note":"private-field"}),
            credential_id: None,
            authentication_provider_id: None,
            extras: Default::default(),
        }),
        ..Default::default()
    }
}

#[::core::prelude::v1::test]
fn provider_specs_never_fall_back_or_log_private_configuration() {
    let mut saved = saved_host();
    let entry = crate::runtime::vault_runtime::domain_host_to_ui(&saved);
    assert_eq!(entry.protocol, HostProtocol::Plugin);
    assert!(launch_spec_from_host(&entry, None).is_none());
    let launch = TerminalLaunchSpec::plugin(&saved).unwrap();
    assert!(launch.ssh_config().is_none());
    assert!(launch.network_target().is_none());
    assert!(!format!("{launch:?}").contains("private-field"));
    saved.plugin_connection.as_mut().unwrap().credential_id = Some("x".into());
    assert!(TerminalLaunchSpec::plugin(&saved).is_none());
    saved.plugin_connection.as_mut().unwrap().credential_id = None;
    saved.protocol = Some(Stored::Plugin("plugin:org.example.stream.other".into()));
    assert!(TerminalLaunchSpec::plugin(&saved).is_none());
}

#[::core::prelude::v1::test]
fn installed_provider_uses_live_terminal_reconnect_workspace_and_teardown() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("stream.ncpkg");
    package(&path);
    let app = test_app();
    app.background_executor.allow_parking();
    let (_app, shell, mut ui) = window_with_app(root.path(), app);
    let (service, runtime) = ui.read(|cx| {
        let dir = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
        (
            views::controller(Some(dir), cx)
                .unwrap()
                .plugin_host_service(),
            TokioRuntime::handle(cx),
        )
    });
    let plugin = runtime.block_on(service.install_ncpkg(&path)).unwrap();
    runtime
        .block_on(service.set_enabled(&plugin.id, true))
        .unwrap();
    for permission in ["provider.connection", "provider.authentication"] {
        let policy = service
            .permission_snapshot(&plugin.id, &plugin.version)
            .unwrap();
        service
            .set_permission_mode(&plugin.id, permission, "allow", &policy.policy_revision)
            .unwrap();
    }
    let opened = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    ui.update(|w, cx| {
        w.activate_window();
        views::sync_vault_pages(cx);
        cx.write_to_clipboard(ClipboardItem::new_string("untouched".into()));
        shell.update(cx, |s, _| {
            let calls = opened.clone();
            s.open_external_url = Some(std::sync::Arc::new(move |url| {
                calls.lock().unwrap().push(url.to_owned());
                Ok(())
            }));
        });
    });
    // No input or repaint should be necessary to cancel the outstanding request.
    // The second attempt reuses the session ID, testing reservation cleanup.
    for expire in [true, false] {
        let mut config = saved_host().plugin_connection.unwrap();
        config.authentication_provider_id = Some("org.example.stream.signin".into());
        config.configuration = serde_json::json!({"shortCode": if expire { 1200 } else { 60000 }});
        let host = service.clone();
        let attempt = runtime.spawn(async move {
            host.connect_terminal(
                "sign-in-retry".into(), config, 80, 24, tokio_util::sync::CancellationToken::new(),
            ).await
        });
        wait(&mut ui, "temporary device code", |u| {
            u.debug_bounds("plugin-copy-device-code").is_some()
        });
        if !expire {
            click(&mut ui, "plugin-cancel");
        }
        wait(&mut ui, "device code dismissed", |u| {
            attempt.is_finished() && u.debug_bounds("plugin-browser").is_none()
                && u.debug_bounds("plugin-copy-device-code").is_none()
                && u.read(|cx| shell.read(cx).plugin_prompts.is_empty())
        });
        assert!(runtime.block_on(attempt).unwrap().is_err());
        assert!(opened.lock().unwrap().is_empty());
        assert_eq!(
            ui.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text())).as_deref(),
            Some("untouched")
        );
    }
    let (tab, sid) = ui.update(|w, cx| {
        w.activate_window();
        views::sync_vault_pages(cx);
        shell.update(cx, |s, cx| {
            let calls = opened.clone();
            s.open_external_url = Some(std::sync::Arc::new(move |url| {
                let mut urls = calls.lock().unwrap();
                urls.push(url.to_owned());
                if urls.len() == 1 {
                    return Err(std::io::Error::other("retry"));
                }
                Ok(())
            }));
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            let mut saved = saved_host();
            saved
                .plugin_connection
                .as_mut()
                .unwrap()
                .authentication_provider_id = Some("org.example.stream.signin".into());
            payload.hosts.push(saved.clone());
            vault.replace_payload(payload).unwrap();
            let entry = crate::runtime::vault_runtime::domain_host_to_ui(&saved);
            let effective = s.resolved_session_host("", &saved.id).unwrap();
            assert!(effective.identity_id.is_none() && effective.startup_command.is_none());
            assert!(s.quick_session_password("", &saved.id).is_none());
            assert!(s.sftp_ssh_config(&entry, "").is_none());
            let mut forged = entry.clone();
            forged.protocol = HostProtocol::Ssh;
            assert!(s.terminal_launch_for_host("", &forged, None).is_none());
            s.ungrouped_hosts.push(entry);
            s.activate_vault_host(saved.id, w, cx);
            let tab = s.active_tab_id.clone();
            let sid = s.workspace_controller.focused_session_id(&tab, cx).unwrap();
            (tab, sid)
        })
    });
    let echo = |ui: &mut VisualTestContext, sid: &str, data: &'static str| {
        wait(ui, "provider connection", |u| {
            u.read(|cx| {
                let sessions = &shell.read(cx).workspace_controller.sessions;
                let entity = sessions.get_session(sid).unwrap();
                let terminal = entity.read(cx);
                assert_eq!(terminal.protocol, PROTOCOL);
                assert_eq!(terminal.host_id.as_deref(), Some("echo-host"));
                assert!(terminal.network_target.is_none() && terminal.ssh_transport.is_none());
                assert!(sessions.get_ssh_connection(sid).is_none());
                assert_ne!(
                    terminal.status,
                    netcatty_terminal::SessionStatus::Error,
                    "{:?}",
                    terminal.last_error
                );
                terminal.status == netcatty_terminal::SessionStatus::Connected
            })
        });
        ui.read(|cx| {
            let sessions = &shell.read(cx).workspace_controller.sessions;
            let entity = sessions.get_session(sid).unwrap();
            entity
                .read(cx)
                .sink
                .send_user_input(bytes::Bytes::from_static(data.as_bytes()), false);
        });
        wait(ui, "provider echo appears in native terminal", |u| {
            u.read(|cx| {
                shell
                    .read(cx)
                    .workspace_controller
                    .sessions
                    .screen_snapshot_text(sid, 80, cx)
                    .unwrap()
                    .contains(data)
            })
        });
        ui.read(|cx| {
            Arc::downgrade(
                &shell
                    .read(cx)
                    .workspace_controller
                    .sessions
                    .get_transport(sid)
                    .unwrap(),
            )
        })
    };
    wait(&mut ui, "masked authentication challenge", |u| {
        u.debug_bounds("plugin-prompt-input").is_some()
    });
    assert!(ui.debug_bounds("plugin-auth-password").is_some());
    let answer = ui.read(|cx| {
        let weak = shell
            .read(cx)
            .plugin_prompts
            .front()
            .unwrap()
            .prompt_input();
        assert!(weak
            .upgrade()
            .unwrap()
            .read(cx)
            .context_menu_capabilities()
            .is_masked());
        weak
    });
    click(&mut ui, "plugin-prompt-input");
    ui.simulate_input(&uuid::Uuid::new_v4().to_string());
    ui.run_until_parked();
    click(&mut ui, "plugin-approve");
    for (selector, masked) in [("plugin-auth-otp", true), ("plugin-auth-value", false)] {
        wait(&mut ui, selector, |u| u.debug_bounds(selector).is_some());
        let field = ui.read(|cx| shell.read(cx).plugin_prompts.front().unwrap().prompt_input());
        assert_eq!(ui.read(|cx| field.upgrade().unwrap().read(cx).context_menu_capabilities().is_masked()), masked);
        click(&mut ui, "plugin-prompt-input");
        ui.simulate_input(if masked { "123456" } else { "test-user" });
        advance_between_actions(&mut ui);
        ui.simulate_keystrokes("enter");
        wait(&mut ui, "previous authentication field released", |_| field.upgrade().is_none());
    }
    for (challenge, button) in [("optional", "plugin-cancel"), ("continue", "plugin-approve")] {
        wait(&mut ui, challenge, |u| {
            u.debug_bounds("plugin-approve").is_some()
                && u.read(|cx| shell.read(cx).plugin_prompts.front().is_some_and(|p| {
                    p.fixture_confirmation("org.example.stream")["id"] == challenge
                }))
        });
        let approve = ui.debug_bounds("plugin-approve").unwrap();
        let cancel = ui.debug_bounds("plugin-cancel").unwrap();
        if challenge == "continue" {
            assert!(approve.size.height > cancel.size.height);
        }
        click(&mut ui, button);
        advance_between_actions(&mut ui);
    }
    for (index, url) in [
        "http://127.0.0.1:8171/device",
        "https://example.invalid/sign-in",
    ]
    .iter()
    .enumerate()
    {
        wait(&mut ui, "sign-in button", |u| {
            u.debug_bounds("plugin-browser").is_some()
        });
        assert_eq!(
            ui.debug_bounds("plugin-copy-device-code").is_some(),
            index == 0
        );
        if index == 0 {
            ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("before".into())));
            click(&mut ui, "plugin-copy-device-code");
            advance_between_actions(&mut ui);
            assert_eq!(
                ui.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
                    .as_deref(),
                Some("ABCD")
            );
            assert!(opened.lock().unwrap().is_empty());
            assert!(ui.debug_bounds("plugin-copy-device-code").is_some());
            click(&mut ui, "plugin-browser");
            wait(&mut ui, "sign-in retry", |u| {
                u.debug_bounds("plugin-open-failed").is_some()
            });
            advance_between_actions(&mut ui);
        }
        click(&mut ui, "plugin-browser");
        advance_between_actions(&mut ui);
        assert_eq!(opened.lock().unwrap()[index + 1], *url);
        assert!(ui.debug_bounds("plugin-open-failed").is_none());
        assert!(ui.debug_bounds("plugin-browser").is_some());
        click(&mut ui, "plugin-approve");
        advance_between_actions(&mut ui);
    }
    wait(&mut ui, "authentication choices", |u| {
        u.debug_bounds("plugin-prompt-choices-option-1").is_some()
    });
    // Removing the last checked realm from the keyboard disables approval.
    ui.simulate_keystrokes("down enter");
    advance_between_actions(&mut ui);
    click(&mut ui, "plugin-auth-review");
    advance_between_actions(&mut ui);
    ui.simulate_keystrokes("enter");
    advance_between_actions(&mut ui);
    assert!(ui.debug_bounds("plugin-prompt-choices-option-0").is_none());
    click(&mut ui, "plugin-approve");
    advance_between_actions(&mut ui);
    assert!(ui.debug_bounds("plugin-auth-back").is_some());
    click(&mut ui, "plugin-auth-back");
    advance_between_actions(&mut ui);
    // Focus and highlight return to the first realm. Select both same-label IDs.
    ui.simulate_keystrokes("enter down enter");
    advance_between_actions(&mut ui);
    assert!(ui.debug_bounds("plugin-auth-choice-detail").is_some());
    ui.simulate_input("needle");
    wait(&mut ui, "match at end of long description", |u| {
        u.debug_bounds("plugin-prompt-choices-option-1").is_none()
            && u.debug_bounds("plugin-prompt-choices-option-0").is_some()
    });
    assert!(ui.debug_bounds("plugin-auth-choice-detail").is_some());
    click(&mut ui, "plugin-prompt-choices-option-0");
    advance_between_actions(&mut ui);
    click(&mut ui, "plugin-auth-review");
    wait(&mut ui, "all three selected realms", |u| {
        u.debug_bounds("plugin-auth-review-hint").is_some()
            && u.debug_bounds("plugin-prompt-choices-option-2").is_some()
    });
    // Remove just the first hidden ID. The provider rejects any other response.
    click(&mut ui, "plugin-prompt-choices-option-0");
    advance_between_actions(&mut ui);
    assert!(ui.debug_bounds("plugin-prompt-choices-option-2").is_none());
    assert!(ui.debug_bounds("plugin-prompt-choices-option-1").is_some());
    click(&mut ui, "plugin-auth-back");
    advance_between_actions(&mut ui);
    assert!(ui.debug_bounds("plugin-auth-review-hint").is_none());
    assert!(ui.debug_bounds("plugin-prompt-choices-option-1").is_none());
    assert!(ui.debug_bounds("plugin-prompt-choices-option-0").is_some());
    click(&mut ui, "plugin-approve");
    let first = echo(&mut ui, &sid, "first-input");
    // The headless GPUI backend only drains queued next-frame handlers on request.
    advance_between_actions(&mut ui);
    wait(&mut ui, "masked prompt released", |u| {
        assert!(u.debug_bounds("plugin-prompt-input").is_none());
        answer.upgrade().is_none()
    });
    ui.update(|_, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string("host-only".into()));
        let entity = shell
            .read(cx)
            .workspace_controller
            .sessions
            .get_session(&sid)
            .unwrap();
        entity.update(cx, |terminal, _| {
            terminal.config.osc52_clipboard = netcatty_terminal::Osc52Policy::Prompt;
            terminal.config.osc_notifications = netcatty_terminal::OscNotificationMode::Always;
            terminal.sink.send_bytes(bytes::Bytes::from_static(
                b"\x1b]52;c;dGVzdA==\x07\x1b]52;c;?\x07\x1b]7337;/file\x07\x1b]9;notice\x07",
            ));
        });
    });
    echo(&mut ui, &sid, "boundary-check");
    ui.update(|_, cx| {
        let entity = shell
            .read(cx)
            .workspace_controller
            .sessions
            .get_session(&sid)
            .unwrap();
        let terminal = entity.read(cx);
        assert!(terminal.osc52_read_prompt.is_none() && terminal.osc7337_confirm.is_none());
        assert!(terminal.notifications.is_empty());
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().as_deref(),
            Some("host-only")
        );
    });
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let snapshot = s.snapshot_terminal_workspace(&tab, cx).unwrap();
            assert_eq!(snapshot.panes[&sid].protocol, PROTOCOL);
            assert!(!serde_json::to_string(&snapshot)
                .unwrap()
                .contains("private-field"));
            // Subsequent opens use the user's current profile. No stale challenge or lease.
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            let saved = payload
                .hosts
                .iter_mut()
                .find(|h| h.id == "echo-host")
                .unwrap();
            saved
                .plugin_connection
                .as_mut()
                .unwrap()
                .authentication_provider_id = None;
            vault.replace_payload(payload).unwrap();
            s.workspace_controller.sessions.disconnect_session(&sid, cx);
            assert!(s.reconnect_terminal_session(&sid, cx));
        })
    });
    let second = echo(&mut ui, &sid, "second-input");
    ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&tab, cx)));
    wait(&mut ui, "reconnected streams released", |_| {
        first.upgrade().is_none() && second.upgrade().is_none()
    });
    let cycles = std::env::var("NETCATTY_TEST_CONNECTION_CYCLES")
        .map(|n| n.parse::<u32>().unwrap())
        .unwrap_or(1);
    assert!(cycles > 0);
    let observe_pane = |u: &mut VisualTestContext, tab: &str, id: &str| {
        u.read(|cx| {
            let controller = &shell.read(cx).workspace_controller;
            let view = controller.get_workspace(tab).unwrap().downgrade();
            let terminal = controller.sessions.get_session(id).unwrap().downgrade();
            (view, terminal)
        })
    };
    for cycle in 1..=cycles {
        let (ws, pane) = ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                let ws = s
                    .create_workspace_targets(false, &["echo-host".into()], cx)
                    .unwrap()
                    .unwrap();
                let pane = s.workspace_controller.focused_session_id(&ws, cx).unwrap();
                (ws, pane)
            })
        });
        let third = echo(&mut ui, &pane, "workspace-input");
        let original_pane = observe_pane(&mut ui, &ws, &pane);
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                let snapshot = s.snapshot_terminal_workspace(&ws, cx).unwrap();
                let tab = s.tabs.iter().find(|tab| tab.id == ws).unwrap().clone();
                let json = serde_json::to_string(&snapshot).unwrap();
                assert!(!json.contains("private-field"));
                s.workspace_controller.close_workspace(&ws, cx);
                s.restored_workspaces
                    .insert(ws.clone(), serde_json::from_str(&json).unwrap());
                assert!(s.restore_terminal_workspace(&tab, cx));
            })
        });
        let restored = echo(&mut ui, &pane, "restored-workspace-input");
        let restored_pane = observe_pane(&mut ui, &ws, &pane);
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.close_tab(&ws, cx);
                assert!(s.workspace_controller.sessions.get_session(&sid).is_none());
                assert!(s.workspace_controller.sessions.get_session(&pane).is_none());
            })
        });
        advance_between_actions(&mut ui);
        wait(&mut ui, "all transports dropped", |_| {
            [&third, &restored].iter().all(|t| t.upgrade().is_none())
        });
        wait(&mut ui, "workspace and terminal entities released", |_| {
            [&original_pane, &restored_pane]
                .into_iter()
                .all(|(view, terminal)| view.upgrade().is_none() && terminal.upgrade().is_none())
        });
        if cycle % 10 == 0 {
            let history = ui.read(|cx| shell.read(cx).vault_subpages.logs.logs.len());
            eprintln!(
                "provider workspace cycle {cycle}: open, echo, restore, echo, release passed; history entries {history}"
            );
        }
    }
    // Locking must discard a partially entered response without approving it or
    // leaving the password editor in GPUI's window-level input registry.
    let (tab, sid) = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            let host = payload
                .hosts
                .iter_mut()
                .find(|h| h.id == "echo-host")
                .unwrap();
            host.plugin_connection
                .as_mut()
                .unwrap()
                .authentication_provider_id = Some("org.example.stream.signin".into());
            vault.replace_payload(payload).unwrap();
            s.activate_vault_host("echo-host".into(), w, cx);
            let tab = s.active_tab_id.clone();
            let sid = s.workspace_controller.focused_session_id(&tab, cx).unwrap();
            (tab, sid)
        })
    });
    wait(&mut ui, "new challenge before lock", |u| {
        u.debug_bounds("plugin-prompt-input").is_some()
    });
    click(&mut ui, "plugin-prompt-input");
    ui.simulate_input(&uuid::Uuid::new_v4().to_string());
    let pending = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let field = s.plugin_prompts.front().unwrap().prompt_input();
            assert!(!field.upgrade().unwrap().read(cx).value().is_empty());
            // The periodic settings refresh releases a lock on an unconfigured profile.
            // Configure the temporary profile before testing cancellation across frames.
            s.settings_runtime
                .as_mut()
                .unwrap()
                .set_app_lock_password("test-only")
                .unwrap();
            s.lock_profile(AppLockReason::Manual, cx);
            s.refresh_lock_preferences(cx);
            assert!(s.app_locked && s.app_lock_runtime.read(cx).is_locked());
            assert!(s.plugin_prompts.is_empty());
            field
        })
    });
    advance_between_actions(&mut ui);
    wait(&mut ui, "locked challenge released", |u| {
        u.debug_bounds("plugin-prompt-input").is_none() && pending.upgrade().is_none()
    });
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            assert!(s.app_locked);
            assert!(s
                .workspace_controller
                .sessions
                .get_transport(&sid)
                .is_none());
            s.close_tab(&tab, cx);
        })
    });
    runtime
        .block_on(service.set_enabled(&plugin.id, false))
        .unwrap();
}
