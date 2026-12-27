use super::*;
use crate::chrome::vault::VaultListItem;
use crate::shell::ui_test_support::offline_window;
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::Host;

struct OtherWindow;
impl Render for OtherWindow {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

#[::core::prelude::v1::test]
fn marquee_capture_loss_restores_the_selection_and_ends_the_drag() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = offline_window(root.path());
    ui.update(|w, cx| {
        w.activate_window();
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload.hosts = ["alpha", "beta"]
                .map(|name| Host {
                    id: name.into(),
                    label: name.into(),
                    hostname: format!("{name}.invalid"),
                    ..Default::default()
                })
                .to_vec();
            vault.replace_payload(payload).unwrap();
            s.ungrouped_hosts = vault
                .to_ui_host_groups()
                .into_iter()
                .find(|g| g.path.is_empty())
                .unwrap()
                .hosts;
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            s.handle_vault_action(VaultAction::SetViewMode(VaultViewMode::List), w, cx);
        });
    });
    let selection = |ui: &mut VisualTestContext| {
        ui.update(|_, cx| {
            let s = shell.read(cx);
            (s.vault_selected_hosts.clone(), s.vault_multi_select)
        })
    };
    let shift = Modifiers {
        shift: true,
        ..Default::default()
    };
    let command = Modifiers {
        platform: true,
        ..Default::default()
    };
    for (blur, modifiers) in [
        (false, Default::default()),
        (false, shift),
        (false, command),
        (true, Default::default()),
    ] {
        let baseline = if blur {
            HashSet::from(["beta".to_owned()])
        } else {
            HashSet::new()
        };
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_vault_action(VaultAction::MarqueeSelection(baseline.clone(), blur), w, cx);
                // Keyboard focus on beta must not select it when the drag only hits alpha.
                s.vault_focused_item = Some(VaultListItem::Host("beta".into()));
                cx.notify();
            })
        });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        let bounds = ui.debug_bounds("vault-host-card-alpha").unwrap();
        let start = point(bounds.left() - px(6.), bounds.center().y);
        let end = bounds.center();
        ui.simulate_mouse_down(start, MouseButton::Left, modifiers);
        ui.simulate_mouse_move(end, Some(MouseButton::Left), modifiers);
        assert_eq!(selection(&mut ui), (HashSet::from(["alpha".into()]), true));
        if blur {
            let other = ui
                .cx
                .open_window(size(px(320.), px(240.)), |_, _| OtherWindow);
            other
                .update(&mut ui.cx, |_, w, _| w.activate_window())
                .unwrap();
            ui.run_until_parked();
            assert!(!ui.update(|w, _| w.is_window_active()));
        } else {
            ui.simulate_mouse_move(end, None, Default::default());
        }
        assert_eq!(selection(&mut ui), (baseline.clone(), blur));
        // A late motion or button-up must not resume the interrupted gesture.
        ui.simulate_mouse_move(end, Some(MouseButton::Left), modifiers);
        ui.simulate_mouse_up(end, MouseButton::Left, Default::default());
        assert_eq!(selection(&mut ui), (baseline, blur));
    }
    app.quit();
}
