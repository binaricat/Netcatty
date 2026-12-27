use super::*;
use netcatty_domain::plugin_semantic::SemanticView;
use std::prelude::v1::test;
use std::time::Instant;

#[test]
fn color_transitions_keep_the_intrinsic_control_label_width() {
    let timing = json!({"color": 120});
    for layout in [Value::Null, json!({}), json!({"easeMs": timing})] {
        assert!(layout::intrinsic_control_label(&json!({"noWrap": true, "layout": layout})));
    }
    assert!(!layout::intrinsic_control_label(&json!({"layout":{"easeMs": timing}})));
    for edge in ["pl", "minWidth", "maxWidth", "width", "flex", "left"] {
        let layout = json!({"easeMs": timing, (edge): 0});
        assert!(!layout::intrinsic_control_label(&json!({"noWrap": true, "layout": layout})), "{edge}");
    }
}

#[test]
fn semantic_tokens_preserve_dark_and_light_contrast_and_hairlines() {
    let dark = UiTokens::dark_midnight();
    let light = UiTokens::light_snow();

    assert!(layout::hairline(&dark).a < 0.7);
    assert!(layout::hairline(&light).a < 0.8);
    assert!(layout::hairline_strong(&dark).a > layout::hairline(&dark).a);
    assert!(layout::subtle_surface(&dark).a < 0.5);
    assert!(layout::subtle_surface(&light).a < 0.5);

    // Semantic text tones adapt for dark vs light readability
    assert_ne!(layout::tone_fg("success", &dark), layout::tone_fg("success", &light));
    assert_ne!(layout::tone_fg("warning", &dark), layout::tone_fg("warning", &light));
    assert_ne!(layout::tone_fg("danger", &dark), layout::tone_fg("danger", &light));
}

#[test]
fn semantic_view_accepts_polished_monitor_primitives_and_additive_props() {
    let mut view = SemanticView::new("monitor-polish-fixture".into());
    let batch = json!({
        "kind": "host-ui.v2.update",
        "instanceId": "monitor-polish-fixture",
        "sequence": 1,
        "acknowledgedEvent": 0,
        "ops": [
            {
                "op": "insert",
                "parentId": "~",
                "index": 0,
                "node": {
                    "id": "root-stack",
                    "kind": "Stack",
                    "props": {
                        "direction": "col",
                        "layout": { "width": "100%", "height": "100%", "flex": 1, "surface": "subtle" }
                    },
                    "children": [
                        {
                            "id": "kpi-val",
                            "kind": "Text",
                            "props": { "variant": "mono", "size": "xl", "weight": "semibold", "tone": "success" },
                            "children": [{ "id": "kpi-txt", "kind": "text", "text": "12" }]
                        },
                        {
                            "id": "dot",
                            "kind": "Box",
                            "props": { "surface": "success", "radius": "full", "layout": { "width": 7, "height": 7 } }
                        },
                        {
                            "id": "nav-btn",
                            "kind": "Button",
                            "props": { "variant": "ghost", "size": "sm", "active": true },
                            "events": ["click"],
                            "children": [{ "id": "nav-txt", "kind": "text", "text": "Default Fleet" }]
                        },
                        {
                            "id": "search-in",
                            "kind": "Input",
                            "props": { "type": "search", "size": "sm", "value": "", "placeholder": "Filter hosts" },
                            "events": ["change"]
                        },
                        {
                            "id": "range-sel",
                            "kind": "Select",
                            "props": {
                                "size": "sm",
                                "value": "15",
                                "options": [{ "value": "15", "label": "15m" }]
                            },
                            "events": ["change"]
                        },
                        {
                            "id": "view-tabs",
                            "kind": "Tabs",
                            "props": {
                                "variant": "pill",
                                "value": "charts",
                                "items": [
                                    { "id": "charts", "label": "Grid" },
                                    { "id": "list", "label": "Table" }
                                ]
                            },
                            "events": ["change"]
                        }
                    ]
                }
            }
        ]
    });
    let bytes = serde_json::to_vec(&batch).unwrap();
    view.apply(&bytes, Instant::now(), 0)
        .expect("all polished Monitor v2 props must validate");
    assert_eq!(view.roots().len(), 1);
    assert!(view.node("kpi-val").is_some());
    assert!(view.node("nav-btn").is_some());
    assert!(view.node("view-tabs").is_some());
}

#[test]
fn contribution_icon_maps_gauge_and_light_primary_fg_uses_white() {
    use crate::chrome::plugins::resolve_plugin_contribution_icon;
    use gpui_kit::assets::IconName;

    assert_eq!(resolve_plugin_contribution_icon(Some("gauge")), IconName::Gauge);
    assert_eq!(resolve_plugin_contribution_icon(Some("GAUGE")), IconName::Gauge);

    let light = UiTokens::light_snow();
    let primary_fg = components::primary_on_bg(&light);
    assert!(
        primary_fg.l > 0.95,
        "saturated light primary accent should use white text (got l={})",
        primary_fg.l
    );
}

#[test]
fn sharp_radius_inheritance_honors_none_and_explicit_overrides() {
    let none_layout = json!({ "layout": { "radius": "none" } });
    let none_top = json!({ "radius": "none" });
    let full_dot = json!({ "radius": "full" });
    let explicit_md = json!({ "layout": { "radius": "md" } });
    let unset = json!({});

    assert_eq!(layout::resolve_radius(&none_layout), Some(0.0));
    assert_eq!(layout::resolve_radius(&none_top), Some(0.0));
    assert!(layout::is_explicit_zero_radius(&none_layout));
    assert!(layout::is_explicit_zero_radius(&none_top));
    assert!(!layout::is_explicit_zero_radius(&unset));

    // Inside a sharp IDE workbench (`sharp = true`), unset controls become 0px sharp
    assert_eq!(layout::effective_radius(&unset, true, 6.0), 0.0);
    assert_eq!(layout::effective_radius(&none_layout, false, 6.0), 0.0);
    // Explicit `full` (status dots) and `md` still override sharp inheritance
    assert_eq!(layout::effective_radius(&full_dot, true, 6.0), 9999.0);
    assert_eq!(layout::effective_radius(&explicit_md, true, 4.0), 6.0);
    // Outside sharp mode (Monitor 0.3.0), default rounded radii remain intact
    assert_eq!(layout::effective_radius(&unset, false, 6.0), 6.0);
}

#[test]
fn redraw_requests_coalesce_until_frame_delivery_and_do_not_retain_a_surface() {
    use gpui_kit::test::TestWindowExt;
    struct Probe(Rc<Geometry>);
    impl Render for Probe {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            for _ in 0..100 {
                self.0.request_frame(window);
            }
            div()
        }
    }

    let mut app = TestAppContext::single();
    let geometry = Rc::new(Geometry::default());
    let weak = Rc::downgrade(&geometry);
    let (view, ui) = app.add_window_view(|_, _| Probe(geometry));
    for _ in 0..3 {
        ui.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            assert_eq!(window.simulate_next_frame(cx), 1);
        });
    }
    ui.update(|window, cx| window.render_frame(cx));
    view.update(ui, |probe, _| probe.0 = Rc::default());
    assert!(weak.upgrade().is_none());
    ui.update(|window, cx| window.simulate_next_frame(cx));
}
