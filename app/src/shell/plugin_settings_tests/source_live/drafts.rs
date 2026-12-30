//! Stock SQL autosave and restoration in the disposable PostgreSQL profile.
use super::*;

const SQL: &str = "-- 未执行的草稿 🐈\nSELECT nextval('public.gpui_draft_guard')";

pub(super) fn edit(page: &mut Live<'_>) {
    page.change("Textarea", |n| n.props["retainedKeys"].is_array(), SQL);
}

pub(super) fn saved(page: &mut Live<'_>, data: &std::path::Path) {
    persisted(page, data, SQL);
}

fn persisted(page: &mut Live<'_>, data: &std::path::Path, expected: &str) {
    let secret = page.secret;
    page.wait("draft persisted under the saved connection ID", |_| {
        let raw = std::fs::read_to_string(data.join("storage.json")).unwrap();
        assert!(!raw.contains(secret), "plaintext fixture password");
        let store: Value = serde_json::from_str(&raw).unwrap();
        let connections: Vec<Value> =
            serde_json::from_str(store["netcatty.database.connections.v1"].as_str().unwrap())
                .unwrap();
        assert_eq!(connections.len(), 1);
        let id = connections[0]["id"].as_str().unwrap();
        let Some(raw) = store[format!("netcatty.database.tabs.v1.{id}")].as_str() else {
            return false;
        };
        let tabs: Vec<Value> = serde_json::from_str(raw).unwrap();
        tabs.iter().any(|tab| {
            tab["kind"] == "sql" && tab["sql"] == expected && tab.get("result").is_none()
        })
    });
}

fn connect(page: &mut Live<'_>, sql: &str, masked: bool) {
    wait_for(page.ui, |ui| {
        ui.debug_bounds("plugin-button-Edit").is_some()
    });
    click(page.ui, "plugin-button-Edit");
    let password = page.secret;
    page.wait("saved password after worker restart", |all| {
        if masked {
            assert!(!all.iter().any(|n| n.props["value"] == password));
            all.iter().any(|n| {
                n.props["type"] == "password"
                    && n.props["placeholder"] == "•••••••• (saved)"
                    && n.props["value"].as_str().unwrap_or_default().is_empty()
            })
        } else {
            all.iter().any(|n| n.props["type"] == "password" && n.props["value"] == password)
        }
    });
    click(page.ui, "plugin-button-Save & Connect");
    page.wait("exact restored SQL in a fresh worker", |all| {
        all.iter().any(|n| {
            n.kind == "Textarea" && n.props["retainedKeys"].is_array() && n.props["value"] == sql
        })
    });
    page.text("gpui_sample");
}

pub(super) fn restore(page: &mut Live<'_>, masked: bool) {
    connect(page, SQL, masked);
    let signals = std::path::PathBuf::from(std::env::var_os("NETCATTY_SEARCH_SIGNALS").unwrap());
    std::fs::write(signals.join("draft-restored"), []).unwrap();
    wait_for(page.ui, |_| signals.join("draft-checked").exists());
    click(page.ui, "plugin-button-Cmd/Ctrl + Enter");
    page.text("nextval");
    page.text("1 rows");
}

// Exercise the same host actions as Settings > Revoke all, without disabling
// the plugin. The independent server observer must confirm both disconnects.
pub(super) fn revoke_live(
    page: &mut Live<'_>,
    data: &std::path::Path,
    masked: bool,
    revoke: impl Fn(&mut VisualTestContext, bool),
) {
    let signals = std::path::PathBuf::from(std::env::var_os("NETCATTY_SEARCH_SIGNALS").unwrap());
    const SLOW: &str = "SELECT pg_sleep(90) AS gpui_revoke_probe";
    page.change("Textarea", |n| n.props["retainedKeys"].is_array(), SLOW);
    click(page.ui, "plugin-button-Cmd/Ctrl + Enter");
    page.wait("observer confirmed in-flight query", |_| {
        signals.join("revoke-active").exists()
    });
    persisted(page, data, SLOW);
    for step in ["active", "idle"] {
        let (old, tree) = page.ui.read(|cx| {
            (
                views::mount(page.view, cx),
                Arc::downgrade(&views::semantic_state(page.view, cx).unwrap()),
            )
        });
        revoke(page.ui, step == "idle");
        wait_for(page.ui, |_| {
            old.upgrade().is_none()
                && tree.upgrade().is_none()
                && signals.join(format!("closed-{step}")).exists()
        });
        if step == "active" {
            connect(page, SLOW, masked);
            assert_eq!(
                page.local_prompts, 2,
                "revoked worker must request fresh approval"
            );
            page.change(
                "Textarea",
                |n| n.props["retainedKeys"].is_array(),
                "SELECT 'fresh-after-revoke' AS marker",
            );
            click(page.ui, "plugin-button-Cmd/Ctrl + Enter");
            page.text("fresh-after-revoke");
            std::fs::write(signals.join("reconnected"), []).unwrap();
            wait_for(page.ui, |_| signals.join("revoke-idle").exists());
        }
    }
    wait_for(page.ui, |ui| {
        ui.debug_bounds("plugin-button-Edit").is_some()
    });
}
