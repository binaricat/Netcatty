//! A single empty index is provisioned by native-search.mjs. Exercise V1's
//! actual document controls, including deleting the selected id in JSON mode.
use super::*;

const ID_INPUT: &str = "Optional Document / Point / Row Key ID";
const DOC: &str = r#"{"title":"before","vector":[0.5,0.5,0.5,0.5]}"#;
const UPDATE: &str = r#"{"title":"已编辑","vector":[0.5,0.5,0.5,0.5]}"#;

pub(super) fn run(page: &mut Live<'_>, engine: &str, port: u64, config: &Value) {
    let (title, button, default_port) = match engine {
        "solr" => ("Apache Solr", "plugin-button-Apache Solr", "8983"),
        "chromadb" => ("ChromaDB", "plugin-button-ChromaDB", "8000"),
        "dynamodb" => ("Amazon DynamoDB", "plugin-button-Amazon DynamoDB", "443"),
        "hbase" => (
            "Apache HBase (REST)",
            "plugin-button-Apache HBase (REST)",
            "8080",
        ),
        "milvus" => ("Milvus", "plugin-button-Milvus", "19530"),
        "elasticsearch" => ("Elasticsearch", "plugin-button-Elasticsearch", "9200"),
        "easysearch" => ("Easysearch", "plugin-button-Easysearch", "9200"),
        "couchdb" => ("Apache CouchDB", "plugin-button-Apache CouchDB", "5984"),
        "meilisearch" => ("Meilisearch", "plugin-button-Meilisearch", "7700"),
        "qdrant" => ("Qdrant", "plugin-button-Qdrant", "6333"),
        "weaviate" => ("Weaviate", "plugin-button-Weaviate", "8080"),
        _ => panic!("unsupported search engine"),
    };
    let (index, id) = if engine == "weaviate" {
        ("GpuiSample", "abceebd8-af8c-413d-b37b-c035898a61ec")
    } else {
        ("gpui_sample", "1")
    };
    assert_eq!(config["host"], "127.0.0.1");
    page.wait("engine picker", |all| {
        all.iter()
            .any(|n| n.props["placeholder"] == "Search engines...")
    });
    page.change(
        "Input",
        |n| n.props["placeholder"] == "Search engines...",
        title,
    );
    click(page.ui, button);
    page.wait("local search settings", |all| {
        all.iter().any(|n| n.props["value"] == "127.0.0.1")
            && all.iter().any(|n| n.props["value"] == default_port)
    });
    page.change(
        "Input",
        |n| n.props["value"] == default_port,
        &port.to_string(),
    );
    // V1 defaults to the remote endpoint's TLS mode on port 443. This
    // fixture is an in-memory DynamoDB Local instance bound to loopback.
    if engine == "dynamodb" {
        assert_eq!(config["tlsMode"], "disable");
        page.change("Select", |n| n.props["value"] == "require", "disable");
    }
    if engine == "couchdb" {
        assert_eq!(config["username"], "probe");
        page.change("Input", |n| n.props["placeholder"] == "netcatty", "probe");
        page.change(
            "Input",
            |n| n.props["type"] == "password",
            config["password"].as_str().unwrap(),
        );
    }
    click(page.ui, "plugin-button-Save & Connect");
    page.text(index);
    page.text("No documents found.");
    page.text("0 / 0 docs");

    upsert(page, id, DOC, "before");
    upsert(page, id, UPDATE, "已编辑");
    click(page.ui, "plugin-button-JSON");
    page.wait("matching document", |all| {
        all.iter().any(|n| n.text.starts_with(&format!("id: {id}")))
            && all.iter().any(|n| n.text.contains("已编辑"))
    });
    click(page.ui, "plugin-button-Delete");
    page.text(&format!("Deleted document {id}"));
    search(page, "No documents found.", "0 / 0 docs");
}

fn upsert(page: &mut Live<'_>, id: &str, doc: &str, expected: &str) {
    click(page.ui, "plugin-button-Insert");
    page.wait("document editor", |all| {
        all.iter().any(|n| n.props["placeholder"] == ID_INPUT)
    });
    page.change("Input", |n| n.props["placeholder"] == ID_INPUT, id);
    page.change("Textarea", |n| n.props["retainedKeys"].is_array(), doc);
    click(page.ui, "plugin-button-Save");
    page.wait("save completed", |all| {
        !all.iter().any(|n| n.props["placeholder"] == ID_INPUT)
            && all.iter().any(|n| n.text == format!("Saved document {id}"))
    });
    search(page, expected, "1 / 1 docs");
    page.text(id);
}

// Some engines acknowledge a job before its result is searchable. Only run
// read-only searches again. Each mutation must be issued exactly once.
fn search(page: &mut Live<'_>, expected: &str, count: &str) {
    for _ in 0..12 {
        let start = std::time::Instant::now();
        let found = std::cell::Cell::new(false);
        page.wait("search result", |all| {
            let ready = all.iter().any(|n| {
                n.kind == "Button" && n.props["title"] == "Search" && n.props["disabled"] != true
            });
            found.set(
                ready
                    && all.iter().any(|n| n.text == count)
                    && all.iter().any(|n| n.text == expected),
            );
            found.get() || (ready && start.elapsed().as_millis() > 250)
        });
        if found.get() {
            return;
        }
        click(page.ui, "plugin-button-Search");
    }
    panic!("document not visible: {expected}");
}
