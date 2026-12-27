// Inspect the real permission request. Never approve a network operation.
use super::*;

pub(super) fn run(page: &mut Live<'_>, engine: &str, mode: &str) {
    assert!(matches!(mode, "original" | "repaired"));
    let original = mode == "original";
    let (title, hostname, path) = match engine {
        "cloudflare-d1" => (
            "Cloudflare D1",
            "api.cloudflare.com",
            "/client/v4/accounts/demo-account/d1/database/demo-db/query",
        ),
        "bigquery" => (
            "Google BigQuery",
            "bigquery.googleapis.com",
            "/bigquery/v2/projects/demo-account/datasets?maxResults=1",
        ),
        "snowflake" => (
            "Snowflake",
            "demo-account.snowflakecomputing.com",
            "/api/v2/statements",
        ),
        "databricks" => (
            "Databricks SQL",
            "workspace.invalid",
            "/api/2.0/sql/statements",
        ),
        "salesforce" => (
            "Salesforce SOQL",
            "org.invalid",
            "/services/data/v61.0/sobjects",
        ),
        _ => panic!("unknown cloud probe"),
    };
    choose_engine(page, title);
    page.wait("cloud form", |all| {
        all.iter().any(|n| n.props["value"] == "443")
    });
    let field = |page: &mut Live<'_>, placeholder: &str, value: &str| {
        page.change("Input", |n| n.props["placeholder"] == placeholder, value);
    };
    if matches!(engine, "salesforce" | "databricks") {
        field(
            page,
            if original {
                "127.0.0.1"
            } else {
                "service-hostname"
            },
            hostname,
        );
    } else if !original || engine != "snowflake" {
        field(page, "account-or-project-id", "demo-account");
    }
    if matches!(engine, "databricks" | "snowflake") {
        field(page, "warehouse-id", "warehouse");
    }
    if engine == "cloudflare-d1" {
        field(page, "postgres", "demo-db");
    }
    if !original && matches!(engine, "bigquery" | "snowflake" | "databricks") {
        field(page, "schema-or-dataset", "demo_schema");
    }
    field(
        page,
        "Optional bearer token or API key",
        "fake-cloud-review-token",
    );
    let target = if original && !matches!(engine, "databricks" | "salesforce") {
        "127.0.0.1"
    } else {
        hostname
    };
    click(page.ui, "plugin-button-Test Connection");
    let mut declined = 0;
    for _ in 0..3 {
        let prompt = std::cell::Cell::new(false);
        wait_for(page.ui, |ui| {
            ui.read(|cx| {
                if let Some(p) = page.shell.read(cx).plugin_prompts.front() {
                    assert!(
                        p.reviews_cloud_probe(target, path, original && declined == 1),
                        "unexpected request for {engine}"
                    );
                    prompt.set(true);
                    return true;
                }
                views::semantic_state(page.view, cx)
                    .is_some_and(|tree| nodes(&tree).iter().any(|n| n.text == "Connection failed"))
            })
        });
        if !prompt.get() {
            break;
        }
        declined += 1;
        click(page.ui, "plugin-cancel");
    }
    assert_eq!(declined, if original { 2 } else { 1 });
    assert!(page
        .ui
        .read(|cx| page.shell.read(cx).plugin_prompts.is_empty()));
    eprintln!("{title}: declined {declined} requests for {target}:443, no approvals");
}
