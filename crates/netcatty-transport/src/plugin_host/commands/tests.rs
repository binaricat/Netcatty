use super::*;
use std::io::Write;

const ID: &str = "org.example.counter";
const MAIN: &str = r#"
export default { activate(api) {
  for(const id of ["sum","alt"]) {
    api.subscriptions.add(api.commands.registerCommand(api.pluginId+"."+id, (args,invocation) =>
      ({id, args:args===undefined?"omitted":args,source:invocation.source,surface:invocation.context["netcatty.surface"]})));
  }
}};
"#;

fn palette(item: HostCommandContribution, alt: bool) -> CommandSelection {
    CommandSelection::Menu(item, alt, json!({"netcatty.surface":"commandPalette"}))
}

fn manifest() -> Value {
    json!({
      "manifestVersion":1,"id":ID,"name":"counter","publisher":"Example","version":"1.0.0",
      "displayName":{"en":"Counter","zh":"计数器"},
      "engines":{"api":">=0.2.0 <0.3.0","netcatty":">=0.0.0"},
      "main":{"browser":"index.js"},"features":{"required":[]},"permissions":{"required":[]},
      "activationEvents":[],
      "contributes":{
        "commands":[
         {"id":"org.example.counter.sum","title":"Sum","category":{"en":"Math","zh":"计算"}},
         {"id":"org.example.counter.alt","title":"Alt"},
         {"id":"org.example.counter.disabled","title":"Disabled","enablement":"false"}
        ],
        "menus":[
         {"location":"commandPalette","command":"org.example.counter.disabled","order":9},
         {"location":"commandPalette","command":"org.example.counter.sum","when":"netcatty.surface == 'terminal-sidebar'"},
         {"location":"commandPalette","command":"org.example.counter.sum","title":{"en":"Add","zh":"求和"},"order":1,"alt":"org.example.counter.alt"}
        ],
        "keybindings":[
         {"command":"org.example.counter.sum","key":"Ctrl+Shift+P","when":"netcatty.surface == 'keybinding' && host.protocol == 'ssh'","args":[3,4]},
         {"command":"org.example.counter.sum","key":"Ctrl+L"}
        ]
      }
    })
}

fn write(path: &Path, manifest: &Value) {
    let mut pkg = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, body) in [
        ("netcatty.plugin.json", manifest.to_string()),
        ("index.js", MAIN.into()),
    ] {
        pkg.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        pkg.write_all(body.as_bytes()).unwrap();
    }
    if manifest["contributes"]["commands"][0]["icon"]["kind"] == "package" {
        for (path, pixel) in [("day.png", 0), ("night.png", 255)] {
            let image = image::RgbaImage::from_pixel(1, 1, image::Rgba([pixel, 0, 0, 255]));
            let mut data = std::io::Cursor::new(Vec::new());
            image.write_to(&mut data, image::ImageFormat::Png).unwrap();
            pkg.start_file(path, zip::write::SimpleFileOptions::default())
                .unwrap();
            pkg.write_all(&data.into_inner()).unwrap();
        }
    }
    pkg.finish().unwrap();
}

#[tokio::test]
async fn installed_command_without_views_respects_conditions_and_rechecks_owner() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("counter.ncpkg");
    let service = Arc::new(DefaultPluginHostService::new(tmp.path().join("profile")));
    let execute = |selection| service.prepare_plugin_command(selection)?();
    write(&path, &manifest());
    service.install_ncpkg(&path).await.unwrap();
    service.set_enabled(ID, true).await.unwrap();
    let catalog = service.host_contributions("zh-CN").unwrap();
    assert!(catalog.views.is_empty() && catalog.palette.is_empty());
    assert_eq!(catalog.commands.len(), 2);
    let primary = &catalog.commands[0];
    assert_eq!(primary.plugin_name, "计数器");
    assert_eq!(primary.title, "求和");
    assert_eq!(primary.category, "计算");
    assert_eq!(primary.shortcut, "Ctrl+L");
    assert!(!catalog.commands[1].enabled);
    let run = |item: &HostCommandContribution, alt| execute(palette(item.clone(), alt));
    for (alt, expected) in [(false, "sum"), (true, "alt")] {
        assert_eq!(
            run(primary, alt).unwrap(),
            json!({"id":expected,"args":"omitted","source":"renderer","surface":"commandPalette"})
        );
    }
    let mut disabled = catalog.commands[1].clone();
    disabled.enabled = true;
    assert!(run(&disabled, false).is_err());
    let mut stale = primary.clone();
    stale.index = 1;
    assert!(run(&stale, false).is_err());
    let mut forged = primary.clone();
    forged.command_id = "org.example.other.sum".into();
    assert!(run(&forged, false).is_err());
    let b = catalog.bindings.iter().find(|b| b.args.is_some()).unwrap();
    let ssh = json!({"netcatty.surface":"keybinding","host.protocol":"ssh"});
    let local = json!({"netcatty.surface":"keybinding","host.protocol":"local"});
    assert!(b.enabled_for(&ssh));
    assert!(!b.enabled_for(&local));
    assert!(execute(CommandSelection::Shortcut(b.clone(), local)).is_err());
    let mut edited = b.clone();
    edited.args = Some(json!([5, 6]));
    let result = execute(CommandSelection::Shortcut(edited, ssh)).unwrap();
    assert_eq!(result["args"], json!([3, 4]));
    let reserve = || service.prepare_plugin_command(palette(primary.clone(), false));
    let mut held: Vec<_> = (0..16).map(|_| reserve().unwrap()).collect();
    assert!(reserve().is_err());
    let queued = held.pop().unwrap();
    drop(held);
    assert!(run(primary, false).is_ok());
    service.set_plugins_locked(true);
    assert!(run(primary, false).is_err());
    service.set_plugins_locked(false);
    assert!(matches!(queued(), Err(TransportError::Cancelled)));
    assert!(run(primary, false).is_ok());
    service.set_enabled(ID, false).await.unwrap();
    assert!(run(primary, false).is_err());
    assert!(service
        .host_contributions("en")
        .unwrap()
        .commands
        .is_empty());
}

#[test]
fn undeclared_or_ambiguous_commands_never_become_executable() {
    for field in ["commands", "keybindings", "menus"] {
        let mut m = manifest();
        m["contributes"][field][0][if field == "commands" { "id" } else { "command" }] =
            json!("org.example.foreign.cmd");
        assert!(check_declarations(&m["contributes"], ID).is_err());
    }
    let mut m = manifest();
    m["contributes"]["commands"][1]["id"] = json!("org.example.counter.sum");
    assert!(check_declarations(&m["contributes"], ID).is_err());
    let mut m = manifest();
    m["contributes"]["menus"][2]["alt"] = json!("org.example.counter.missing");
    assert!(check_declarations(&m["contributes"], ID).is_err());
}

#[tokio::test]
async fn interactive_requires_declaration_and_executes_original_handler() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("interactive.ncpkg");
    let service = Arc::new(DefaultPluginHostService::new(tmp.path().join("profile")));
    let mut m = manifest();
    m["contributes"]["commands"][0]["interactive"] = json!(true);
    assert!(package::check_view_api(&m).is_err());
    assert!(validate_invocation(
        &mut Evaluator::default(),
        &m,
        ID,
        "org.example.counter.sum",
        &json!({})
    )
    .is_err());
    m["features"]["required"] = json!(["commands.interactive"]);
    assert!(validate_invocation(
        &mut Evaluator::default(),
        &m,
        ID,
        "org.example.counter.sum",
        &json!({})
    )
    .unwrap());
    write(&path, &m);
    service.install_ncpkg(&path).await.unwrap();
    service.set_enabled(ID, true).await.unwrap();
    let item = service.host_contributions("en").unwrap().commands.remove(0);
    let run = service
        .prepare_plugin_command(palette(item, false))
        .unwrap();
    assert_eq!(run().unwrap()["id"], "sum");
}

#[tokio::test]
async fn menu_locations_are_owned_conditional_and_never_share_terminal_text() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("menus.ncpkg");
    let service = Arc::new(DefaultPluginHostService::new(tmp.path().join("profile")));
    let mut m = manifest();
    let contributes = &mut m["contributes"];
    contributes["commands"][0]["icon"] =
        json!({"kind":"package","light":"day.png","dark":"night.png"});
    let list = contributes["menus"].as_array_mut().unwrap();
    let id = "org.example.counter.sum";
    for surface in [
        "application",
        "host/context",
        "terminal/context",
        "terminal/toolbar",
        "statusBar",
    ] {
        list.push(json!({"location":surface,"command":id,"title":{"en":"Other","zh":"其他"},"group":"z","order":5,"enablement":"false","showKeybinding":false,"icon":{"kind":"theme","name":"gear"}}));
        let when = match surface {
            "application" => "netcatty.surface == 'application'",
            "host/context" => "host.protocol == 'ssh'",
            _ => "terminal.hasSelection && !terminal.alternateScreen",
        };
        list.push(
            json!({"location":surface,"command":id,"alt":"org.example.counter.alt","order":1,
            "when":when,"checked":"host.protocol == 'ssh'"}),
        );
    }
    write(&path, &m);
    service.install_ncpkg(&path).await.unwrap();
    service.set_enabled(ID, true).await.unwrap();
    let catalog = service.host_contributions("zh-CN").unwrap();
    let dispatch =
        |item, alt, ctx| service.prepare_plugin_command(CommandSelection::Menu(item, alt, ctx))?();
    for surface in [
        "application",
        "host/context",
        "terminal/context",
        "terminal/toolbar",
        "statusBar",
    ] {
        let app = surface == "application";
        let host = surface == "host/context";
        let mut ctx = json!({"netcatty.surface":surface});
        if !app {
            ctx["host.protocol"] = json!("ssh");
            ctx["host.id"] = json!("selected");
            if !host {
                ctx["terminal.sessionId"] = json!("owned");
                ctx["terminal.hasSelection"] = json!(true);
                ctx["terminal.alternateScreen"] = json!(false);
            }
        }
        let rows = catalog.menus.resolve(&ctx);
        assert_eq!(rows.len(), 2);
        let entry = &rows[0];
        assert_eq!(entry.checked, Some(!app));
        assert_eq!(entry.shortcut, "Ctrl+L");
        assert_ne!(
            entry.icon_png(false).unwrap(),
            entry.icon_png(true).unwrap()
        );
        assert_eq!(rows[1].title, "其他");
        assert_eq!(rows[1].icon, "gear");
        assert!(rows[1].icon_png(true).is_none() && rows[1].shortcut.is_empty());
        assert!(!rows[1].enabled);
        assert!(dispatch(rows[1].clone(), false, ctx.clone()).is_err());
        let result = dispatch(entry.clone(), true, ctx.clone()).unwrap();
        assert_eq!(result["surface"], surface);
        assert_eq!(result["id"], "alt");
        assert_eq!(
            result["source"],
            if app { "application-menu" } else { "renderer" }
        );
        assert_eq!(
            result["args"],
            if host {
                json!({"hostId":"selected"})
            } else {
                json!("omitted")
            }
        );
        if !app {
            if host {
                ctx["host.protocol"] = json!("local");
            } else {
                ctx["terminal.hasSelection"] = json!(false);
            }
            assert_eq!(catalog.menus.resolve(&ctx).len(), 1);
            assert!(dispatch(entry.clone(), false, ctx.clone()).is_err());
        }
        ctx["terminal.text"] = json!("never send");
        assert!(catalog.menus.resolve(&ctx).is_empty());
        assert!(dispatch(entry.clone(), true, ctx).is_err());
        assert!(dispatch(
            entry.clone(),
            false,
            json!({"netcatty.surface":"commandPalette"})
        )
        .is_err());
    }
    service.set_enabled(ID, false).await.unwrap();
    let ctx = json!({"netcatty.surface":"application"});
    assert!(dispatch(catalog.menus.resolve(&ctx).remove(0), false, ctx).is_err());
}

#[tokio::test]
#[ignore = "scripts/plugin-baseline/lease-http/check.sh supplies the unchanged Electron example"]
async fn sdk_lease_example_scoped_access_and_revocation() {
    use netcatty_domain::{storage::Device, MemorySecretStore};
    use tokio::time::timeout;
    const PLUGIN: &str = "com.netcatty.lease-http";
    let tmp = tempfile::tempdir().unwrap();
    let path = PathBuf::from(std::env::var_os("NETCATTY_TEST_LEASE_NCPKG").unwrap());
    let device = Device::new(
        tmp.path().join("vault"),
        Arc::new(MemorySecretStore::default()),
    );
    let host = Arc::new(
        DefaultPluginHostService::new(tmp.path().join("profile")).with_device(Some(device)),
    );
    host.install_ncpkg(&path).await.unwrap();
    host.set_enabled(PLUGIN, true).await.unwrap();
    let configure = |permission, mode| {
        let rev = host
            .permission_snapshot(PLUGIN, "0.1.0")
            .unwrap()
            .policy_revision;
        host.set_permission_mode(PLUGIN, permission, mode, &rev)
            .unwrap();
    };
    configure("secrets", "allow");
    // Always intercept HTTP at the permission prompt. The SDK example uses
    // a synthetic token and must never issue an external request.
    configure("network", "ask");
    let mut prompts = host.plugin_requests();
    let execute = || {
        let item = host.host_contributions("en").unwrap().commands.remove(0);
        tokio::task::spawn_blocking(host.prepare_plugin_command(palette(item, false)).unwrap())
    };
    timeout(std::time::Duration::from_secs(12), async {
        for revoke in [false, true] {
            let mut task = execute();
            let request = tokio::select! {
                result=&mut task=>panic!("command returned before approval: {result:?}"),
                next=prompts.recv()=>next.unwrap()
            };
            assert_eq!(request.method, "network.request");
            assert!(request.ask);
            assert_eq!(request.args[0]["url"], "https://example.invalid/synthetic");
            assert_eq!(request.args[0]["credentialLease"]["kind"], "secret-lease");
            assert!(!request
                .args
                .to_string()
                .contains("synthetic-acceptance-token"));
            if revoke {
                configure("secrets", "deny");
            }
            request.respond(Ok(Some(json!({"status":200}))));
            let result = task.await.unwrap();
            if revoke {
                assert!(result.is_err());
            } else {
                assert_eq!(result.unwrap()["status"], 200);
            }
        }
        assert!(execute().await.unwrap().is_err());
        assert!(prompts.try_recv().is_err());
    })
    .await
    .unwrap();
}
