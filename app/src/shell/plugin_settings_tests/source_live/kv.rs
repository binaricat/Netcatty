//! Original V1 key/value workbench, restricted to disposable local fixtures.
use super::*;

fn scan_done(all: &[&Node]) -> bool {
    all.iter()
        .any(|n| n.kind == "Button" && n.props["title"] == "Scan" && n.props["disabled"] != true)
}
fn read(page: &mut Live<'_>, button: &'static str, value: &str) {
    click(page.ui, button);
    page.wait("selected key value", |all| {
        all.iter()
            .any(|n| n.kind == "Textarea" && n.props["value"] == value)
    });
}

pub(super) fn run(page: &mut Live<'_>, engine: &str, port: u64, config: &Value) {
    assert_eq!(config["host"], "127.0.0.1");
    assert_eq!(config["password"], "");
    let (label, button, default_port) = match engine {
        "nacos" => ("Nacos", "plugin-button-Nacos", "8848"),
        "etcd" => ("etcd", "plugin-button-etcd", "2379"),
        "etcd-v2" => (
            "etcd 2.x (v2 API)",
            "plugin-button-etcd 2.x (v2 API)",
            "2379",
        ),
        "zookeeper" => ("Apache ZooKeeper", "plugin-button-Apache ZooKeeper", "2181"),
        "consul" => ("Consul", "plugin-button-Consul", "8500"),
        _ => panic!("unsupported KV fixture"),
    };
    let (key, item) = if matches!(engine, "zookeeper" | "etcd-v2") {
        ("/gpui_sample", "plugin-button-/gpui_sample")
    } else {
        ("gpui_sample", "plugin-button-gpui_sample")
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
    click(page.ui, button);
    page.wait("local KV settings", |all| {
        all.iter().any(|n| n.props["value"] == "127.0.0.1")
            && all.iter().any(|n| n.props["value"] == default_port)
    });
    page.change(
        "Input",
        |n| n.props["value"] == default_port,
        &port.to_string(),
    );
    click(page.ui, "plugin-button-Save & Connect");
    page.wait("first scan", scan_done);
    if let Some(id) = config["consulSession"].as_str() {
        assert_eq!(engine, "consul");
        if config["communityKv"] != true {
            return consul_admin(page, id);
        }
    }
    let verify = |page: &mut Live<'_>, phase: &str| {
        if config["communityKv"] == true {
            let dir =
                std::path::PathBuf::from(std::env::var_os("NETCATTY_CONSUL_SIGNALS").unwrap());
            std::fs::write(dir.join(phase), []).unwrap();
            page.wait("independent Consul KV observation", |_| {
                dir.join(format!("{phase}-verified")).is_file()
            });
        }
    };
    let initial = page.ui.read(|cx| {
        let tree = views::semantic_state(page.view, cx).unwrap();
        let all = nodes(&tree);
        for n in all.iter().filter(|n| !n.text.is_empty()) {
            eprintln!("scan: {}", n.text.chars().take(160).collect::<String>());
        }
        assert!(!all.iter().any(|n| n.text == key));
        all.iter()
            .find_map(|n| n.text.strip_suffix(" keys")?.parse::<usize>().ok())
            .unwrap()
    });
    click(page.ui, "plugin-button-New Key");
    page.wait("new key form", |all| {
        all.iter()
            .any(|n| n.props["placeholder"] == "/config/service/key")
    });
    page.change(
        "Input",
        |n| n.props["placeholder"] == "/config/service/key",
        key,
    );
    page.change("Input", |n| n.props["placeholder"] == "Value", "before");
    click(page.ui, "plugin-button-Save");
    page.text(&format!("Created {key}"));
    page.text(&format!("{} keys", initial + 1));
    page.text(key);
    read(page, item, "before");
    verify(page, "created");

    page.change("Textarea", |n| n.props["value"] == "before", "已编辑");
    click(page.ui, "plugin-button-Save");
    page.text(&format!("Saved {key}"));
    page.wait("updated scan", scan_done);
    // Make a local change without saving. Re-select the key and require a
    // fresh value in the editor instead of trusting its old contents.
    page.change("Textarea", |n| n.props["value"] == "已编辑", "unsaved");
    read(page, item, "已编辑");
    verify(page, "edited");

    click(page.ui, "plugin-button-Delete");
    page.text(&format!("Deleted {key}"));
    page.text(&format!("{initial} keys"));
    page.wait("key gone and editor closed", |all| {
        scan_done(all) && !all.iter().any(|n| n.text == key || n.kind == "Textarea")
    });
    if let Some(id) = config["consulSession"].as_str() {
        verify(page, "deleted");
        click(page.ui, "plugin-button-Services");
        page.text("Services (1)");
        page.text("consul");
        page.text("registered");
        consul_admin(page, id);
    }
}

// Community Edition rejects the original plugin's default namespace for
// KV operations. Probe the independent health and session APIs separately.
fn consul_admin(page: &mut Live<'_>, id: &str) {
    click(page.ui, "plugin-button-Health");
    page.text("gpui-health");
    page.text("gpui-fixture");
    page.text("warning");
    page.text("检查中");
    let signals = std::path::PathBuf::from(std::env::var_os("NETCATTY_CONSUL_SIGNALS").unwrap());
    std::fs::write(signals.join("warning-visible"), []).unwrap();
    page.wait("independent check update", |_| {
        signals.join("critical-ready").is_file()
    });
    click(page.ui, "plugin-button-Refresh");
    page.wait("updated check replaces stale status and output", |all| {
        all.iter().any(|n| n.text == "critical")
            && all.iter().any(|n| n.text == "服务不可用")
            && !all
                .iter()
                .any(|n| matches!(n.text.as_str(), "warning" | "检查中"))
    });
    click(page.ui, "plugin-button-Writable");
    page.text("Read-Only");
    click(page.ui, "plugin-button-Sessions");
    page.wait("read-only fixture session", |all| {
        all.iter().any(|n| n.text == id)
            && all.iter().any(|n| n.text == "gpui-disposable")
            && !all.iter().any(|n| n.text == "Destroy")
    });
    click(page.ui, "plugin-button-Read-Only Mode");
    page.text("Writable");
    page.wait("only the disposable session can be destroyed", |all| {
        all.iter().any(|n| n.text == "Consul Sessions (1)")
            && all.iter().any(|n| n.text == id)
            && all.iter().filter(|n| n.text == "Destroy").count() == 1
    });
    click(page.ui, "plugin-button-Destroy");
    page.text(&format!("Destroyed session {id}"));
    page.wait("session removed", |all| {
        all.iter().any(|n| n.text == "Consul Sessions (0)")
            && !all.iter().any(|n| n.text == id || n.text == "Destroy")
    });
}
