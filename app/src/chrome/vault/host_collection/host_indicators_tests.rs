//! Render real Vault rows with an action recorder, never a connection backend.
use super::*;
use crate::chrome::protocol_visuals::CompanionDesktops;
use crate::runtime::vault_runtime::domain_host_to_ui;
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::{GroupConfig, Host};
use std::time::Duration;

struct Harness {
    mode: VaultViewMode,
    focus: FocusHandle,
    viewport: HostViewport,
    actions: Vec<VaultAction>,
}
impl Render for Harness {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = crate::theme::AppearanceStore::new(ResolvedThemeMode::Light).tokens();
        let sources:Vec<Host>=serde_json::from_value(serde_json::json!([
            {"id":"a","label":"Sample","hostname":"sample.invalid","notes":"  **Demo**\n\n- note  ",
             "rdpConfig":{"enabled":true},"vncConfig":{"enabled":true}},
            {"id":"b","label":"Desktop","hostname":"other.invalid","protocol":"rdp","notes":"  ","rdpConfig":{"enabled":true}}
        ])).unwrap();
        let hosts = sources.iter().map(domain_host_to_ui).collect::<Vec<_>>();
        let meta = sources
            .iter()
            .enumerate()
            .map(|(index, s)| {
                (
                    s.id.clone(),
                    HostCardMeta {
                        has_notes: true,
                        original_index: index,
                        companions: CompanionDesktops::from_host(s),
                        ..Default::default()
                    },
                )
            })
            .collect();
        let groups = [HostGroup {
            path: "Lab".into(),
            name: "Lab".into(),
            hosts: vec![],
            default_expanded: true,
        }];
        let config = [GroupConfig {
            path: "Lab".into(),
            notes: Some("Group description".into()),
            ..Default::default()
        }];
        let empty = HashSet::new();
        let content = render_vault_host_collection(
            window.window_handle().window_id(),
            &tokens,
            &groups,
            &["Lab".into()],
            &sources,
            &config,
            &empty,
            &hosts,
            &meta,
            None,
            &self.viewport,
            &self.focus,
            None,
            false,
            false,
            self.mode,
            VaultSortMode::Manual,
            "",
            &empty,
            None,
            &empty,
            false,
            &empty,
            0,
            2,
            |s: &mut Self, action, _, _| s.actions.push(action),
            window,
            cx,
        );
        div().size_full().flex().flex_col().children(content)
    }
}

fn fixture(mode: VaultViewMode) -> (TestAppContext, Entity<Harness>, VisualTestContext) {
    let app = TestAppContext::build(
        TestDispatcher::from_scheduler(std::sync::Arc::new(test_scheduler::TestScheduler::new(
            test_scheduler::TestSchedulerConfig::with_seed(0),
        ))),
        None,
    );
    let (handle, entity) = app.update(|cx| {
        gpui_kit::init(cx);
        crate::ui_bridge::UiInputRegistry::init(cx);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(900.), px(680.)),
                ))),
                ..Default::default()
            },
            cx,
            |_, cx| {
                cx.new(|cx| Harness {
                    mode,
                    focus: cx.focus_handle(),
                    viewport: Default::default(),
                    actions: vec![],
                })
            },
        )
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    draw(&mut ui);
    (app, entity, ui)
}
fn draw(ui: &mut VisualTestContext) {
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}
fn click(ui: &mut VisualTestContext, id: &'static str) {
    let p = ui
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"))
        .center();
    ui.simulate_click(p, Modifiers::default());
    draw(ui);
}

#[::core::prelude::v1::test]
fn companion_links_in_grid_and_list_dispatch_only_the_chosen_protocol() {
    for mode in [VaultViewMode::Grid, VaultViewMode::List] {
        let (_app, h, mut ui) = fixture(mode);
        assert!(ui.debug_bounds("host-b-companion-rdp").is_none());
        click(&mut ui, "host-a-companion-rdp");
        click(&mut ui, "host-a-companion-vnc");
        click(&mut ui, "host-b-primary-rdp");
        ui.read(|cx| {
            assert!(matches!(h.read(cx).actions.as_slice(),[
            VaultAction::ConnectDesktop(a,HostProtocol::Rdp),
            VaultAction::ConnectDesktop(b,HostProtocol::Vnc),
            VaultAction::ClickItem(VaultListItem::Host(c)),
        ] if a=="a"&&b=="a"&&c=="b"))
        });
    }
}

#[::core::prelude::v1::test]
fn host_and_group_notes_are_hoverable_without_triggering_the_parent() {
    for mode in [
        VaultViewMode::Grid,
        VaultViewMode::List,
        VaultViewMode::Tree,
    ] {
        let (_app, h, mut ui) = fixture(mode);
        assert!(ui.debug_bounds("vault-host-notes-b").is_none());
        click(&mut ui, "vault-group-notes-Lab");
        click(&mut ui, "vault-host-notes-a");
        ui.read(|cx| assert!(h.read(cx).actions.is_empty()));
        let position = ui.debug_bounds("vault-host-notes-a").unwrap().center();
        ui.simulate_event(MouseMoveEvent {
            position,
            ..Default::default()
        });
        draw(&mut ui);
        ui.cx
            .background_executor
            .advance_clock(Duration::from_millis(220));
        draw(&mut ui);
        draw(&mut ui);
        let bounds = ui
            .debug_bounds("vault-notes-preview")
            .unwrap_or_else(|| panic!("missing notes preview in {mode:?}"));
        assert_eq!(bounds.size.width, px(320.));
        assert!(bounds.size.height <= px(268.));
    }
}

fn advance(ui: &mut VisualTestContext, ms: u64) {
    ui.cx
        .background_executor
        .advance_clock(Duration::from_millis(ms));
    draw(ui);
    draw(ui);
}

fn move_to(ui: &mut VisualTestContext, position: Point<Pixels>) {
    ui.simulate_event(MouseMoveEvent {
        position,
        ..Default::default()
    });
    draw(ui);
}

#[::core::prelude::v1::test]
fn note_indicators_match_javascript_blank_checks() {
    let tokens = crate::theme::AppearanceStore::new(ResolvedThemeMode::Light).tokens();
    for group in [true, false] {
        for empty in [None, Some(""), Some(" \n\u{feff}\u{3000}")] {
            assert!(indicators::note(&tokens, "id", empty, group).is_none());
        }
        assert!(indicators::note(&tokens, "id", Some("\u{85}"), group).is_some());
    }
}

#[::core::prelude::v1::test]
fn note_card_has_exact_hover_grace_and_does_not_leak_parent_actions() {
    let (_app, h, mut ui) = fixture(VaultViewMode::List);
    let button = ui.debug_bounds("vault-host-notes-a").unwrap();
    assert_eq!(button.size, size(px(16.), px(16.)));
    let outside = point(px(4.), px(660.));
    move_to(&mut ui, button.center());
    advance(&mut ui, 179);
    assert!(ui.debug_bounds("vault-notes-preview").is_none());
    advance(&mut ui, 1);
    let card = ui.debug_bounds("vault-notes-preview").expect("180ms open");
    assert_eq!(card.left(), button.left());
    assert!(
        card.bottom() == button.top() - px(4.) || card.top() == button.bottom() + px(4.),
        "{card:?} / {button:?}"
    );
    move_to(&mut ui, outside);
    advance(&mut ui, 79);
    assert!(ui.debug_bounds("vault-notes-preview").is_some());
    move_to(&mut ui, card.center());
    advance(&mut ui, 300);
    click(&mut ui, "vault-notes-preview");
    ui.read(|cx| assert!(h.read(cx).actions.is_empty()));
    move_to(&mut ui, outside);
    advance(&mut ui, 79);
    assert!(ui.debug_bounds("vault-notes-preview").is_some());
    advance(&mut ui, 1);
    assert!(ui.debug_bounds("vault-notes-preview").is_none());
    let group = ui.debug_bounds("vault-group-notes-Lab").unwrap();
    move_to(&mut ui, group.center());
    advance(&mut ui, 180);
    assert!(ui.debug_bounds("vault-notes-preview").is_some());
    ui.simulate_keystrokes("escape");
    draw(&mut ui);
    assert!(ui.debug_bounds("vault-notes-preview").is_none());
}

#[::core::prelude::v1::test]
fn note_card_keyboard_focus_is_independent_of_row_activation() {
    let (_app, h, mut ui) = fixture(VaultViewMode::Grid);
    ui.update(|w, _| w.activate_window());
    draw(&mut ui);
    ui.simulate_keystrokes("tab");
    for _ in 0..16 {
        advance(&mut ui, 200);
        if ui.debug_bounds("vault-notes-preview").is_some() {
            ui.simulate_keystrokes("enter space");
            draw(&mut ui);
            ui.read(|cx| assert!(h.read(cx).actions.is_empty()));
            ui.simulate_keystrokes("escape");
            draw(&mut ui);
            assert!(ui.debug_bounds("vault-notes-preview").is_none());
            return;
        }
        ui.update(|w, cx| w.focus_next(cx));
        draw(&mut ui);
    }
    panic!("no tab stop for host or group notes");
}
