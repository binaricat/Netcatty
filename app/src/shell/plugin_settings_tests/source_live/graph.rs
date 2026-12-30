use super::*;

pub(super) fn select(page: &mut Live<'_>, name: &str) {
    page.ui.update(|_, cx| {
        let tree = views::semantic_state(page.view, cx).unwrap();
        let all = nodes(&tree);
        let node = all
            .iter()
            .find(|n| {
                n.events.iter().any(|e| e == "click")
                    && n.props["title"].as_str().is_some_and(|t| t.contains(name))
            })
            .expect("select graph node");
        views::send_semantic(
            page.view,
            &views::mount(page.view, cx),
            json!({"type":"click","nodeId":node.id.as_ref()}),
            cx,
        )
        .unwrap();
    });
    // The controls may already be present for a different node. Wait
    // for the inspector to acknowledge this particular selection.
    let prefix = format!("{name} (:Demo #");
    page.wait("selected node inspector", |all| {
        all.iter().any(|n| n.text.starts_with(&prefix))
    });
    page.text("Edit Props");
}

fn selected_id(page: &mut Live<'_>, name: &str) -> String {
    page.ui.read(|cx| {
        let tree = views::semantic_state(page.view, cx).unwrap();
        let all = nodes(&tree);
        let prefix = format!("{name} (:Demo #");
        let id = all
            .iter()
            .find_map(|n| n.text.strip_prefix(&prefix)?.strip_suffix(')'))
            .expect("selected Demo id");
        assert!(all.iter().any(|n| n.text == format!(":Demo #{id}")));
        id.to_owned()
    })
}

fn expand_and_filter(page: &mut Live<'_>, start: &str, end: &str) {
    // Begin with one node. The other endpoint can only appear if the
    // inspector actually issues the follow-up query against the fixture.
    page.cypher("MATCH (n:Demo {name:'Origin'}) RETURN n", "1 nodes");
    page.text("0 rels");
    select(page, "Origin");
    assert_eq!(selected_id(page, "Origin"), start);
    click(page.ui, "plugin-button-Expand Neighbors");
    page.text("2 nodes");
    page.text("1 rels");
    page.text("东方");
    page.text("PATH");

    let filter = |n: &Node| n.props["placeholder"] == "Filter nodes by label or property...";
    page.change("Input", filter, "东方");
    // Only inspect selectable canvas nodes. The inspector, history and
    // schema sidebar can retain both the original name and the edge type.
    let has_node = |all: &[&Node], name: &str| {
        all.iter().any(|n| {
            n.events.iter().any(|e| e == "click")
                && n.props["title"].as_str().is_some_and(|t| t.contains(name))
        })
    };
    page.wait("only the renamed graph node is visible", |all| {
        has_node(all, "东方") && !has_node(all, "Origin")
    });
    select(page, "东方");
    assert_eq!(selected_id(page, "东方"), end);
    page.change("Input", filter, "");
    page.wait("both graph nodes restored", |all| {
        has_node(all, "Origin") && has_node(all, "东方")
    });
    page.text("PATH");
    eprintln!("graph: live expansion, Unicode filter, selection and edge restoration verified");
}

// These controls automatically re-run the current editor after a mutation.
// Keep a read-only projection in it, and verify writes with fresh queries.
pub(super) fn visual_edits(page: &mut Live<'_>) {
    page.cypher("CREATE (n:Demo {name:'Origin'}) RETURN n", "1 nodes");
    click(page.ui, "plugin-button-Graph");
    page.text("Origin");
    page.change(
        "Textarea",
        |n| n.props["retainedKeys"].is_array(),
        "MATCH (n:Demo) OPTIONAL MATCH (n)-[r:PATH]->(m:Demo) RETURN n,r,m",
    );
    click(page.ui, "plugin-button-Node / Rel");
    page.text("CREATE Node");
    page.change("Input", |n| n.props["value"] == "Person", "Demo");
    page.change(
        "Textarea",
        |n| {
            n.props["value"]
                .as_str()
                .is_some_and(|v| v.contains("Alice"))
        },
        r#"{"name":"East"}"#,
    );
    click(page.ui, "plugin-button-CREATE Node");
    page.text("2 nodes");
    page.text("East");
    select(page, "East");
    let end = selected_id(page, "East");
    click(page.ui, "plugin-button-Edit Props");
    page.text("Save Properties");
    page.change(
        "Textarea",
        |n| {
            n.props["value"]
                .as_str()
                .is_some_and(|v| v.contains("East"))
        },
        r#"{"name":"东方"}"#,
    );
    // The inspector is capped at 160 px. Scroll over the header outside
    // the nested JSON editor before clicking the action below it.
    let save = "plugin-button-Save Properties";
    let old = page.ui.debug_bounds(save).unwrap().center();
    let position = page
        .ui
        .debug_bounds("plugin-button-Close")
        .unwrap()
        .center();
    eprintln!("inspector header {position:?}, save {old:?}");
    page.ui.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.), px(-240.))),
        ..Default::default()
    });
    wait_for(page.ui, |ui| {
        ui.debug_bounds(save)
            .is_some_and(|rect| rect.center().y < old.y)
    });
    click(page.ui, save);
    page.text("东方");
    select(page, "Origin");
    let start = selected_id(page, "Origin");
    assert_ne!(start, end);
    click(page.ui, "plugin-button-Node / Rel");
    page.text("Create Relationship");
    click(page.ui, "plugin-button-Create Relationship");
    page.text("CREATE Rel");
    let prefilled = page.ui.read(|cx| {
        let tree = views::semantic_state(page.view, cx).unwrap();
        nodes(&tree)
            .into_iter()
            .find(|n| n.kind == "Input" && n.props["placeholder"] == "Start Node ID")
            .unwrap()
            .props["value"]
            .as_str()
            .unwrap()
            .to_string()
    });
    assert_eq!(prefilled, start, "selected ID must prefill start node");
    page.change("Input", |n| n.props["value"] == "KNOWS", "PATH");
    page.change("Input", |n| n.props["placeholder"] == "End Node ID", &end);
    click(page.ui, "plugin-button-CREATE Rel");
    page.text("1 rels");
    expand_and_filter(page, &start, &end);
    page.cypher(
        "MATCH (n:Demo {name:'Origin'})-[r:PATH {since:2026}]->(m:Demo {name:'东方'}) RETURN n,r,m",
        "1 rows",
    );
    page.text("2 nodes");
    page.text("1 rels");
    select(page, "Origin");
    page.text(&format!("{start} -[:PATH]-> {end}"));
    click(page.ui, "plugin-button-x");
    page.text("0 rels");
    page.cypher(
        "MATCH (n:Demo) WHERE NOT (n)-[:PATH]-() RETURN n",
        "2 nodes",
    );
    click(page.ui, "plugin-button-Graph");
    page.text("东方");
    select(page, "东方");
    click(page.ui, "plugin-button-Delete");
    page.text("Confirm DETACH DELETE");
    click(page.ui, "plugin-button-Confirm DETACH DELETE");
    page.text("1 nodes");
    page.text("Origin");
    page.cypher(
        "MATCH (n:Demo) WITH collect(n.name) AS names WHERE names=['Origin'] RETURN names",
        "0 nodes",
    );
    page.text("1 rows");
    page.cypher("MATCH (n:Demo) DETACH DELETE n", "0 rows");
    page.cypher("RETURN '表格复制' AS title", "1 rows");
    page.text("表格复制");
    super::super::source_rows::click_first_cell(page.ui, page.view, "表格复制");
    page.ui.simulate_keystrokes("cmd-c");
    // Inspect only the generated test value. Decline the final prompt so
    // even a platform-backed test window never changes the user clipboard.
    for step in 0..2 {
        wait_for(page.ui, |ui| ui.debug_bounds("plugin-cancel").is_some());
        let permission = page.ui.read(|cx| {
            page.shell
                .read(cx)
                .plugin_prompts
                .front()
                .unwrap()
                .fixture_copy_asks_permission("表格复制")
        });
        if !permission {
            click(page.ui, "plugin-cancel");
            wait_for(page.ui, |ui| {
                ui.read(|cx| page.shell.read(cx).plugin_prompts.is_empty())
            });
            return;
        }
        assert_eq!(step, 0);
        click(page.ui, "plugin-approve");
    }
    panic!("copy confirmation did not appear");
}
