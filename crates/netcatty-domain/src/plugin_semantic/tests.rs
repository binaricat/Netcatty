use super::*;
use serde_json::json;

fn batch(seq: u64, ops: Value) -> Vec<u8> {
    serde_json::to_vec(
        &json!({"kind":"host-ui.v2.update","instanceId":"test","sequence":seq,"ops":ops}),
    )
    .unwrap()
}

fn insert(node: Value) -> Value {
    json!({"op":"insert","parentId":"~","index":0,"node":node})
}

fn sample() -> Value {
    json!({"kind":"Stack","id":"row","props":{"direction":"row","layout":{"width":"100%"}},"children":[
      {"id":"button","kind":"Button","props":{"title":"Open"},"events":["click"]},
      {"id":"text","kind":"text","text":"Hello"}]})
}

#[test]
fn rejected_batch_keeps_original_tree_and_sequence() {
    let now = Instant::now();
    let mut view = SemanticView::new("test".into());
    view.apply(&batch(1, json!([insert(sample())])), now, 0)
        .unwrap();
    let text = json!({"op":"setText","nodeId":"text","text":"中文"});
    for invalid in [
        insert(sample()),
        json!({"op":"replaceProps","nodeId":"button","props":{"layout":{"width":"100.1%"}}}),
        json!({"op":"replaceProps","nodeId":"button","props":{"style":"color:red"}}),
        json!({"op":"replaceProps","nodeId":"button","props":{},"events":["input"]}),
        json!({"op":"replaceProps","nodeId":"button","props":{},"events":["click","click"]}),
        json!({"op":"remove","parentId":"row","index":2}),
        json!({"op":"setText","nodeId":"button","text":"!"}),
        json!({"op":"remove","parentId":"row","index":0,"css":"x"}),
    ] {
        assert!(
            view.apply(&batch(2, json!([text, invalid])), now, 0)
                .is_err()
        );
        assert_eq!(view.node("text").unwrap().text, "Hello");
    }
    let next = json!({"op":"replaceProps","nodeId":"button","props":{"disabled":true}});
    view.apply(&batch(2, json!([text, next])), now, 0).unwrap();
    assert_eq!(view.node("text").unwrap().text, "中文");
    assert_eq!(view.node("button").unwrap().props["disabled"], true);
    view.apply(
        &batch(3, json!([{"op":"remove","parentId":"~","index":0}])),
        now,
        0,
    )
    .unwrap();
    assert!(view.roots().is_empty() && view.node("text").is_none());
    assert_eq!(view.tree.bytes, 0);
}

#[test]
fn field_length_limits_only_constrain_edits() {
    for kind in ["Input", "Textarea"] {
        for (limit, accepted) in [
            (json!(0), true),
            (json!(120), true),
            (json!(1000), true),
            (json!(131072), true),
            (json!(131073), false),
            (json!(-1), false),
            (json!(0.5), false),
            (json!("1"), false),
        ] {
            let node = json!({"id":"x","kind":kind,"props":{"value":"existing","maxLength":limit}});
            let mut view = SemanticView::new("test".into());
            let update = batch(1, json!([insert(node)]));
            assert_eq!(
                view.apply(&update, Instant::now(), 0).is_ok(),
                accepted,
                "{kind}: {limit}"
            );
        }
    }
}

#[test]
fn input_type_sizes_obey_the_same_bounds_as_text() {
    for kind in ["Input", "Textarea"] {
        for (key, max) in [("fontSize", 256), ("lineHeight", 1024)] {
            for (value, accepted) in [
                (json!(0), false),
                (json!("12px"), false),
                (json!(1), true),
                (json!(12.5), true),
                (json!(max), true),
                (json!(max + 1), false),
            ] {
                let node = json!({"id":"x","kind":kind,"props":{"value":"abc",(key):value}});
                let mut view = SemanticView::new("test".into());
                let update = batch(1, json!([insert(node)]));
                assert_eq!(
                    view.apply(&update, Instant::now(), 0).is_ok(),
                    accepted,
                    "{kind}: {key} {value}"
                );
            }
        }
    }
}

#[test]
fn only_checkbox_accepts_a_bounded_accent_color() {
    for kind in ["Checkbox", "Switch"] {
        for (color, valid) in [
            (json!(0), true),
            (json!(u32::MAX), true),
            (json!(-1), false),
            (json!(4294967296u64), false),
            (json!(0.5), false),
            (json!("#fff"), false),
        ] {
            let node = json!({"id":"x","kind":kind,"props":{"checked":true,"accentRgba":color}});
            let mut view = SemanticView::new("test".into());
            let update = batch(1, json!([insert(node)]));
            assert_eq!(
                view.apply(&update, Instant::now(), 0).is_ok(),
                kind == "Checkbox" && valid,
                "{kind}: {color}"
            );
        }
    }
}

#[test]
fn placeholder_color_is_a_single_unsigned_rgba_value() {
    for kind in ["Input", "Textarea"] {
        for (color, accepted) in [
            (json!(0), true),
            (json!(u32::MAX), true),
            (json!(-1), false),
            (json!(4294967296u64), false),
            (json!(0.5), false),
            (json!("#fff"), false),
        ] {
            let node = json!({"id":"x","kind":kind,"props":{"value":"","placeholderRgba":color}});
            let mut view = SemanticView::new("test".into());
            let update = batch(1, json!([insert(node)]));
            assert_eq!(
                view.apply(&update, Instant::now(), 0).is_ok(),
                accepted,
                "{kind}: {color}"
            );
        }
    }
}

#[test]
fn never_accept_css_foreign_assets_or_unknown_kinds() {
    let mut view = SemanticView::new("test".into());
    let now = Instant::now();
    for node in [
        json!({"id":"x","kind":"Box","props":{"layout":{"easeMs":{"width":1001}}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"easeMs":{"color":0}}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"easeMs":{"opacity":1.5}}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"easeMs":{"all":120}}}}),
        json!({"id":"x","kind":"Stack","props":{"wrap":true,"rowGap":-1}}),
        json!({"id":"x","kind":"Stack","props":{"wrap":true,"rowGap":65537}}),
        json!({"id":"x","kind":"Grid","props":{"columns":2,"rowGap":-1}}),
        json!({"id":"x","kind":"Grid","props":{"columns":2,"rowGap":65537}}),
        json!({"id":"x","kind":"Grid","props":{"columns":2,"rowGap":"8px"}}),
        json!({"id":"x","kind":"ScrollArea","props":{"scrollbarTrackRgba":-1}}),
        json!({"id":"x","kind":"ScrollArea","props":{"scrollbarThumbRgba":4294967296u64}}),
        json!({"id":"x","kind":"ScrollArea","props":{"scrollbarThumbHoverRgba":0.4}}),
        json!({"id":"x","kind":"ScrollArea","props":{"scrollbarThumbMinLength":513}}),
        json!({"id":"x","kind":"ScrollArea","props":{"scrollbarThumbMinHeight":513}}),
        json!({"id":"x","kind":"ScrollArea","props":{"scrollbarThumbMinWidth":-1}}),
        json!({"id":"x","kind":"ScrollArea","props":{"scrollbarCornerRgba":4294967296u64}}),
        json!({"id":"x","kind":"ScrollArea","props":{"scrollbarThumbInset":13}}),
        json!({"id":"x","kind":"ScrollArea","props":{"scrollbarThumbRadius":25}}),
        json!({"id":"x","kind":"div","props":{}}),
        json!({"id":"x","kind":"text","text":"","children":[]}),
        json!({"id":"x","kind":"Text","props":{"controlFont":"Arial"}}),
        json!({"id":"x","kind":"Input","props":{"controlFont":"Arial"}}),
        json!({"id":"x","kind":"Text","props":{"breakWord":"true"}}),
        json!({"id":"x","kind":"Box","props":{"breakWord":true}}),
        json!({"id":"x","kind":"Text","props":{"textRotationDeg":-180.1}}),
        json!({"id":"x","kind":"Text","props":{"textRotationDeg":181}}),
        json!({"id":"x","kind":"Box","props":{"textRotationDeg":90}}),
        json!({"id":"x","kind":"Text","props":{"letterSpacingPx":-16.1}}),
        json!({"id":"x","kind":"Text","props":{"letterSpacingPx":64.1}}),
        json!({"id":"x","kind":"Box","props":{"letterSpacingPx":0.5}}),
        json!({"id":"x","kind":"Box","props":{"controlFont":true}}),
        json!({"id":"x","kind":"Select","props":{"options":[],"controlFont":"Arial"}}),
        json!({"id":"x","kind":"Select","props":{"options":[],"fontSize":257}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"ml":"1px"}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"mt":65537}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"pl":"auto"}}}),
        json!({"id":"x","kind":"Image","props":{"src":"asset:icons/../a.png"}}),
        json!({"id":"x","kind":"Image","props":{"src":"file:///test"}}),
        json!({"id":"x","kind":"Image","props":{"src":"asset:logo.svg","maskColor":"#fff"}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"outlines":[]}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"outlines":[{"width":2,"offset":-17,"radiusPx":3,"colorRgba":0}]}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"outlines":[{"width":2,"offset":1,"radiusPx":3,"colorRgba":0,"url":"remote"}]}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"shadow":{"x":0,"y":1,"blur":65,"spread":0,"colorRgba":0}}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"shadow":{"x":0,"y":1,"blur":2,"spread":0,"colorRgba":0,"url":"remote"}}}}),
        json!({"id":"x","kind":"Image","props":{"src":"https://example.com"}}),
        json!({"id":"x","kind":"Box","props":{},"text":null}),
        json!({"id":"x","kind":"Image","props":{"src":"asset:icons/logo.png","rotate180":1}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"spanAllColumns":-1}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"tooltip":""}}}),
        json!({"id":"x","kind":"Text","props":{"layout":{"tooltip":"a\nb"}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"tooltip":"a".repeat(513)}}}),
        json!({"id":"x","kind":"Input","props":{"layout":{"focusRequest":0}}}),
        json!({"id":"x","kind":"Input","props":{"layout":{"focusRequest":1.5}}}),
        json!({"id":"x","kind":"Input","props":{"layout":{"focusRequest":2147483648u64}}}),
        json!({"id":"x","kind":"Text","props":{"italic":1}}),
        json!({"id":"x","kind":"Text","props":{"tabularNumbers":"yes"}}),
        json!({"id":"x","kind":"Text","props":{"strikethrough":{}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"layer":0.5}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"layer":2147483648i64}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"layer":-2147483649i64}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"occlude":"true"}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"dialog":[]}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"modal":"true"}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"monospace":1}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"opacity":-1}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"borderWidthPx":-1}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"borderWidthPx":32.1}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"borderWidthPx":"2px"}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"shiftX":-10.1}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"polygon":{"points":[0,0,0,1,1,0,1],"colorRgba":0}}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"polygon":{"points":[0,0,0,1,65537,0],"colorRgba":0}}}}),
        json!({"id":"x","kind":"Box","props":{"layout":{"polygon":{"points":[0,0,0,1,1,0],"colorRgba":0,"url":"remote"}}}}),
    ] {
        assert!(
            view.apply(&batch(1, json!([insert(node)])), now, 0)
                .is_err()
        );
    }
    let mut update: Value = serde_json::from_slice(&batch(1, json!([]))).unwrap();
    update["css"] = json!("*{}");
    assert_eq!(
        view.apply(&serde_json::to_vec(&update).unwrap(), now, 0),
        Err(InvalidUpdate::Payload)
    );
    let image = json!({"id":"a","kind":"Image","props":{
        "src":"asset:icons/logo.png","maskColor":"white","rotate180":true,
        "layout":{"alignSelf":"center","layer":-1,"occlude":true,"monospace":true,"dialog":true,"modal":true,"dashed":true,"shiftX":-0.5,"shiftY":0.25,
        "outlines":[{"width":2,"offset":-1,"radiusPx":3,"colorRgba":4294967295u32},{"width":1,"offset":1.5,"radiusPx":4,"colorRgba":0}],
        "polygon":{"points":[0,0,2.5,1,-3,4],"colorRgba":4294967295u32},"shadow":{"x":0,"y":12,"blur":32,"spread":0,"colorRgba":61}}
    }});
    let label = json!({"id":"b","kind":"Text","props":{
        "controlFont":true,"tabularNumbers":true,"strikethrough":true,"italic":true,
        "layout":{"border":"bottom","borderWidthPx":2.5,"spanAllColumns":true,"tooltip":"文".repeat(512)}
    }});
    let select = json!({"id":"c","kind":"Select","props":{
        "options":[],"controlFont":true,"fontSize":12.5,
        "layout":{"ml":"auto","mt":"auto","mb":-3,"mr":4,"focusRequest":2147483647}
    }});
    let input = json!({"id":"d","kind":"Input","props":{"controlFont":true}});
    view.apply(
        &batch(
            1,
            json!([insert(image), insert(label), insert(select), insert(input)]),
        ),
        now,
        0,
    )
    .unwrap();
}

#[test]
fn bound_depth_node_count_operation_count_and_payload_size() {
    let now = Instant::now();
    let mut view = SemanticView::new("test".into());
    let mut node = json!({"id":"leaf","kind":"text","text":"end"});
    for i in 1..MAX_DEPTH {
        node = json!({"id":format!("b{i}"),"kind":"Box","props":{},"children":[node]});
    }
    let deep = json!({"id":"top","kind":"Box","props":{},"children":[node]});
    assert_eq!(
        view.apply(&batch(1, json!([insert(deep)])), now, 0),
        Err(InvalidUpdate::Limit)
    );
    view.apply(&batch(1, json!([insert(node)])), now, 0)
        .unwrap();
    let mut nodes = Vec::new();
    for i in 0..MAX_NODES {
        nodes.push(json!({"id":format!("n{i}"),"kind":"text","text":"x"}));
    }
    let wide = json!({"id":"root","kind":"Box","props":{},"children":nodes});
    assert_eq!(
        view.apply(&batch(2, json!([insert(wide)])), now, 0),
        Err(InvalidUpdate::Limit)
    );
    let ops = vec![json!({"op":"remove","parentId":"~","index":0}); 4097];
    assert_eq!(
        view.apply(&batch(2, Value::Array(ops)), now, 0),
        Err(InvalidUpdate::Limit)
    );
    assert_eq!(
        view.apply(&vec![0; MAX_BYTES + 1], now, 0),
        Err(InvalidUpdate::Limit)
    );
}

#[test]
fn event_ack_cannot_jump_forward_or_back_and_update_rate_slides() {
    let mut view = SemanticView::new("test".into());
    let now = Instant::now();
    let bytes=br#"{"kind":"host-ui.v2.update","instanceId":"test","sequence":1,"acknowledgedEvent":2,"ops":[]}"#;
    assert_eq!(view.apply(bytes, now, 1), Err(InvalidUpdate::Sequence));
    view.apply(bytes, now, 2).unwrap();
    assert_eq!(view.acknowledged(), 2);
    assert_eq!(
        view.apply(&batch(2, json!([])), now, 2),
        Err(InvalidUpdate::Sequence)
    );
    let mut view = SemanticView::new("test".into());
    for seq in 1..=120 {
        view.apply(&batch(seq, json!([])), now, 0).unwrap();
    }
    assert_eq!(
        view.apply(&batch(121, json!([])), now, 0),
        Err(InvalidUpdate::Rate)
    );
    view.apply(&batch(121, json!([])), now + Duration::from_secs(1), 0)
        .unwrap();
}

#[test]
fn shared_table_cell_limit_is_atomic() {
    let now = Instant::now();
    let mut view = SemanticView::new("test".into());
    let table = |id: &str, n: usize| {
        json!({"id":id,"kind":"Table","props":{
        "columns":[{"key":"a","label":"A"},{"key":"b","label":"B"}],"rows":vec![json!({});n]}})
    };
    view.apply(&batch(1, json!([insert(table("first", 2048))])), now, 0)
        .unwrap();
    assert_eq!(
        view.apply(&batch(2, json!([insert(table("second", 1))])), now, 0),
        Err(InvalidUpdate::Limit)
    );
    assert!(view.node("second").is_none());
    view.apply(
        &batch(
            2,
            json!([{"op":"remove","parentId":"~","index":0},insert(table("second",2048))]),
        ),
        now,
        0,
    )
    .unwrap();
}

#[test]
fn measured_elements_have_a_per_surface_budget() {
    let mut view = SemanticView::new("test".into());
    let now = Instant::now();
    let ops = (0..257).map(|n| insert(json!({"kind":"Box", "props":{}, "id":format!("b{n}"), "events":["measure","wheel"]}))).collect::<Vec<_>>();
    assert_eq!(
        view.apply(&batch(1, json!(ops)), now, 0),
        Err(InvalidUpdate::Limit)
    );
    view.apply(&batch(1, json!(&ops[..256])), now, 0).unwrap();
    view.apply(
        &batch(
            2,
            json!([{"op":"replaceProps","nodeId":"b0","props":{},"events":[]},ops[256]]),
        ),
        now,
        0,
    )
    .unwrap();
}

#[test]
fn drawing_limits_apply_to_the_whole_retained_view() {
    let mut view = SemanticView::new("test".into());
    let now = Instant::now();
    let surface = |id: &str, drawing: Value| {
        insert(json!({"id":id,"kind":"Stack","props":{"layout":{"drawing":drawing}}}))
    };
    for (kind, coords) in [
        ("fill", json!([0, 0, 1, 1])),
        ("stroke", json!([0, 0])),
        ("dots", json!([1, 2, 3])),
        ("stroke", json!([0, 0, 65537, 1])),
    ] {
        let op = surface("bad", json!([{"kind":kind,"points":coords,"colorRgba":0}]));
        assert_eq!(
            view.apply(&batch(1, json!([op])), now, 0),
            Err(InvalidUpdate::Attributes)
        );
    }
    let dots = json!({"kind":"dots","points":vec![0;4096],"colorRgba":0xffffffffu32,"size":0.25});
    let op = surface("bad", json!(vec![dots.clone(); 5]));
    assert_eq!(
        view.apply(&batch(1, json!([op])), now, 0),
        Err(InvalidUpdate::Limit)
    );
    for i in 1..=4 {
        let op = surface(&format!("d{i}"), json!(vec![dots.clone(); 4]));
        view.apply(&batch(i, json!([op])), now, 0).unwrap();
    }
    let op = surface("extra", json!([dots]));
    assert_eq!(
        view.apply(&batch(5, json!([op])), now, 0),
        Err(InvalidUpdate::Limit)
    );
    assert!(view.node("extra").is_none());
    let remove = json!({"op":"remove","parentId":"~","index":0});
    view.apply(&batch(5, json!([remove, op])), now, 0).unwrap();
}

#[test]
fn rotated_text_is_bounded_across_frames_and_reclaimed_on_remove() {
    let mut view = SemanticView::new("test".into());
    let now = Instant::now();
    let label = |i: usize, text: String| {
        insert(json!({
            "id":format!("l{i}"),"kind":"Text","props":{"textRotationDeg":-35,"noWrap":true},
            "children":[{"id":format!("t{i}"),"kind":"text","text":text}]
        }))
    };
    assert_eq!(
        view.apply(&batch(1, json!([label(0, "a".repeat(129))])), now, 0),
        Err(InvalidUpdate::Limit)
    );
    let ops: Vec<_> = (0..32).map(|i| label(i, "文".repeat(128))).collect();
    view.apply(&batch(1, json!(ops)), now, 0).unwrap();
    let extra = label(33, "x".into());
    assert_eq!(
        view.apply(&batch(2, json!([extra])), now, 0),
        Err(InvalidUpdate::Limit)
    );
    assert!(view.node("l33").is_none());
    let remove = json!({"op":"remove","parentId":"~","index":0});
    view.apply(&batch(2, json!([remove, extra])), now, 0)
        .unwrap();
}

#[test]
fn gradient_and_dash_styles_are_bounded_across_retained_drawings() {
    let mut view = SemanticView::new("test".into());
    let now = Instant::now();
    let apply_surface = |view: &mut SemanticView, seq, commands: Value| {
        let op = insert(json!({
            "id":format!("lines{seq}"), "kind":"Stack",
            "props":{"layout":{"drawing":commands}}
        }));
        view.apply(&batch(seq, json!([op])), now, 0)
    };
    let gradient = json!({"kind":"fill","points":[0,0,1,0,1,5],"colorRgba":255,"endColorRgba":0});
    let line = json!({"kind":"stroke","points":[0,0,4096,0],"colorRgba":255,"dash":[1,1]});
    for (mut item, key, value) in [
        (line.clone(), "endColorRgba", json!(127)),
        (gradient.clone(), "dash", json!([1, 1])),
        (gradient.clone(), "endColorRgba", json!(-1)),
        (line.clone(), "dash", json!([0, 2])),
        (line.clone(), "dash", json!([1])),
        (line.clone(), "points", json!([0, 0, 4, 0, 4, 4])),
    ] {
        item[key] = value;
        assert_eq!(
            apply_surface(&mut view, 1, json!([item])),
            Err(InvalidUpdate::Attributes)
        );
    }
    let mut diagonal = line.clone();
    diagonal["points"] = json!([0, 0, 4096, 1]);
    assert_eq!(
        apply_surface(&mut view, 1, json!([diagonal])),
        Err(InvalidUpdate::Limit)
    );
    apply_surface(&mut view, 1, json!([gradient, line])).unwrap();
    apply_surface(&mut view, 2, json!(vec![line.clone(); 7])).unwrap();
    assert_eq!(
        apply_surface(&mut view, 3, json!([line])),
        Err(InvalidUpdate::Limit)
    );
    apply_surface(&mut view, 3, json!([gradient])).unwrap();
}

#[test]
fn unchanged_frames_share_the_index_and_old_revisions_release_after_edits() {
    let now = Instant::now();
    let mut worker = Arc::new(SemanticView::new("test".into()));
    let cells: Vec<_> = (0..3000)
        .map(|i| json!({"kind":"text","id":format!("t{i}"),"text":"old"}))
        .collect();
    let row = json!({"kind":"Stack","id":"row","props":{},"children":cells});
    Arc::make_mut(&mut worker)
        .apply(&batch(1, json!([insert(row)])), now, 0)
        .unwrap();
    let original = worker.clone();
    let edits = json!([{"op":"setText","nodeId":"t0","text":"new"}]);
    let old_text = Arc::downgrade(&original.tree.nodes["t0"]);
    for seq in 2..=101 {
        let displayed = worker.clone();
        let previous = Arc::downgrade(&displayed);
        Arc::make_mut(&mut worker)
            .apply(&batch(seq, json!([])), now, 0)
            .unwrap();
        assert_eq!(
            Arc::strong_count(&worker.tree.nodes["t0"]),
            1,
            "duplicated the index"
        );
        drop(displayed);
        if seq > 2 {
            assert!(previous.upgrade().is_none());
        }
    }
    Arc::make_mut(&mut worker)
        .apply(&batch(102, edits), now, 0)
        .unwrap();
    assert_eq!(original.node("t0").unwrap().text, "old");
    assert_eq!(worker.node("t0").unwrap().text, "new");
    assert!(Arc::ptr_eq(
        &original.tree.nodes["t1"],
        &worker.tree.nodes["t1"]
    ));
    drop(original);
    assert!(old_text.upgrade().is_none());
}

#[test]
fn rejects_removed_v2_advanced_widget_kinds_fail_closed() {
    let now = Instant::now();
    for (kind, props) in [
        ("CodeEditor", json!({"value": "SELECT 1;"})),
        ("DataGrid", json!({"columns": [{"key": "id", "label": "ID"}], "rows": []})),
        ("SplitPane", json!({"direction": "horizontal", "sizes": [240, 480]})),
        ("ErCanvas", json!({"tables": [], "relations": []})),
        ("MetricChart", json!({"series": []})),
        ("BiChart", json!({"chartType": "bar", "data": []})),
    ] {
        let mut view = SemanticView::new("test".into());
        let node = json!({"id": "legacy", "kind": kind, "props": props});
        assert_eq!(
            view.apply(&batch(1, json!([insert(node)])), now, 0),
            Err(InvalidUpdate::Attributes),
            "removed V2 advanced kind {kind} must be rejected fail-closed"
        );
        assert!(view.roots().is_empty());
    }
}
