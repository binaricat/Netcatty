//! Use disposable fixtures via scripts/plugin-baseline/db or test-plugin-react-source.sh.
mod admin_probe;
mod cancel;
mod cold_drafts;
mod cloud_review;
mod drafts;
mod graph;
mod influx;
mod kv;
mod mongo;
mod mq;
mod multi;
mod reconnect;
mod redis;
mod relational;
mod search;
mod server_monitor;
mod shared_monitor;
mod tunnel_restore;
use super::*;
use crate::chrome::plugins::remote_surface::HostDrawnPageStatus;
use crate::chrome::vault::sidebar::VaultNavSidebarPrefs;
use crate::runtime::plugin_host_views as views;
use netcatty_domain::plugin_semantic::{Node, SemanticView};
use netcatty_transport::traits::PluginHostService;
use serde_json::{json, Value};
use std::sync::Arc;

fn nodes(tree: &SemanticView) -> Vec<&Node> {
    let mut out = Vec::new();
    let mut pending: Vec<_> = tree.roots().iter().collect();
    while let Some(id) = pending.pop() {
        let n = tree.node(id).unwrap();
        pending.extend(n.children.iter());
        out.push(n);
    }
    out
}
struct Live<'a> {
    ui: &'a mut VisualTestContext,
    shell: &'a Entity<NetcattyShell>,
    view: &'a str,
    endpoint: String,
    local_prompts: usize,
    secret: &'a str,
}
impl Live<'_> {
    fn wait(&mut self, label: &str, predicate: impl Fn(&[&Node]) -> bool) {
        eprintln!("waiting for {label}");
        let mut last: Vec<String> = Vec::new();
        let mut prompts = 0;
        let start = std::time::Instant::now();
        loop {
            self.ui.run_until_parked();
            self.ui.update(|w, cx| w.render_frame(cx));
            let tree = self.ui.read(|cx| {
                if let HostDrawnPageStatus::Error(e) = views::render_state(self.view, cx) {
                    panic!("{}", e.replace(self.secret, "***"));
                }
                views::semantic_state(self.view, cx).unwrap()
            });
            let all = nodes(&tree);
            let labels: Vec<_> = all
                .iter()
                .filter(|n| !n.text.is_empty())
                .map(|n| n.text.replace(self.secret, "***"))
                .collect();
            if last != labels {
                for s in labels.iter().filter(|s| !last.contains(*s)).take(6) {
                    eprintln!("visible: {}", s.chars().take(145).collect::<String>());
                }
                last = labels;
            }
            if let Some(direct) = self.ui.read(|cx| {
                self.shell.read(cx).plugin_prompts.front().map(|p| {
                    assert!(
                        p.is_fixture_request(&self.endpoint),
                        "unexpected permission prompt"
                    );
                    p.is_direct_network_request()
                })
            }) {
                prompts += 1;
                assert!(prompts < 20);
                if direct {
                    self.local_prompts += 1;
                }
                // Only the second direct connection gets an endpoint grant.
                let button = if direct && self.local_prompts > 1 {
                    "plugin-approve-session"
                } else {
                    "plugin-approve"
                };
                click(self.ui, button);
            } else if predicate(&all) {
                return;
            }
            assert!(start.elapsed().as_secs() < 30, "timeout: {label}");
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
    }
    fn text(&mut self, s: &str) {
        self.wait(s, |nodes| nodes.iter().any(|n| n.text == s));
    }
    fn change(&mut self, kind: &str, find: impl Fn(&Node) -> bool, value: &str) {
        let field_id = self.ui.update(|_, cx| {
            let t = views::semantic_state(self.view, cx).unwrap();
            let all = nodes(&t);
            let fields: Vec<_> = all.iter().filter(|n| n.kind == kind && find(n)).collect();
            assert_eq!(fields.len(), 1, "{kind} field");
            let event = if kind == "Select" { "change" } else { "input" };
            views::send_semantic(
                self.view,
                &views::mount(self.view, cx),
                json!({"type":event,"nodeId":fields[0].id.as_ref(),"value":value}),
                cx,
            )
            .unwrap();
            fields[0].id.clone()
        });
        self.wait(kind, |all| {
            all.iter()
                .any(|n| n.id == field_id && n.kind == kind && n.props["value"] == value)
        });
    }
    fn cypher(&mut self, statement: &str, expected: &str) {
        self.change(
            "Textarea",
            |n| n.props["retainedKeys"].is_array(),
            statement,
        );
        click(self.ui, "plugin-button-Run Cypher");
        self.text(expected);
    }
}
#[::core::prelude::v1::test]
#[ignore = "requires fresh loopback container and original V1 package"]
fn original_workbench() {
    let config: Value =
        serde_json::from_str(&std::io::read_to_string(std::io::stdin()).unwrap()).unwrap();
    let engine = config["engine"].as_str().unwrap();
    assert_eq!(config["host"], "127.0.0.1");
    let port = config["port"].as_u64().unwrap();
    assert!((1024..=65535).contains(&port));
    let password = config["password"].as_str().unwrap();
    if engine == "tdengine" {
        assert!(password.len() == 22 && password.starts_with("aB9!"));
    } else {
        assert!(password.is_empty() || password.len() == 32);
    }
    let root = tempfile::tempdir().unwrap();
    let tunnel = config["tunnelProbe"] == true;
    if tunnel {
        assert_eq!(engine, "postgres");
        assert_eq!(config["database"], "probe");
        let fixture = std::path::PathBuf::from(std::env::var_os("NETCATTY_SEARCH_SIGNALS").unwrap());
        super::source_monitor::seed_loopback_ssh(root.path(), &fixture);
    }
    let (app, shell, mut ui) = window(root.path());
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    ui.simulate_resize(gpui_kit::size(px(1440.), px(1100.)));
    let (host, runtime) = ui.read(|cx| {
        let profile = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
        (
            views::controller(Some(profile), cx)
                .unwrap()
                .plugin_host_service(),
            TokioRuntime::handle(cx),
        )
    });
    let package = std::path::PathBuf::from(std::env::var_os("NETCATTY_SOURCE_PACKAGES").unwrap())
        .join("database.ncpkg");
    let entry = runtime.block_on(host.install_ncpkg(&package)).unwrap();
    assert_eq!(entry.id, "com.binaricat.netcatty-database");
    assert_eq!(entry.version, "0.3.6");
    runtime.block_on(host.set_enabled(&entry.id, true)).unwrap();
    if tunnel {
        let policy = host.permission_snapshot(&entry.id, &entry.version).unwrap();
        host.set_permission_mode(&entry.id, "vault.metadata", "allow", &policy.policy_revision).unwrap();
    }
    let cloud_review = config["cloudReview"].as_str();
    if cloud_review.is_some() {
        for permission in ["network", "network.stream"] {
            let policy = host.permission_snapshot(&entry.id, &entry.version).unwrap();
            host.set_permission_mode(&entry.id, permission, "ask", &policy.policy_revision).unwrap();
        }
    }
    let open = "plugin-button-New Connection";
    let mount_view = |ui: &mut VisualTestContext| {
        ui.update(|_, cx| views::sync_vault_pages(cx));
        wait_for(ui, |ui| {
            ui.read(|cx| {
                cx.global::<VaultNavSidebarPrefs>().plugin_pages.iter()
                    .any(|p| p.plugin_id == entry.id)
            })
        });
        let view = ui.update(|w, cx| {
            shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx));
            let prefs = cx.global_mut::<VaultNavSidebarPrefs>();
            let page = prefs.plugin_pages.iter()
                .find(|p| p.plugin_id == entry.id).unwrap().clone();
            prefs.selected_plugin_nav_id = Some(page.nav_id);
            cx.refresh_windows();
            page.plugin_view_id
        });
        wait_for(ui, |ui| ui.debug_bounds(open).is_some());
        view
    };
    let view = mount_view(&mut ui);
    let mut page = Live {
        ui: &mut ui,
        shell: &shell,
        view: &view,
        endpoint: format!("tcp://127.0.0.1:{port}"),
        local_prompts: 0,
        secret: if let Some(token) = config["influxToken"].as_str() {
            token
        } else if password.is_empty() {
            "<no password>"
        } else {
            password
        },
    };
    click(page.ui, open);
    let http = config["protocol"] == "http";
    if let Some(mode) = cloud_review {
        assert!(!tunnel && password.is_empty() && config["searchCancelProbe"].is_null());
        cloud_review::run(&mut page, engine, mode);
    } else if engine == "gaussdb" {
        assert_eq!(config["variant"], "gaussdb-mysql");
        assert!(password.is_empty() && !tunnel);
        choose_engine(&mut page, "GaussDB");
        page.wait("DWS defaults", |all| {
            all.iter().any(|n| n.kind == "Input" && n.props["value"] == "8000")
                && all.iter().any(|n| n.props["value"] == "gaussdb-dws")
        });
        page.change("Select", |n| n.props["value"] == "gaussdb-dws", "gaussdb-mysql");
        page.wait("MySQL defaults", |all| {
            ["3306", "root", "127.0.0.1"].iter().all(|v| {
                all.iter().any(|n| n.kind == "Input" && n.props["value"] == *v)
            }) && all.iter().any(|n| n.props["value"] == "gaussdb-mysql")
        });
        page.change("Input", |n| n.props["value"] == "3306", &port.to_string());
        for (button, marker) in [
            ("plugin-button-Test Connection", "variant-test-denied"),
            ("plugin-button-Save & Connect", "variant-open-denied"),
        ] {
            click(page.ui, button);
            page.wait(marker, |all| all.iter().any(|n| n.text.contains(marker)));
        }
        assert_eq!(page.local_prompts, 2);
    } else if engine == "neo4j" {
        for id in ["plugin-button-Graph & AI", "plugin-button-Neo4j"] {
            wait_for(page.ui, |ui| ui.debug_bounds(id).is_some());
            click(page.ui, id);
        }
        page.wait("local settings", |all| {
            all.iter().any(|n| n.props["value"] == "7687")
                && all.iter().any(|n| n.props["value"] == "127.0.0.1")
        });

        if http {
            page.change("Select", |n| n.props["value"] == "bolt", "http");
        }
        page.change(
            "Input",
            |n| n.props["value"] == if http { "7474" } else { "7687" },
            &port.to_string(),
        );
        page.change("Input", |n| n.props["type"] == "password", password);
        click(page.ui, "plugin-button-Save & Connect");
        page.text(if http { "neo4j (HTTP)" } else { "neo4j (BOLT)" });
        page.text("0 rows");
        page.wait("initial query finished", |all| {
            all.iter().any(|n| n.text.ends_with(" ms"))
        });
        page.cypher(
            "CREATE (n:Demo {name:'North'})-[r:LINKS]->(m:Demo {name:'South'}) RETURN n,r,m",
            "2 nodes",
        );
        page.text("1 rels");
        // The empty initial query puts the stock workbench into table mode.
        click(page.ui, "plugin-button-Graph");
        page.text("North");
        page.text("South");
        graph::select(&mut page, "North");
        page.text("LINKS");
        page.cypher(
            "MATCH (n:Demo {name:'North'})-[r:LINKS]->(m) SET n.name='West' RETURN n,r,m",
            "West",
        );
        page.cypher(
            "MATCH (n:Demo {name:'West'})-[r:LINKS]->(m:Demo {name:'South'}) RETURN n",
            "1 nodes",
        );
        page.text("West");
        page.cypher("MATCH (n:Demo) DETACH DELETE n", "0 nodes");
        page.cypher(
            "MATCH (n:Demo) WITH count(n) AS c WHERE c = 0 RETURN c",
            "1 rows",
        );
        graph::visual_edits(&mut page);
        assert!(host.byte_streams().active_count() > 0 || http);
    } else if matches!(engine, "mongodb" | "mongodb-legacy") {
        mongo::run(&mut page, engine, port, &config);
    } else if matches!(
        engine,
        "etcd" | "etcd-v2" | "zookeeper" | "consul" | "nacos"
    ) {
        kv::run(&mut page, engine, port, &config);
    } else if matches!(engine, "mqtt" | "rabbitmq" | "kafka" | "pulsar" | "mq") {
        mq::run(&mut page, engine, port, &config);
    } else if matches!(
        engine,
        "meilisearch"
            | "weaviate"
            | "couchdb"
            | "qdrant"
            | "elasticsearch"
            | "easysearch"
            | "chromadb"
            | "solr"
            | "dynamodb"
            | "milvus"
            | "hbase"
    ) {
        search::run(&mut page, engine, port, &config);
    } else if engine == "redis" {
        redis::run(&mut page, engine, port, &config);
    } else {
        sql_workbench(&mut page, engine, port, &config);
    }
    if !tunnel && (config["searchCancelProbe"] == true || config["consulSession"].is_string()) {
        assert_eq!(page.local_prompts, 2, "expected one-time and session confirmations");
        let snapshot = host.permission_snapshot(&entry.id, &entry.version).unwrap();
        let (permission, resource) = if engine == "consul" {
            ("network", format!("http://127.0.0.1:{port}"))
        } else {
            ("network.stream", page.endpoint.clone())
        };
        let grants: Vec<_> = snapshot.grants.iter().filter(|g| g.permission == permission).collect();
        assert_eq!(grants.len(), 1);
        assert_eq!(grants[0].resource, resource);
        assert_eq!(grants[0].scope, "session");
        eprintln!("{permission}: one-time then one endpoint session grant");
    }
    let unmount_view = |ui: &mut VisualTestContext| {
        let (mount, tree) = ui.read(|cx| {
            (
                views::mount(&view, cx),
                Arc::downgrade(&views::semantic_state(&view, cx).unwrap()),
            )
        });
        runtime
            .block_on(host.set_enabled(&entry.id, false))
            .unwrap();
        ui.update(|_, cx| views::sync_vault_pages(cx));
        wait_for(ui, |_| {
            mount.upgrade().is_none() && tree.upgrade().is_none()
        });
        wait_for(ui, |_| host.byte_streams().active_count() == 0);
        let snapshot = host.permission_snapshot(&entry.id, &entry.version).unwrap();
        assert!(snapshot.grants.is_empty(), "session grant survived disable");
        if config["sharedMonitor"] == true {
            shared_monitor::verify_polling(ui);
        }
    };
    let data = host.plugins_root().join("data").join(&entry.id);
    if config["searchCancelProbe"] == true {
        assert!(data.starts_with(root.path()));
        drafts::saved(&mut page, &data);
    }
    unmount_view(&mut ui);
    let mut restored_influx = false;
    let mut restart = |revoked: Option<bool>| {
        runtime.block_on(host.set_enabled(&entry.id, true)).unwrap();
        let reopened = mount_view(&mut ui);
        assert_eq!(reopened, view);
        let mut page = Live {
            ui: &mut ui,
            shell: &shell,
            view: &reopened,
            endpoint: format!("tcp://127.0.0.1:{port}"),
            local_prompts: 0,
            secret: config["influxToken"].as_str().unwrap_or(password),
        };
        match revoked {
            None if config["influxRestart"] == true => {
                influx::restore_version(&mut page, &data, restored_influx, engine == "influxdb");
                restored_influx = true;
            }
            None => {
                drafts::restore(&mut page, config["disconnectProbe"] == true);
                if config["externalTunnelRevoke"] == true {
                    assert!(tunnel && data.starts_with(root.path()));
                    assert_eq!(host.byte_streams().active_count(), 1);
                    let signals = std::path::PathBuf::from(
                        std::env::var_os("NETCATTY_SEARCH_SIGNALS").unwrap(),
                    );
                    let path = data.join("host-bindings.json");
                    std::fs::write(signals.join("active-tunnel"), path.to_str().unwrap()).unwrap();
                    wait_for(page.ui, |_| {
                        signals.join("external-closed").exists()
                            && host.byte_streams().active_count() == 0
                    });
                    assert!(page.ui.read(|cx| views::mount(&view, cx).upgrade().is_some()));
                    eprintln!("external revocation closed the stream before unmount");
                }
                if !tunnel {
                    assert_eq!(page.local_prompts, 1, "restart must ask for the endpoint again");
                    let snapshot = host.permission_snapshot(&entry.id, &entry.version).unwrap();
                    assert!(snapshot.grants.is_empty(), "one-time decision became a grant");
                    eprintln!("direct restart: fresh confirmation, no remembered grant");
                    if config["revokeLive"] == true {
                        let endpoint = page.endpoint.clone();
                        drafts::revoke_live(&mut page, &data, config["disconnectProbe"] == true, |ui, has_grant| {
                            let before = host.permission_snapshot(&entry.id, &entry.version).unwrap();
                            assert_eq!(before.grants.len(), usize::from(has_grant));
                            if has_grant {
                                assert_eq!(before.grants[0].permission, "network.stream");
                                assert_eq!(before.grants[0].resource, endpoint);
                            }
                            host.revoke_grants(&entry.id).unwrap();
                            ui.update(|_, cx| views::invalidate_plugin(&entry.id, cx));
                            wait_for(ui, |_| host.byte_streams().active_count() == 0);
                            assert!(host.permission_snapshot(&entry.id, &entry.version).unwrap().grants.is_empty());
                        });
                    }
                }
            }
            Some(revoked) => tunnel_restore::run(&mut page, &data, revoked),
        }
        unmount_view(&mut ui);
    };
    if config["influxRestart"] == true {
        assert!(matches!(engine, "influxdb" | "influxdb3"));
        assert!(config["influxToken"].as_str().is_some_and(|s| !s.is_empty()));
        assert!(data.starts_with(root.path()));
        restart(None);
        restart(None);
    } else if config["searchCancelProbe"] == true {
        restart(None);
    }
    if tunnel {
        assert!(data.starts_with(root.path()));
        if config["externalTunnelRevoke"] != true {
            restart(Some(false));
        }
        restart(Some(true));
    }
    if config["sharedMonitor"] == true {
        let mount = ui.read(|cx| {
            let monitor = cx.global::<VaultNavSidebarPrefs>().plugin_pages.iter()
                .find(|p| p.plugin_id == shared_monitor::OWNER).unwrap();
            views::mount(&monitor.plugin_view_id, cx)
        });
        runtime.block_on(host.set_enabled(shared_monitor::OWNER, false)).unwrap();
        ui.update(|_, cx| views::sync_vault_pages(cx));
        wait_for(&mut ui, |_| mount.upgrade().is_none());
        shared_monitor::verify_release(&mut ui);
    }
    ui.update(|w, _| w.remove_window());
    let weak = shell.downgrade();
    drop(ui);
    drop(shell);
    app.update(|_| {});
    app.background_executor
        .advance_clock(std::time::Duration::from_secs(1));
    app.run_until_parked();
    assert!(weak.upgrade().is_none());
    app.quit();
}

fn choose_engine(page: &mut Live<'_>, title: &str) {
    page.wait("engine picker", |all| {
        all.iter()
            .any(|n| n.props["placeholder"] == "Search engines...")
    });
    page.change(
        "Input",
        |n| n.props["placeholder"] == "Search engines...",
        title,
    );
    page.ui.update(|_, cx| {
        let tree = views::semantic_state(page.view, cx).unwrap();
        let all = nodes(&tree);
        let engine = all
            .iter()
            .find(|n| n.props["title"] == title && n.events.iter().any(|e| e == "click"))
            .expect("engine button");
        views::send_semantic(
            page.view,
            &views::mount(page.view, cx),
            json!({"type":"click","nodeId":engine.id.as_ref()}),
            cx,
        )
        .unwrap();
    });
}

fn sql_workbench(page: &mut Live<'_>, engine: &str, port: u64, config: &Value) {
    let (title, default_port) = match engine {
        "cassandra" => ("Apache Cassandra / ScyllaDB", "9042"),
        "scylladb" => ("ScyllaDB", "9042"),
        "postgres" => ("PostgreSQL", "5432"),
        "cloudberry" => ("Apache Cloudberry", "5432"),
        "opengauss" => ("openGauss", "5432"),
        "opentenbase" => ("OpenTenBase", "11000"),
        "highgo" => ("HighGo", "5866"),
        "kylin" => ("Apache Kylin", "7070"),
        "mysql" => ("MySQL", "3306"),
        "sqlserver" => ("SQL Server", "1433"),
        "polardb" => ("PolarDB", "3306"),
        "doris" => ("Apache Doris", "9030"),
        "oceanbase" => ("OceanBase", "2883"),
        "mariadb" => ("MariaDB", "3306"),
        "tidb" => ("TiDB", "4000"),
        "greatsql" => ("GreatSQL", "3306"),
        "starrocks" => ("StarRocks", "9030"),
        "cockroachdb" => ("CockroachDB", "26257"),
        "kwdb" => ("KWDB", "26257"),
        "dolt" => ("Dolt", "3306"),
        "custom_postgres" => ("Custom (PostgreSQL)", "5432"),
        "custom_mysql" => ("Custom (MySQL)", "3306"),
        "clickhouse" => ("ClickHouse", "8123"),
        "manticoresearch" => ("Manticore Search", "9306"),
        "questdb" => ("QuestDB", "8812"),
        "victoriametrics" => ("VictoriaMetrics", "8428"),
        "influxdb" => ("InfluxDB", "8086"),
        "trino" => ("Trino", "8080"),
        "prestosql" => ("PrestoSQL", "8080"),
        "databend" => ("Databend", "8000"),
        "iotdb" => ("Apache IoTDB (REST)", "18080"),
        "turso" => ("Turso", "443"),
        "tdengine" => ("TDengine", "6041"),
        "influxdb3" => ("InfluxDB 3", "8181"),
        "rqlite" => ("RQLite", "4001"),
        "cloudflare-d1" => ("Cloudflare D1", "443"),
        "bigquery" => ("Google BigQuery", "443"),
        "salesforce" => ("Salesforce SOQL", "443"),
        "databricks" => ("Databricks SQL", "443"),
        "snowflake" => ("Snowflake", "443"),
        _ => panic!("unsupported fixture"),
    };
    choose_engine(page, title);
    let cloud_fixture = matches!(engine, "cloudflare-d1" | "bigquery" | "salesforce" | "databricks" | "snowflake");
    if cloud_fixture {
        assert_eq!(config["cloudPages"], true);
        page.wait("cloud connection form", |all| {
            all.iter().any(|n| n.kind == "Input" && n.props["value"] == "443")
        });
        assert!(config["password"] == "" && config["database"] == "project");
        page.change(
            "Input",
            |n| matches!(n.props["placeholder"].as_str(), Some("api.cloudflare.com" | "bigquery.googleapis.com" | "service-hostname")),
            "127.0.0.1",
        );
        if matches!(engine, "cloudflare-d1" | "bigquery") {
            page.change("Input", |n| n.props["placeholder"] == "account-or-project-id", "project");
        }
        if matches!(engine, "databricks" | "snowflake") {
            page.change("Input", |n| n.props["placeholder"] == "warehouse-id", "warehouse");
        }
        if !matches!(engine, "cloudflare-d1" | "salesforce") {
            page.change("Input", |n| n.props["placeholder"] == "schema-or-dataset", "sales");
        }
        page.change("Input", |n| n.props["placeholder"] == "Optional bearer token or API key", "fixture-only");
        page.change("Select", |n| n.props["value"] == "require", "disable");
    }
    page.wait("loopback", |all| {
        all.iter().any(|n| n.props["value"] == "127.0.0.1")
    });
    page.change(
        "Input",
        |n| n.props["value"] == default_port,
        &port.to_string(),
    );
    if let Some(user) = config["username"].as_str().filter(|s| !s.is_empty()) {
        page.change("Input", |n| n.props["placeholder"] == "netcatty", user);
    }
    if !matches!(
        engine,
        "rqlite"
            | "victoriametrics"
            | "turso"
            | "trino"
            | "prestosql"
            | "iotdb"
            | "manticoresearch"
    ) {
        page.change(
            "Input",
            |n| n.props["placeholder"] == "postgres",
            config["database"].as_str().unwrap(),
        );
    }
    if engine == "influxdb" && config["influxToken"].is_string() {
        page.change("Input", |n| n.props["placeholder"] == "my-org", "gpui-test");
        page.change("Input", |n| n.props["placeholder"] == "Optional bearer token or API key", "invalid-fixture-token");
        click(page.ui, "plugin-button-Test Connection");
        let repaired = config["influxRepaired"] == true;
        page.wait("InfluxDB 2 invalid token test", |all| {
            all.iter().any(|n| n.text == "Connection failed" || n.text.ends_with(" ms"))
        });
        if repaired {
            page.text("Connection failed");
            page.text("InfluxDB authorization failed (HTTP 401)");
        } else {
            page.wait("original health-only success", |all| all.iter().any(|n| n.text.ends_with(" ms")));
        }
        eprintln!("InfluxDB 2 invalid token rejected: {repaired}");
    }
    if let Some(token) = config["influxToken"].as_str() {
        assert!(matches!(engine, "influxdb" | "influxdb3"));
        page.change(
            "Input",
            |n| n.props["placeholder"] == "Optional bearer token or API key",
            token,
        );
    }
    if let Some(fixed) = config["influxScoped"].as_bool() {
        assert_eq!(engine, "influxdb");
        page.change("Input", |n| n.props["placeholder"] == "postgres", "private");
        click(page.ui, "plugin-button-Test Connection");
        if fixed {
            page.text("InfluxDB bucket not found or not accessible");
        } else {
            page.wait("prior package accepted inaccessible bucket", |all| {
                all.iter().any(|n| n.text.ends_with(" ms"))
            });
        }
        eprintln!("InfluxDB 2 inaccessible bucket rejected: {fixed}");
        let initial = if config["influxUntargeted"] == true { "" } else { "probe" };
        page.change("Input", |n| n.props["placeholder"] == "postgres", initial);
        page.change("Input", |n| n.props["placeholder"] == "my-org", "absent");
        click(page.ui, "plugin-button-Test Connection");
        page.text("InfluxDB bucket lookup failed (HTTP 404)");
        page.change("Input", |n| n.props["placeholder"] == "my-org", "gpui-test");
        click(page.ui, "plugin-button-Test Connection");
        page.wait("read-only token accepted after correcting organization", |all| {
            all.iter().any(|n| n.text.ends_with(" ms"))
                && !all.iter().any(|n| n.text == "Connection failed")
        });
        eprintln!("InfluxDB 2 missing organization rejected, corrected reader accepted");
    }
    if let Some(password) = config["password"].as_str().filter(|s| !s.is_empty()) {
        page.change(
            "Input",
            |n| n.props["type"] == "password"
                && n.props["placeholder"] != "Optional bearer token or API key",
            password,
        );
    }
    if engine == "turso" {
        assert_eq!(config["tlsMode"], "disable");
        page.change("Select", |n| n.props["value"] == "require", "disable");
    }
    if matches!(engine, "postgres" | "mysql" | "mariadb" | "sqlserver") {
        page.change("Select", |n| n.props["value"] == "prefer", "disable");
    }
    if config["searchCancelProbe"] == true && config["tunnelProbe"] != true {
        click(page.ui, "plugin-button-Test Connection");
        page.wait("one-time direct connection", |all| {
            all.iter().any(|n| n.text.ends_with(" ms"))
        });
        assert_eq!(page.local_prompts, 1);
    }
    if config["tunnelProbe"] == true {
        page.text("Netcatty Vault SSH Tunnel");
        click(page.ui, "plugin-checkbox-1");
        page.text("Pick Vault SSH Host");
        click(page.ui, "plugin-button-Pick Vault SSH Host");
        wait_for(page.ui, |ui| ui.debug_bounds("snippet-target-host-test-ssh").is_some());
        click(page.ui, "snippet-target-host-test-ssh");
        click(page.ui, "plugin-approve");
        page.text("Disposable SSH");
        // Verify denial, one-time approval and explicit persistence in the
        // stock drawer. A test dial closes before the next attempt.
        for remember in [None, Some(false), Some(true)] {
            click(page.ui, "plugin-button-Test Connection");
            wait_for(page.ui, |ui| ui.debug_bounds("plugin-tunnel-remember").is_some());
            let choice = |ui: &VisualTestContext| ui.read(|cx| {
                let prompt = page.shell.read(cx).plugin_prompts.front().unwrap();
                assert!(prompt.is_fixture_request(&page.endpoint));
                prompt.fixture_tunnel_choice()
            });
            assert!(choice(page.ui));
            if remember == Some(false) {
                let rect = page.ui.debug_bounds("plugin-tunnel-remember").unwrap();
                let pos = point(rect.left() + px(8.), rect.center().y);
                page.ui.simulate_mouse_move(pos, None, Modifiers::default());
                page.ui.simulate_click(pos, Modifiers::default());
                wait_for(page.ui, |ui| !choice(ui));
            }
            click(page.ui, if remember.is_some() { "plugin-approve" } else { "plugin-cancel" });
            if let Some(save) = remember {
                page.wait("test connection latency", |all| {
                    all.iter().any(|n| n.text.ends_with(" ms"))
                        && all.iter().any(|n| n.text == "Durable tunnel bound") == save
                });
            } else {
                page.text("Connection failed");
            }
        }
    }
    let connect_started = std::time::Instant::now();
    click(page.ui, "plugin-button-Save & Connect");
    page.wait("connected SQL editor", |all| {
        all.iter().any(|n| {
            n.kind == "Textarea"
                && n.props["value"]
                    .as_str()
                    .is_some_and(|s| s.starts_with("-- Connected to "))
        })
    });
    if engine == "influxdb" && config["influxNoRead"] == true {
        let elapsed = connect_started.elapsed();
        eprintln!("InfluxDB 2 empty catalog editor ready in {} ms", elapsed.as_millis());
        assert!(elapsed < std::time::Duration::from_secs(6));
        page.wait("no unauthorized bucket choices", |all| {
            assert!(!all.iter().any(|n| n.kind == "Select" && n.props["options"].as_array()
                .is_some_and(|options| options.iter().any(|o| matches!(o["value"].as_str(),
                    Some("probe" | "private" | "zzz_remote"))))));
            true
        });
        return;
    }
    if config["passwordTransition"] == true {
        assert_eq!(engine, "postgres");
        return;
    }
    if matches!(engine, "mysql" | "mariadb") {
        assert_eq!(config["database"], "probe");
        multi::read_two_databases(page);
    }
    if config["searchCancelProbe"] == true {
        assert_eq!(engine, "postgres");
        assert_eq!(config["database"], "probe");
        cancel::global_search(page);
        if config["sharedMonitor"] == true {
            assert_eq!(config["tunnelProbe"], true);
            shared_monitor::run(page);
        }
    }
    if config["cancelProbe"] == true {
        cancel::run(page, engine);
    }
    if config["reconnectProbe"] == true {
        assert_eq!(engine, "postgres");
        assert_eq!(config["database"], "probe");
        reconnect::run(page);
    }
    if cloud_fixture && matches!(engine, "databricks" | "snowflake") {
        let started = std::path::PathBuf::from(std::env::var_os("NETCATTY_WAREHOUSE_STARTED").unwrap());
        page.change("Textarea", |n| n.props["retainedKeys"].is_array(), "SELECT Name FROM Slow");
        click(page.ui, "plugin-button-Cmd/Ctrl + Enter");
        page.wait("waiting for statement ID", |all| {
            started.is_file() && all.iter().any(|n| n.text == "Executing query...")
        });
        click(page.ui, "plugin-button-Cancel");
        page.wait("cancelled before statement ID", |all| {
            all.iter().any(|n| n.text.contains("Query cancelled"))
                && !all.iter().any(|n| n.text == "Executing query...")
        });
        eprintln!("{engine}: cancelled before statement ID, retrying on the same connection");
    }
    if engine == "cloudflare-d1" {
        for (sql, message) in [
            ("SELECT * FROM missing_table", "no such table: missing_table"),
            ("SELECT 42 AS missing_result", "Invalid Cloudflare D1 response"),
        ] {
            page.change("Textarea", |n| n.props["retainedKeys"].is_array(), sql);
            click(page.ui, "plugin-button-Cmd/Ctrl + Enter");
            page.text(message);
        }
    }
    let mut run = |sql: &str, expected: Option<&str>| {
        eprintln!("running {sql}");
        page.change("Textarea", |n| n.props["retainedKeys"].is_array(), sql);
        click(page.ui, "plugin-button-Cmd/Ctrl + Enter");
        if matches!(
            sql,
            "TRUNCATE TABLE gpui_sample"
                | "DROP DATABASE gpui_sample"
                | "DROP TABLE memory.default.gpui_sample"
        ) || sql.starts_with("ALTER TABLE gpui_sample ")
        {
            page.wait("confirm fixture reset", |all| {
                all.iter().any(|n| n.text == "Execute Anyway")
                    && all.iter().any(|n| {
                        n.kind == "Textarea"
                            && n.props["value"] == sql
                            && n.props["readOnly"] == true
                    })
            });
            click(page.ui, "plugin-button-Execute Anyway");
        }
        page.wait("SQL result", |all| {
            all.iter().any(|n| n.text == sql) && all.iter().any(|n| n.text.ends_with(" cols"))
        });
        if let Some(text) = expected {
            page.text(text);
            if engine == "clickhouse" {
                relational::clickhouse_grid(page, text);
            }
        }
    };
    if engine == "cloudflare-d1" {
        run("INSERT INTO sample(id,title) VALUES (7,'写入甲') RETURNING title", Some("写入甲"));
        run("UPDATE sample SET title='修改乙' WHERE id=7 RETURNING title", Some("修改乙"));
        run("SELECT title || '-回读' AS result FROM sample WHERE id=7", Some("修改乙-回读"));
        run("DELETE FROM sample WHERE id=7 RETURNING id", Some("7"));
        run("SELECT '剩余' || COUNT(*) AS result FROM sample", Some("剩余0"));
        eprintln!("D1: SQL errors, insert, update, readback and delete verified");
        return;
    }
    if cloud_fixture {
        run("SELECT Name FROM Account", Some("末页乙"));
        page.text("首页甲");
        eprintln!("{engine}: received both cloud fixture pages in the SQL grid");
        return;
    }
    if engine == "kylin" {
        // The upstream standalone project is read-only. Check distinct
        // result cells, not merely a successful connection or echoed SQL.
        run(
            "SELECT COUNT(*) AS records FROM KYLIN4.KYLIN_SALES",
            Some("10000"),
        );
        run(
            "SELECT ITEM_ID FROM KYLIN4.KYLIN_SALES WHERE TRANS_ID=0",
            Some("ITEM-JS83"),
        );
        run("SELECT '已读取' AS label_text", Some("已读取"));
        return;
    }
    if engine == "victoriametrics" {
        run("vector(7)", Some("7"));
        if config["metricsProbe"] == true {
            run("sum(gpui_sample)", Some("9345"));
            run(r#"gpui_sample{site="东区"}"#, Some("3210"));
            influx::metrics(page, config["metricsReadOnly"] == true);
        }
        return;
    }
    if engine == "influxdb3" {
        run("SELECT region, reading FROM sample", Some("north"));
        if config["influxToken"].is_string() {
            run("SELECT sum(reading) AS total FROM sample", Some("90"));
            run(influx::SPARSE, Some("south"));
            influx::sparse(page, config["influxRepaired"] == true);
        } else {
            page.text("37");
        }
        return;
    }
    if engine == "tdengine" {
        run("CREATE TABLE sample (ts TIMESTAMP, title NCHAR(48))", None);
        run("INSERT INTO sample VALUES (1767200000000,'before')", None);
        run("SELECT title FROM sample", Some("before"));
        run("INSERT INTO sample VALUES (1767200000000,'已编辑')", None);
        run("SELECT title FROM sample", Some("已编辑"));
        run("DELETE FROM sample WHERE ts=1767200000000", None);
        run("SELECT title FROM sample", Some("0 rows"));
        return;
    }
    if engine == "opengauss" {
        // Use the same schema for SQL and the original navigator.
        run("SET search_path TO public", None);
    }
    if engine == "iotdb" {
        run("CREATE DATABASE root.gpui_sample", None);
        run(
            "INSERT INTO root.gpui_sample.test(timestamp,title) VALUES (1767200000000,'before')",
            None,
        );
        run("SELECT title FROM root.gpui_sample.test", Some("before"));
        run(
            "INSERT INTO root.gpui_sample.test(timestamp,title) VALUES (1767200000000,'已编辑')",
            None,
        );
        run("SELECT title FROM root.gpui_sample.test", Some("已编辑"));
        run(
            "DELETE FROM root.gpui_sample.test.title WHERE time=1767200000000",
            None,
        );
        run("SELECT title FROM root.gpui_sample.test", Some("0 rows"));
        return;
    }
    if matches!(engine, "trino" | "prestosql") {
        run(
            "CREATE TABLE memory.default.gpui_sample (id INTEGER, title VARCHAR)",
            None,
        );
        run(
            "INSERT INTO memory.default.gpui_sample VALUES (1, '已写入')",
            None,
        );
        run(
            "SELECT title FROM memory.default.gpui_sample",
            Some("已写入"),
        );
        run("DROP TABLE memory.default.gpui_sample", None);
        run(
            "SHOW TABLES FROM memory.default LIKE 'gpui_sample'",
            Some("0 rows"),
        );
        return;
    }
    if engine == "influxdb" && config["influxToken"].is_string() {
        if let Some(fixed) = config["influxCatalog"].as_bool() {
            influx::catalog(page, fixed);
        }
        influx::bucket(page, config["influxRepaired"] == true);
        return;
    }
    if engine == "influxdb" && config["influxColumns"].is_boolean() {
        let fixed = config["influxColumns"] == true;
        for (query, first, second, extra) in [
            ("SELECT * FROM east, west", "301", "502", "西站"),
            (r#"from(bucket: "probe") |> range(start: -1h)"#, "701", "802", "北站"),
        ] {
            page.change("Textarea", |n| n.props["retainedKeys"].is_array(), query);
            click(page.ui, "plugin-button-Cmd/Ctrl + Enter");
            page.text(first);
            page.text("2 rows");
            page.text(second);
            page.text(if fixed { "3 cols" } else { "2 cols" });
            if fixed {
                page.text("station");
                page.text(extra);
            }
            eprintln!("verified {query}, union columns: {fixed}");
        }
        return;
    }
    if engine == "influxdb" {
        run("CREATE DATABASE gpui_sample", None);
        run("SHOW DATABASES", Some("gpui_sample"));
        run("DROP DATABASE gpui_sample", None);
        run("SHOW DATABASES", Some("source_fixture"));
        page.wait("removed database", |all| {
            !all.iter().any(|n| n.text == "gpui_sample")
        });
        assert_eq!(config["database"], "source_fixture");
        influx::points(page);
        return;
    }
    let unicode_grid = engine == "sqlserver"
        && std::env::var("NETCATTY_MSSQL_UNICODE").as_deref() == Ok("1");
    run(
        match engine {
            "clickhouse" => {
                "CREATE TABLE gpui_sample (id Int32, title String) ENGINE = MergeTree ORDER BY id"
            }
            "sqlserver" if unicode_grid => {
                "CREATE TABLE gpui_sample (id INTEGER PRIMARY KEY, title NVARCHAR(50))"
            }
            "doris" => concat!(
                "CREATE TABLE gpui_sample (id INT NOT NULL, title VARCHAR(50)) ",
                "ENGINE=OLAP UNIQUE KEY(id) DISTRIBUTED BY HASH(id) BUCKETS 1 ",
                r#"PROPERTIES ("replication_num"="1")"#,
            ),
            "cassandra" | "scylladb" => "CREATE TABLE gpui_sample (id int PRIMARY KEY, title text)",
            "manticoresearch" => "CREATE TABLE gpui_sample (title text)",
            "starrocks" => {
                r#"CREATE TABLE gpui_sample (id INT NOT NULL, title VARCHAR(50)) PRIMARY KEY(id) DISTRIBUTED BY HASH(id) BUCKETS 1 PROPERTIES ("replication_num"="1")"#
            }
            "questdb" | "databend" => "CREATE TABLE gpui_sample (id INT, title STRING)",
            _ => "CREATE TABLE gpui_sample (id INTEGER PRIMARY KEY, title VARCHAR(50))",
        },
        None,
    );
    run(
        if matches!(engine, "cassandra" | "scylladb" | "manticoresearch") {
            "INSERT INTO gpui_sample (id, title) VALUES (1,'before')"
        } else {
            "INSERT INTO gpui_sample VALUES (1,'before')"
        },
        None,
    );
    if engine == "manticoresearch" {
        run(
            "SELECT title FROM gpui_sample WHERE MATCH('before')",
            Some("before"),
        );
    } else {
        run("SELECT title FROM gpui_sample", Some("before"));
    }
    run(
        if engine == "clickhouse" {
            "ALTER TABLE gpui_sample UPDATE title='已编辑' WHERE id=1 SETTINGS mutations_sync=1"
        } else if engine == "manticoresearch" {
            "REPLACE INTO gpui_sample (id, title) VALUES (1,'已编辑')"
        } else if unicode_grid {
            "UPDATE gpui_sample SET title=N'已编辑' WHERE id=1"
        } else {
            "UPDATE gpui_sample SET title='已编辑' WHERE id=1"
        },
        None,
    );
    run("SELECT title FROM gpui_sample", Some("已编辑"));
    run(
        match engine {
            "clickhouse" => "ALTER TABLE gpui_sample DELETE WHERE id=1 SETTINGS mutations_sync=1",
            "questdb" => "TRUNCATE TABLE gpui_sample",
            _ => "DELETE FROM gpui_sample WHERE id=1",
        },
        None,
    );
    run("SELECT title FROM gpui_sample", Some("0 rows"));
    if unicode_grid {
        run(
            concat!(
                "SELECT CAST(N'Café €' COLLATE SQL_Latin1_General_CP1_CI_AS AS VARCHAR(32)) AS western, ",
                "CAST(N'中文测试' COLLATE Chinese_PRC_CI_AS AS VARCHAR(32)) AS simplified, ",
                "CAST(N'繁體字' COLLATE Chinese_Taiwan_Stroke_CI_AS AS VARCHAR(32)) AS traditional, ",
                "CAST(N'跨页🧪' COLLATE Latin1_General_100_CI_AS_SC_UTF8 AS VARCHAR(MAX)) AS modern"
            ),
            Some("Café €"),
        );
        for value in ["中文测试", "繁體字", "跨页🧪"] {
            page.text(value);
        }
    }
    // An explicit SQL-only probe never counts as a successful table workflow.
    if matches!(engine, "opengauss" | "kwdb" | "starrocks") && config["sqlOnly"] == true {
        return;
    }
    relational::run(page, engine, config["disconnectProbe"] == true);
    if config["searchCancelProbe"] == true {
        relational::batch_retry(page, config["disconnectProbe"] == true);
        drafts::edit(page);
        admin_probe::run(page, config);
    }
    if matches!(engine, "mysql" | "postgres" | "mariadb" | "greatsql")
        && std::env::var("NETCATTY_LIVE_MONITOR").as_deref() == Ok("1")
    {
        server_monitor::run(page, engine);
    }
}
