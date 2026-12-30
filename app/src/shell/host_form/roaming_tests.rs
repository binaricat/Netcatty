use super::*;

fn group_transport(
    ui: &mut VisualTestContext,
    shell: &Entity<NetcattyShell>,
    mosh: Option<bool>,
    et: Option<bool>,
) {
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            let group = payload
                .group_configs
                .iter_mut()
                .find(|v| v.path == "Ops")
                .unwrap();
            group.x11_forwarding = Some(true);
            group.mosh_enabled = mosh;
            group.et_enabled = et;
            vault.replace_payload(payload).unwrap();
            s.refresh_named_rows();
            s.open_edit_host_aside("target", w, cx);
        })
    });
    frame(ui);
}

#[::core::prelude::v1::test]
fn host_x11_inherited_switch_sets_explicit_off_and_roaming_drops_override() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    fixture(&mut ui, &shell, json!({}));
    group_transport(&mut ui, &shell, None, None);
    assert!(save_reopen(&mut ui, &shell).x11_forwarding.is_none());
    scroll_click(&mut ui, "host-aside-x11-toggle");
    assert_eq!(save_reopen(&mut ui, &shell).x11_forwarding, Some(false));
    ui.read(|cx| {
        assert_eq!(
            shell
                .read(cx)
                .resolved_session_host("test", "target")
                .unwrap()
                .x11_forwarding,
            Some(false)
        )
    });
    scroll_click(&mut ui, "host-aside-x11-toggle");
    assert_eq!(save_reopen(&mut ui, &shell).x11_forwarding, Some(true));
    scroll_click(&mut ui, "host-aside-et-toggle");
    frame(&mut ui);
    assert!(ui.debug_bounds("host-aside-x11-toggle").is_none());
    let h = save_reopen(&mut ui, &shell);
    assert!(h.x11_forwarding.is_none());
    assert_eq!((h.et_enabled, h.mosh_enabled), (Some(true), Some(false)));
    ui.read(|cx| {
        assert!(shell
            .read(cx)
            .resolved_session_host("test", "target")
            .unwrap()
            .x11_forwarding
            .is_none())
    });
}

#[::core::prelude::v1::test]
fn host_x11_hidden_on_group_transport_until_off_reset_disables_competitor() {
    for (mosh, toggle, other, reset, badge) in [
        (
            true,
            "host-aside-mosh-toggle",
            "host-aside-et-toggle",
            "host-mosh-reset",
            "host-mosh-inherited",
        ),
        (
            false,
            "host-aside-et-toggle",
            "host-aside-mosh-toggle",
            "host-et-reset",
            "host-et-inherited",
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = offline_window(root.path());
        fixture(&mut ui, &shell, json!({}));
        group_transport(
            &mut ui,
            &shell,
            mosh.then_some(true),
            (!mosh).then_some(true),
        );
        assert!(ui.debug_bounds(badge).is_some());
        assert!(ui.debug_bounds("host-aside-x11-toggle").is_none());
        if !mosh {
            assert!(ui.debug_bounds("host-aside-prefer-interactive").is_none());
        }
        scroll_click(&mut ui, toggle);
        let h = save_reopen(&mut ui, &shell);
        assert_eq!(
            if mosh { h.mosh_enabled } else { h.et_enabled },
            Some(false)
        );
        assert!(ui.debug_bounds("host-aside-x11-toggle").is_some());
        scroll_click(&mut ui, other);
        let h = save_reopen(&mut ui, &shell);
        assert_eq!(if mosh { h.et_enabled } else { h.mosh_enabled }, Some(true));
        scroll_click(&mut ui, reset);
        let h = save_reopen(&mut ui, &shell);
        assert_eq!(
            (h.mosh_enabled, h.et_enabled),
            ((!mosh).then_some(false), mosh.then_some(false))
        );
        assert!(ui.debug_bounds(badge).is_some());
        assert!(ui.debug_bounds("host-aside-x11-toggle").is_none());
        ui.read(|cx| {
            let effective = shell
                .read(cx)
                .resolved_session_host("test", "target")
                .unwrap();
            assert_eq!(
                (effective.mosh_enabled, effective.et_enabled),
                (Some(mosh), Some(!mosh))
            );
            assert!(effective.x11_forwarding.is_none());
        });
    }
}
