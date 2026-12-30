use super::*;
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use std::{prelude::v1::test, time::Instant};

fn tree(layout: Value, selected: bool) -> Result<SemanticView, String> {
    let mut tree = SemanticView::new("gallery".into());
    let update = json!({"kind":"host-ui.v2.update","instanceId":"gallery","sequence":1,
    "ops":[{"op":"insert","parentId":"~","index":0,"node":{
        "id":"items","kind":"Stack","props":{"direction":"col","layout":layout},"children":[
            {"id":"filter","kind":"Button","props":{"variant":"plain","title":"Filter","ariaHasPopup":"menu","layout":{
                "width":98,"height":24,"ariaLabel":"筛选","ariaPressed":"mixed","ariaExpanded":false}}},
            {"id":"tab","kind":"Button","props":{"variant":"plain","title":"Photos","layout":{
                "width":98,"height":24,"role":"tab","ariaSelected":selected}}},
            {"id":"hint","kind":"Text","props":{"layout":{"role":"alert","ariaLabel":"Out of space"}}},
            {"id":"list","kind":"Select","props":{"layout":{"ariaLabel":"Paper size"},"value":"A4",
                "options":[{"label":"A4","value":"A4"}]}}
        ]
    }}]});
    tree.apply(&serde_json::to_vec(&update).unwrap(), Instant::now(), 0)
        .map_err(|e| format!("{e:?}"))?;
    Ok(tree)
}

#[test]
fn contract_only_accepts_bounded_accessibility_metadata() {
    for bad in [
        json!({"ariaHasPopup":"menu"}),
        json!({"role":"window"}),
        json!({"role":"menu item"}),
        json!({"ariaLabel":"\u{0}"}),
        json!({"ariaLabel":"🍵".repeat(513)}),
        json!({"ariaLabel":""}),
        json!({"ariaPressed":"false"}),
        json!({"ariaSelected":"mixed"}),
        json!({"ariaExpanded":1}),
        json!({"ariaLabel":{"text":"unknown"}}),
    ] {
        assert!(tree(bad.clone(), false).is_err(), "{bad}");
    }
    let valid = json!({"role":"listbox","ariaLabel":"🍵".repeat(512),"ariaSelected":false,
        "ariaPressed":true,"ariaExpanded":false});
    assert!(tree(valid, true).is_ok());
}

#[test]
fn roles_and_states_reach_accesskit_without_actions() {
    for name in [
        "alert",
        "alertdialog",
        "application",
        "button",
        "dialog",
        "group",
        "heading",
        "listbox",
        "menu",
        "menuitem",
        "navigation",
        "option",
        "region",
        "status",
        "tab",
        "tablist",
    ] {
        assert!(tree(json!({"role":name}), false).is_ok());
        let el = describe(
            div().id("sample"),
            &json!({"role":name,"ariaExpanded":true,
            "ariaSelected":false,"ariaPressed":false,"ariaLabel":"下一步"}),
            Role::Group,
        );
        assert_eq!(el.a11y_role(), role(name));
        let mut node = accesskit::Node::new(el.a11y_role().unwrap());
        el.write_a11y_info(&mut node);
        assert_eq!(node.label(), Some("下一步"));
        assert_eq!(node.is_selected(), Some(false));
        assert_eq!(node.is_expanded(), Some(true));
        assert_eq!(node.toggled(), Some(Toggled::False));
        assert!(!node.supports_action(AccessibleAction::Focus));
        assert!(!node.supports_action(AccessibleAction::Click));
    }
}

struct Gallery(Option<SemanticView>);
impl Render for Gallery {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().when_some(self.0.as_ref(), |d, tree| {
            d.child(render("gallery", tree, &UiTokens::light_snow(), w, cx))
        })
    }
}

#[test]
fn native_names_and_states_survive_render_refresh_and_disappear_on_removal() {
    let mut app = TestAppContext::single();
    app.update(gpui_kit::init);
    let (view, ui) = app.add_window_view(|_, _| Gallery(None));
    for state in [Some(false), Some(true), None] {
        ui.update(|w, cx| {
            view.update(cx, |this, cx| {
                this.0 = state
                    .map(|v| tree(json!({"role":"tablist","ariaLabel":"Formats"}), v).unwrap());
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
        ui.update(|w, _| {
            if state.is_none() {
                assert!(w.try_find_by_label("筛选").is_none());
                assert!(w.find_all_by_role(Role::Tab).is_empty());
                return;
            }
            let filter = w.find_by_label("筛选");
            assert_eq!(filter.indeterminate(), Some(true));
            assert_eq!(filter.expanded(), Some(false));
            assert_eq!(filter.bounds().size.width, px(98.));
            assert_eq!(w.find_by_label("Formats").role(), Some(Role::TabList));
            assert_eq!(w.find_by_label("Photos").role(), Some(Role::Tab));
            assert_eq!(w.find_by_label("Photos").selected(), state);
            assert_eq!(w.find_by_label("Out of space").role(), Some(Role::Alert));
            let paper = w.find_by_label("Paper size");
            assert_eq!(paper.role(), Some(Role::ComboBox));
            assert_eq!(paper.value(), Some("A4"));
        });
    }
}

#[test]
fn popup_metadata_keeps_the_button_id_role_name_and_independent_expansion() {
    use accesskit::HasPopup;
    for (token, kind) in [
        ("menu", HasPopup::Menu),
        ("listbox", HasPopup::Listbox),
        ("tree", HasPopup::Tree),
        ("grid", HasPopup::Grid),
        ("dialog", HasPopup::Dialog),
    ] {
        for open in [false, true] {
            let inner = describe(
                div().id("options"),
                &json!({"ariaLabel":"Options","ariaExpanded":open}),
                Role::Button,
            );
            let el = AccessibleElement {
                inner,
                level: None,
                popup: popup_type(&json!({"ariaHasPopup":token})),
            };
            assert_eq!(Element::id(&el), Some("options".into()));
            assert_eq!(el.a11y_role(), Some(Role::Button));
            let mut node = accesskit::Node::new(Role::Button);
            el.write_a11y_info(&mut node);
            assert_eq!(node.has_popup(), Some(kind));
            assert_eq!(node.is_expanded(), Some(open));
            assert_eq!(node.label(), Some("Options"));
            assert!(!node.supports_action(AccessibleAction::Click));
            assert!(!node.supports_action(AccessibleAction::Focus));
        }
    }
    for bad in [
        json!(null),
        json!("window"),
        json!("true"),
        json!(true),
        json!(1),
    ] {
        assert!(popup_type(&json!({"ariaHasPopup":bad})).is_none());
    }
}

struct Options {
    focus: FocusHandle,
    clicks: Rc<Cell<u32>>,
}

impl Render for Options {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let clicks = self.clicks.clone();
        let target = describe(
            div()
                .id("edit")
                .track_focus(&self.focus)
                .w(px(120.))
                .h(px(32.)),
            &json!({"ariaLabel":"Edit photo","ariaExpanded":clicks.get()%2 == 1}),
            Role::Button,
        )
        .on_click(move |_, w, _| {
            clicks.set(clicks.get() + 1);
            w.refresh();
        });
        div()
            .size_full()
            .child(button(target, &json!({"ariaHasPopup":"dialog"})))
    }
}

#[test]
fn popup_button_keeps_click_focus_and_hit_region_through_rerenders() {
    let mut app = TestAppContext::single();
    app.update(gpui_kit::init);
    let (view, ui) = app.add_window_view(|_, cx| Options {
        focus: cx.focus_handle(),
        clicks: Rc::new(Cell::new(0)),
    });
    for count in 0..=2 {
        ui.update(|w, cx| w.render_frame(cx));
        ui.run_until_parked();
        ui.update(|w, cx| {
            let options = view.read(cx);
            let trigger = w.find_by_label("Edit photo");
            assert_eq!(trigger.bounds().size, size(px(120.), px(32.)));
            assert_eq!(trigger.expanded(), Some(count % 2 == 1));
            assert_eq!(options.clicks.get(), count);
            if count > 0 {
                assert!(options.focus.is_focused(w));
            }
        });
        if count < 2 {
            let pos = point(px(12.), px(12.));
            ui.simulate_mouse_move(pos, None, Modifiers::default());
            ui.simulate_click(pos, Modifiers::default());
            ui.run_until_parked();
        }
    }
}

#[test]
fn polite_status_keeps_identity_and_does_not_create_actions() {
    for message in ["Connected", "已连接", "Updated"] {
        let inner = describe(
            div().id("notice"),
            &json!({"role":"status","ariaLabel":message}),
            Role::Group,
        );
        let el = AccessibleElement {
            inner,
            popup: None,
            level: None,
        };
        assert_eq!(Element::id(&el), Some("notice".into()));
        assert_eq!(el.a11y_role(), Some(Role::Status));
        let mut node = accesskit::Node::new(Role::Status);
        el.write_a11y_info(&mut node);
        assert_eq!(node.live(), Some(accesskit::Live::Polite));
        assert!(node.is_live_atomic());
        assert_eq!(node.label(), Some(message));
        assert_eq!(node.has_popup(), None);
        assert!(!node.supports_action(AccessibleAction::Focus));
        assert!(!node.supports_action(AccessibleAction::Click));
    }
}

#[test]
fn replacing_status_does_not_leave_previous_announcements_in_window() {
    let mut app = TestAppContext::single();
    app.update(gpui_kit::init);
    let (view, ui) = app.add_window_view(|_, _| Gallery(None));
    let mut previous: Option<String> = None;
    for n in 0..=100 {
        let next = (n < 100).then(|| format!("已连接 {n}"));
        ui.update(|w, cx| {
            view.update(cx, |this, cx| {
                this.0 = next
                    .as_ref()
                    .map(|text| tree(json!({"role":"status","ariaLabel":text}), false).unwrap());
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
        ui.update(|w, _| {
            if let Some(old) = &previous {
                assert!(w.try_find_by_label(old.as_str()).is_none());
            }
            assert_eq!(
                w.find_all_by_role(Role::Status).len(),
                usize::from(next.is_some())
            );
            if let Some(text) = &next {
                assert_eq!(w.find_by_label(text.as_str()).role(), Some(Role::Status));
            }
        });
        previous = next;
    }
}

#[test]
fn headings_report_level_without_new_focus_or_actions() {
    for level in 1..=6 {
        let layout = json!({"role":"heading","headingLevel":level,"ariaLabel":"Roadmap"});
        assert!(tree(layout.clone(), false).is_ok());
        let el = AccessibleElement {
            inner: describe(div().id("caption"), &layout, Role::Group),
            popup: None,
            level: Some(heading_level(&layout)),
        };
        assert_eq!(el.a11y_role(), Some(Role::Heading));
        let mut node = accesskit::Node::new(Role::Heading);
        el.write_a11y_info(&mut node);
        assert_eq!(node.level(), Some(level - 1));
        assert_eq!(node.label(), Some("Roadmap"));
        assert!(!node.supports_action(AccessibleAction::Focus));
        assert!(!node.supports_action(AccessibleAction::Click));
    }
    assert_eq!(heading_level(&json!({"role":"heading"})), 1);
    for bad in [json!(0), json!(7), json!(1.5), json!("1")] {
        assert!(tree(json!({"role":"heading","headingLevel":bad}), false).is_err());
    }
}
