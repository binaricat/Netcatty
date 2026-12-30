use super::*;
use crate::plugin_host::DefaultPluginHostService;
use crate::traits::PluginHostService;
use serde_json::json;
use std::path::Path;
use std::time::Duration;

const PLUGIN: &str = "com.netcatty.hello-react-host";
const VIEW: &str = "com.netcatty.hello-react-host.vault";

fn find(view: &SemanticView, id: &str, kind: &str) -> Option<String> {
    let node = view.node(id)?;
    if node.kind == kind {
        return Some(node.id.to_string());
    }
    node.children.iter().find_map(|id| find(view, id, kind))
}

async fn frame(updates: &async_channel::Receiver<HostViewUpdate>, ack: u64) -> Arc<SemanticView> {
    tokio::time::timeout(Duration::from_secs(6), async {
        loop {
            match updates.recv().await.unwrap() {
                HostViewUpdate::Failed(reason) => panic!("{reason}"),
                HostViewUpdate::Semantic(v)
                    if v.acknowledged() == ack
                        && v.roots().iter().any(|id| find(&v, id, "Input").is_some()) =>
                {
                    return v;
                }
                _ => {}
            }
        }
    })
    .await
    .expect("missing semantic update")
}

#[tokio::test]
#[ignore = "requires the packaged hello-react-host example"]
async fn hello_package_controlled_input_and_greeting() {
    let package = std::env::var_os("NETCATTY_HELLO_NCPKG").expect("NETCATTY_HELLO_NCPKG");
    let preview = std::env::var_os("NETCATTY_HELLO_PROFILE_PARENT");
    let temp = if let Some(parent) = preview.as_ref() {
        tempfile::Builder::new()
            .prefix("hello-")
            .tempdir_in(parent)
            .unwrap()
    } else {
        tempfile::tempdir().unwrap()
    };
    let service = DefaultPluginHostService::new(temp.path().join("plugins"));
    service.install_ncpkg(Path::new(&package)).await.unwrap();
    service.set_enabled(PLUGIN, true).await.unwrap();
    assert!(
        service
            .vault_page_views()
            .unwrap()
            .iter()
            .any(|item| item.view_id == VIEW)
    );
    let session = service
        .open_host_view(PLUGIN, VIEW, "vault:hello", json!({}))
        .unwrap();
    let updates = session.updates();
    let first = frame(&updates, 0).await;
    let root = &first.roots()[0];
    let input = find(&first, root, "Input").unwrap();
    let button = find(&first, root, "Button").unwrap();
    assert!(session.send_event(json!({"eventId":1,"nodeId":input,"type":"input","value":"中文"})));
    let edited = frame(&updates, 1).await;
    assert_eq!(edited.node(&input).unwrap().props["value"], "中文");
    assert!(session.send_event(json!({"eventId":2,"nodeId":button,"type":"click"})));
    let clicked = frame(&updates, 2).await;
    fn contains(v: &SemanticView, id: &str) -> bool {
        let node = v.node(id).unwrap();
        node.text == "你好，中文！" || node.children.iter().any(|child| contains(v, child))
    }
    assert!(contains(&clicked, root));
    drop(session);
    if preview.is_some() {
        println!("NETCATTY_UI_TEST_PROFILE={}", temp.keep().display());
    }
}

const REMOVED_V2_KINDS: [&str; 6] = [
    "CodeEditor",
    "DataGrid",
    "SplitPane",
    "ErCanvas",
    "MetricChart",
    "BiChart",
];

fn monitor_source_package() -> std::ffi::OsString {
    std::env::var_os("NETCATTY_MONITOR_SOURCE_NCPKG")
        .or_else(|| std::env::var_os("NETCATTY_MONITOR_V2_NCPKG"))
        .expect("NETCATTY_MONITOR_SOURCE_NCPKG or NETCATTY_MONITOR_V2_NCPKG")
}

#[tokio::test]
#[ignore = "requires the React-source Monitor package"]
async fn monitor_package_launch() {
    let archive = monitor_source_package();
    let parent = std::env::var_os("NETCATTY_MONITOR_PROFILE_PARENT");
    let root = match parent.as_ref() {
        Some(p) => tempfile::Builder::new()
            .prefix("monitor-")
            .tempdir_in(p)
            .unwrap(),
        None => tempfile::tempdir().unwrap(),
    };
    let service = DefaultPluginHostService::new(root.path().join("plugins"));
    let summary = service.install_ncpkg(Path::new(&archive)).await.unwrap();
    assert_eq!(summary.id, "com.binaricat.netcatty-monitor");
    let (_, empty) = service.list_with_thumbnails(false).await.unwrap();
    assert!(empty.is_empty());
    let (_, icons) = service.list_with_thumbnails(true).await.unwrap();
    for variant in &icons[&summary.id] {
        let raster = image::load_from_memory(variant.as_ref().unwrap()).unwrap();
        assert_eq!((raster.width(), raster.height()), (72, 72));
    }
    service.set_enabled(&summary.id, true).await.unwrap();
    let contributions = service.vault_page_views().unwrap();
    let view = &contributions[0];
    let session = service
        .open_host_view(&summary.id, &view.view_id, "vault:monitor", json!({}))
        .unwrap();
    let updates = session.updates();
    let first = frame(&updates, 0).await;
    let root_id = &first.roots()[0];
    assert!(find(&first, root_id, "Stack").is_some() || find(&first, root_id, "Box").is_some());
    assert!(find(&first, root_id, "Button").is_some());
    for removed in REMOVED_V2_KINDS {
        assert!(
            find(&first, root_id, removed).is_none(),
            "React-source Monitor must not emit removed V2 primitive {removed}"
        );
    }
    drop(session);
    if parent.is_some() {
        println!("NETCATTY_UI_TEST_PROFILE={}", root.keep().display());
    }
}

#[tokio::test]
#[ignore = "stages disposable packages for the live terminal isolation check"]
async fn stage_fault_preview() {
    use std::io::Write;
    let parent = std::env::var_os("NETCATTY_MONITOR_PROFILE_PARENT").unwrap();
    let root = tempfile::Builder::new()
        .prefix("fault-")
        .tempdir_in(parent)
        .unwrap();
    let service = DefaultPluginHostService::new(root.path().join("plugins"));
    for (name, title, script) in [
        (
            "limit",
            "Limit Lab",
            "const a=[];for(;;)a.push(new ArrayBuffer(1048576))",
        ),
        ("stall", "Timeout Lab", "for(;;){}"),
    ] {
        let id = format!("com.example.{name}");
        let view = format!("{id}.vault");
        let manifest = json!({
            "manifestVersion":1,"id":id,"name":name,"displayName":title,"publisher":"example","version":"0.1.0",
            "engines":{"netcatty":">=0.0.0","api":">=0.2.0 <0.3.0"},
            "features":{"required":["views.host-drawn","views.vault-pages"]},
            "main":{"browser":"index.js"},
            "activationEvents":[format!("onView:{view}")],
            "permissions":{"required":["views"]},
            "contributes":{"views":[{"id":view,"title":title,"location":"vault-page","icon":{"kind":"theme","name":"gauge"}}]}
        });
        let path = root.path().join(format!("{name}.ncpkg"));
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        writer.start_file("netcatty.plugin.json", opts).unwrap();
        writer.write_all(manifest.to_string().as_bytes()).unwrap();
        writer.start_file("index.js", opts).unwrap();
        write!(writer, "export default {{activate(){{{script}}}}}").unwrap();
        writer.finish().unwrap();
        service.install_ncpkg(&path).await.unwrap();
        service.set_enabled(&id, true).await.unwrap();
    }
    assert_eq!(service.vault_page_views().unwrap().len(), 2);
    println!("NETCATTY_UI_TEST_PROFILE={}", root.keep().display());
}

#[tokio::test]
#[ignore = "requires both the published and React-source Monitor packages"]
async fn enabled_monitor_upgrades_in_place_and_stops_on_disable() {
    let original = std::env::var_os("NETCATTY_MONITOR_NCPKG").unwrap();
    let replacement = monitor_source_package();
    let root = tempfile::tempdir().unwrap();
    let service = DefaultPluginHostService::new(root.path().join("plugins"));
    let old =
        super::admission_tests::seed_enabled(&root.path().join("plugins"), Path::new(&original));
    let first = service.vault_page_views().unwrap().pop().unwrap();
    let new = service
        .install_official_package(Path::new(&replacement))
        .await
        .unwrap();
    assert_eq!(new.id, old.id);
    assert_ne!(new.version, old.version);
    assert!(new.enabled);
    let pages = service.vault_page_views().unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].version, new.version);
    assert_eq!(pages[0].view_id, first.view_id);
    let session = service
        .open_host_view(&new.id, &first.view_id, "vault:upgrade", json!({}))
        .unwrap();
    let rx = session.updates();
    let first_frame = frame(&rx, 0).await;
    assert!(first_frame.roots().iter().any(|root| {
        find(&first_frame, root, "Stack").is_some() || find(&first_frame, root, "Box").is_some()
    }));
    assert!(
        first_frame
            .roots()
            .iter()
            .any(|root| find(&first_frame, root, "Button").is_some())
    );
    for removed in REMOVED_V2_KINDS {
        assert!(
            first_frame
                .roots()
                .iter()
                .all(|root| find(&first_frame, root, removed).is_none()),
            "upgraded React-source Monitor must not emit removed V2 primitive {removed}"
        );
    }
    service.set_enabled(&new.id, false).await.unwrap();
    assert!(service.vault_page_views().unwrap().is_empty());
    assert!(!session.send_event(json!({"eventId":1,"type":"click","nodeId":"expired"})));
    tokio::time::timeout(Duration::from_secs(3), async {
        while rx.recv().await.is_ok() {}
    })
    .await
    .expect("disable must terminate the view");
    service.uninstall(&new.id).await.unwrap();
    assert!(service.list_installed().await.unwrap().is_empty());
}
