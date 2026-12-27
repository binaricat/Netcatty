//! Disposable MongoDB 7 and 4.4. The Legacy label alone does not establish
//! the actual server or protocol version.
use super::*;

const COLLECTION: &str = "gpui_sample";
const DOCUMENT: &str = r#"{"_id":"gpui_doc","title":"before"}"#;
const EDITED: &str = r#"{"_id":"gpui_doc","title":"已编辑"}"#;

pub(super) fn run(page: &mut Live<'_>, engine: &str, port: u64, config: &Value) {
    assert_eq!(config["database"], "probe");
    assert_eq!(config["username"], "root");
    let (label, button) = match engine {
        "mongodb" => ("MongoDB", "plugin-button-MongoDB"),
        "mongodb-legacy" => ("MongoDB (Legacy)", "plugin-button-MongoDB (Legacy)"),
        _ => panic!("unsupported MongoDB fixture"),
    };
    page.wait("engine picker", |all| {
        all.iter()
            .any(|n| n.props["placeholder"] == "Search engines...")
    });
    page.change(
        "Input",
        |n| n.props["placeholder"] == "Search engines...",
        label,
    );
    wait_for(page.ui, |ui| ui.debug_bounds(button).is_some());
    click(page.ui, button);
    page.wait("local MongoDB settings", |all| {
        all.iter().any(|n| n.props["value"] == "127.0.0.1")
            && all.iter().any(|n| n.props["value"] == "27017")
    });
    page.change("Input", |n| n.props["value"] == "27017", &port.to_string());
    page.change(
        "Input",
        |n| n.props["placeholder"] == "shop_demo",
        config["database"].as_str().unwrap(),
    );
    page.change(
        "Input",
        |n| n.props["placeholder"] == "netcatty",
        config["username"].as_str().unwrap(),
    );
    page.change(
        "Input",
        |n| n.props["type"] == "password",
        config["password"].as_str().unwrap(),
    );
    click(page.ui, "plugin-button-Save & Connect");
    page.text("Collections");
    click(page.ui, "plugin-button-Create Collection");
    page.text("Collection Name");
    page.text("probe");
    page.change("Input", |n| n.props["placeholder"] == "users", COLLECTION);
    click(page.ui, "plugin-button-Create");
    page.text(COLLECTION);
    page.text("No documents matched");
    page.text("0 of 0 documents");

    click(page.ui, "plugin-button-Insert Doc");
    change_document(page, "example", DOCUMENT);
    click(page.ui, "plugin-button-Insert");
    page.text("Inserted document");
    select_document(page, "before");
    click(page.ui, "plugin-button-Edit");
    change_document(page, "before", EDITED);
    click(page.ui, "plugin-button-Save");
    page.text("Updated document");
    select_document(page, "已编辑");
    click(page.ui, "plugin-button-Delete");
    page.text("Deleted document");
    page.text("No documents matched");
    page.text("0 of 0 documents");
    analyze_schema(page);
}

fn analyze_schema(page: &mut Live<'_>) {
    for (doc, count) in [
        (r#"{"_id":"gpui_word","title":"text"}"#, "1 of 1 documents"),
        (r#"{"_id":"gpui_number","title":42}"#, "2 of 2 documents"),
    ] {
        click(page.ui, "plugin-button-Insert Doc");
        change_document(page, "gpui_", doc);
        click(page.ui, "plugin-button-Insert");
        page.text(count);
    }
    click(page.ui, "plugin-button-Schema");
    page.text("Sampled 2 of 2 docs");
    page.text("2 unique paths");
    page.text("Int32");
    page.text("String");
    page.text("title");
    page.wait("field type distribution", |all| {
        all.iter().filter(|n| n.text == "50%").count() == 2
            && all.iter().filter(|n| n.text == "100%").count() == 1
    });
    let half = page.ui.debug_bounds("plugin-fill-50%").expect("half fill");
    let full = page.ui.debug_bounds("plugin-fill-100%").expect("full fill");
    eprintln!("schema: {half:?} {full:?}");
    assert!(full.size.height > px(0.) && half.size.height > px(0.));
    assert!((full.size.width - px(80.)).abs() <= px(1.));
    assert!((half.size.width - px(40.)).abs() <= px(1.));
    click(page.ui, "plugin-button-Documents");
    page.text("2 of 2 documents");
    select_first(page);
    click(page.ui, "plugin-button-Delete");
    page.text("1 of 1 documents");
    click(page.ui, "plugin-button-Schema");
    wait_for(page.ui, |ui| {
        ui.debug_bounds("plugin-button-Analyze Schema").is_some()
    });
    click(page.ui, "plugin-button-Analyze Schema");
    page.text("Sampled 1 of 1 docs");
    page.wait("refreshed distribution", |all| {
        all.iter().filter(|n| n.text == "100%").count() == 2 && !all.iter().any(|n| n.text == "50%")
    });
    assert!(page.ui.debug_bounds("plugin-fill-50%").is_none());
    click(page.ui, "plugin-button-Documents");
    page.text("1 of 1 documents");
    select_first(page);
    click(page.ui, "plugin-button-Delete");
    page.text("0 of 0 documents");
    eprintln!("schema: 50/50 and 100 percent, refresh and cleanup verified");
}

fn change_document(page: &mut Live<'_>, previous: &str, value: &str) {
    let matches = |n: &Node| {
        n.props["value"]
            .as_str()
            .is_some_and(|s| s.contains(previous))
    };
    page.wait("document editor", |all| {
        all.iter().any(|n| n.kind == "Textarea" && matches(n))
    });
    page.change("Textarea", matches, value);
}

fn select_document(page: &mut Live<'_>, value: &str) {
    // The stock insert/replace handlers run a fresh find. Require the new
    // server value in the table, independently of transient notifications.
    page.text("1 of 1 documents");
    page.text("gpui_doc");
    page.text(value);
    select_first(page);
}

fn select_first(page: &mut Live<'_>) {
    wait_for(page.ui, |ui| ui.debug_bounds("plugin-checkbox-1").is_some());
    let row = page.ui.debug_bounds("plugin-checkbox-1").unwrap();
    page.ui.simulate_click(
        point(row.center().x + px(90.), row.center().y),
        Modifiers::default(),
    );
    page.text("Selected #1");
}
