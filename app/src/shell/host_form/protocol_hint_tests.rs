use super::*;
use crate::shell::ui_test_support::offline_window;
use netcatty_ui::i18n::Messages;

#[::core::prelude::v1::test]
fn protocol_hints_follow_language_and_group_without_replacing_input() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|w,cx| {
        shell.update(cx,|s,cx|{
        let vault = s.vault_runtime.as_mut().unwrap();
        let mut p=vault.payload().clone();
        p.custom_groups=vec!["Team".into(),"Team/Apps".into()];
        p.group_configs.push(serde_json::from_value(serde_json::json!({
            "path":"Team", "username":"ops", "telnetUsername":"relay", "telnetPort":2304,
            "startupCommand":"echo team","etPort":2066,
            "rdpConfig":{"port":3391,"domain":"LAB","username":"rdp-user","tunnelTargetHost":"desktop.invalid","alternateShell":"cmd.exe","width":1600},
            "vncConfig":{"port":5907,"username":"vnc-user","tunnelTargetHost":"screen.invalid"}
        })).unwrap());
        vault.replace_payload(p).unwrap();
        s.refresh_named_rows();
        for locale in ["ar","en"] {
            let m=Messages::for_locale(locale);
            cx.set_global(m);
            let owner = w.window_handle().window_id();
            let check = |key:&str, expected:&str,cx:&App|{
                let field = UiInputRegistry::input(owner,key,cx).unwrap_or_else(||panic!("missing {key}"));
                assert_eq!(field.read(cx).presentation().placeholder().as_ref(),expected,"{key}");
            };
            s.open_new_host_aside(HostProtocol::Ssh,w,cx);
            for (key,label) in [
                (KEY_TELNET_USER,"hostDetails.telnet.username"),
                (KEY_TELNET_PASSWORD,"hostDetails.telnet.password"),
                (KEY_RDP_USER,"hostDetails.rdp.usernamePlaceholder"),
                (KEY_VNC_USER,"hostDetails.vnc.usernamePlaceholder"),
                (KEY_RDP_DOMAIN,"hostDetails.rdp.domainPlaceholder"),
                (KEY_RDP_PASSWORD,"hostDetails.password.placeholder"),
                (KEY_VNC_PASSWORD,"hostDetails.password.placeholder"),
                (KEY_SUB_PROXY_PASS,"hostDetails.proxyPanel.passwordPlaceholder"),
                (KEY_SUB_PROXY_HOST,"hostDetails.proxyPanel.hostPlaceholder"),
                (KEY_SUB_PROXY_CMD,"hostDetails.proxyPanel.commandPlaceholder"),
            ] {
                assert!(!m.text(label).is_empty() && label != m.text(label));
                check(key,m.text(label),cx);
            }
            UiInputRegistry::set_value(KEY_RDP_USER,"operator",w,cx);
            s.handle_vault_action(VaultAction::SelectAsideGroup("Team".into()),w,cx);
            for (key,text) in [(KEY_RDP_USER,"rdp-user"),(KEY_RDP_DOMAIN,"LAB"),(KEY_VNC_USER,"vnc-user"),(KEY_RDP_TARGET,"desktop.invalid"),(KEY_VNC_TARGET,"screen.invalid")]{
                check(key,text,cx);
            }
            assert_eq!(UiInputRegistry::value(owner,KEY_RDP_USER,cx),"operator");
            assert!(UiInputRegistry::value(owner,KEY_VNC_USER,cx).is_empty());
            s.handle_vault_action(VaultAction::SelectAsideGroup(String::new()),w,cx);
            check(KEY_RDP_USER,m.text("hostDetails.rdp.usernamePlaceholder"),cx);
            check(KEY_RDP_TARGET,"127.0.0.1",cx);
            assert_eq!(UiInputRegistry::value(owner,KEY_RDP_USER,cx),"operator");
            for (proto,user) in [(HostProtocol::Rdp,"rdp-user"),(HostProtocol::Vnc,"vnc-user")]{
                s.open_new_host_aside(proto,w,cx);
                s.handle_vault_action(VaultAction::SelectAsideGroup("Team".into()),w,cx);
                assert_eq!(s.aside_username_input.read(cx).presentation().placeholder().as_ref(),user);
                assert_eq!(s.aside_domain_input.read(cx).presentation().placeholder().as_ref(),"LAB");
                assert!(s.aside_username_input.read(cx).value().is_empty());
                s.aside_hostname_input.update(cx,|i,cx|i.set_value("target.invalid",w,cx));
                let saved=s.host_form_value(cx).unwrap();
                assert!(saved.username.is_empty());
                assert!(saved.rdp_config.as_ref().is_none_or(|r|r.domain.is_none()&&r.username.is_none()&&r.tunnel_target_host.is_none()));
                assert!(saved.vnc_config.as_ref().is_none_or(|v|v.username.is_none()&&v.tunnel_target_host.is_none()));
            }
            s.open_group_form("Team/Apps",w,cx);
            use group_protocols::*;
            for (key,text) in [(KEY_GROUP_USER,"ops"),(TEL_USER,"relay"),(TEL_PORT,"2304"),(TEL_PASS,m.text("hostDetails.telnet.password")),(RDP_PORT,"3391"),(RDP_USER,"rdp-user"),(RDP_DOMAIN,"LAB"),(VNC_USER,"vnc-user"),(VNC_TARGET,"screen.invalid"),("group-aside.rdp.alternateShell","cmd.exe"),("group-aside.rdp.width","1600"),(KEY_GROUP_ET_PORT,"2066")]{
                check(key,text,cx);
                assert!(UiInputRegistry::value(owner,key,cx).is_empty(),"{key}");
            }
            let field = UiInputRegistry::ensure_textarea(KEY_GROUP_START,"","",w,cx);
            assert_eq!(field.read(cx).presentation().placeholder().as_ref(),"echo team");
            assert!(field.read(cx).value().is_empty());
        }
    });
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn desktop_identity_picker_reaches_later_matches_and_applies_saved_domain() {
    use crate::shell::ui_test_support::{click, scroll_click};
    use gpui_kit::test::TestWindowExt;
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|w,cx| {
        shell.update(cx,|s,cx| {
            let v=s.vault_runtime.as_mut().unwrap();
            let mut data=v.payload().clone();
            data.custom_groups=vec!["Team".into()];
            data.identities=serde_json::from_value(serde_json::json!([
                {"id":"key","label":"Lab key","username":"key","domain":"LAB","authMethod":"key","created":0}
            ])).unwrap();
            for i in 0..8 {
                data.identities.push(serde_json::from_value(serde_json::json!({
                    "id":format!("id{i}"),"label":format!("Account {i}"),"username":format!("user{i}"),
                    "domain":if i==7{"LAB"}else{"OTHER"},"authMethod":"password","created":1
                })).unwrap());
            }
            v.replace_payload(data).unwrap();
            s.refresh_named_rows();
            s.open_new_host_aside(HostProtocol::Rdp,w,cx);
        });
        w.render_frame(cx);
    });
    scroll_click(&mut ui, "host-aside.rdp-user-chevron");
    ui.simulate_keystrokes("down down down down down down down down enter");
    ui.run_until_parked();
    ui.update(|w, cx| {
        let draft = HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx);
        assert_eq!(draft.selected_identity_id.as_deref(), Some("id7"));
        assert_eq!(
            shell.read(cx).aside_domain_input.read(cx).value().as_ref(),
            "LAB"
        );
        shell.update(cx, |s, cx| s.open_new_host_aside(HostProtocol::Vnc, w, cx));
        w.render_frame(cx);
    });
    scroll_click(&mut ui, "host-aside.vnc-user-chevron");
    ui.simulate_input(" lAb ");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("host-aside.vnc-user-opt-1").is_none());
    click(&mut ui, "host-aside.vnc-user-opt-0");
    ui.update(|w, cx| {
        let draft = HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx);
        assert_eq!(draft.selected_identity_id.as_deref(), Some("id7"));
        shell.update(cx, |s, cx| s.open_group_form("Team", w, cx));
        w.render_frame(cx);
    });
    scroll_click(&mut ui, "group-protocol-rdp");
    scroll_click(&mut ui, "group-protocol-add");
    scroll_click(&mut ui, "group-aside.rdp.user-suggest-chevron");
    ui.simulate_input("lab");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "group-aside.rdp.user-suggest-opt-0");
    click(&mut ui, "group-aside-save-check");
    ui.read(|cx| {
        let vault = shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .reopen()
            .unwrap();
        let saved = vault
            .payload()
            .group_configs
            .iter()
            .find(|g| g.path == "Team")
            .unwrap()
            .rdp_config
            .as_ref()
            .unwrap();
        assert_eq!(saved.identity_id.as_deref(), Some("id7"));
        assert_eq!(saved.domain.as_deref(), Some("LAB"));
        assert_eq!(saved.use_host_credentials, Some(false));
    });
    app.quit();
}
