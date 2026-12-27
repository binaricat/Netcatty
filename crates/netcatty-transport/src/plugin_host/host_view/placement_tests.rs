use super::*;
use crate::{plugin_host::DefaultPluginHostService, traits::PluginHostService};
use serde_json::json;
use std::{io::Write, time::Duration};

const ID: &str = "com.example.placement";
const JS: &str = r#"
export default {activate(api) {
 for(const kind of ["aside","panel","modal","tab","palette","driver","vault","terminal"]){
    const id=api.pluginId+"."+kind;
    const counts=new Map();
    api.subscriptions.add(api.views.onDidReceiveMessage(id,async m=>{
      const key=m.instanceId;
      if(m.kind==="host-ui.close"){ counts.delete(key); return; }
      if(!["host-ui.open","host-ui.activate"].includes(m.kind))return;
      const n=1+(counts.get(key)||0);
      counts.set(key,n);
      let text=(m.kind==="host-ui.open"?"open":"activate")+":"+("params" in m?JSON.stringify(m.params):"omitted");
      if(kind==="driver" && n===1){
        const own=api.pluginId+".";
        let refusals=0;
        for(const op of [
          ()=>api.views.open({viewId:own+"modal",unknown:true}),
          ()=>api.views.open({viewId:own+"modal",params:"x".repeat(16383)}),
          ()=>api.views.open({viewId:own+"hidden"}),
          ()=>api.views.open({viewId:own+"palette"}),
          ()=>api.views.open({viewId:"com.example.other.modal"}),
          ()=>api.views.open({viewId:own+"missing"}),
          ()=>api.views.setBadge(own+"aside",{count:1}),
          ()=>api.views.setBadge({viewId:own+"panel",count:1}),
          ()=>api.views.setBadge(own+"modal",null),
          ()=>api.views.setBadge(own+"tab",{dot:true}),
        ]){
          try {await op()} catch(e){refusals++}
        }
        const opened=await api.views.open({viewId:own+"tab",params:{note:"中文"}});
        text=String(refusals)+":"+opened.location;
      }
      api.views.postMessage(id,{kind:"host-ui.v2.update",instanceId:key,sequence:n,ops:[
        n===1?{op:"insert",parentId:"~",index:0,node:{id:"label",kind:"text",text}}:{op:"setText",nodeId:"label",text}
      ]});
    }));
 }
}};
"#;
fn write(path: &std::path::Path, optional: bool) {
    let mut views: Vec<_> = ["aside", "panel", "modal", "tab"]
        .into_iter()
        .enumerate()
        .map(|(i, location)| {
            json!({
               "id":format!("{ID}.{location}"), "title":{"en":"Example","zh":"示例"},
               "location":location,"order":4-i,"when":"netcatty.surface == 'view'"
            })
        })
        .collect();
    views.extend([
        json!({"id":format!("{ID}.driver"),"title":"Driver","location":"aside"}),
        json!({"id":format!("{ID}.palette"),"title":"Palette","location":"tab","when":"netcatty.surface == 'commandPalette'","order":-1}),
        json!({"id":format!("{ID}.vault"),"title":"Vault","location":"vault-page","when":"netcatty.surface == 'vault-page'"}),
        json!({"id":format!("{ID}.terminal"),"title":"Terminal","location":"terminal-sidebar","when":"netcatty.surface == 'terminal-sidebar'"}),
        json!({"id":format!("{ID}.hidden"),"title":"Hidden","location":"modal","when":"netcatty.surface == 'terminal-sidebar'"}),
    ]);
    let mut features = if optional {
        json!({"required":[],"optional":["views.host-drawn"]})
    } else {
        json!({"required":["views.host-drawn"]})
    };
    features["required"]
        .as_array_mut()
        .unwrap()
        .extend([json!("views.vault-pages"), json!("views.terminal-sidebar")]);
    let m = json!({"manifestVersion":1,"id":ID,"name":"placement","displayName":"Test","publisher":"example","version":"1.0.0",
      "engines":{"netcatty":">=0.0.0","api":">=0.2.0 <0.3.0"},"main":{"browser":"index.js"},
      "features":features,"activationEvents":[],"permissions":{"required":["views"]},"contributes":{"views":views}
    });
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let opts = zip::write::SimpleFileOptions::default();
    zip.start_file("netcatty.plugin.json", opts).unwrap();
    zip.write_all(m.to_string().as_bytes()).unwrap();
    zip.start_file("index.js", opts).unwrap();
    zip.write_all(JS.as_bytes()).unwrap();
    zip.finish().unwrap();
}

async fn read(session: &HostViewSession) -> String {
    match tokio::time::timeout(Duration::from_secs(5), session.updates().recv())
        .await
        .unwrap()
        .unwrap()
    {
        HostViewUpdate::Semantic(v) => v.node("label").unwrap().text.to_string(),
        HostViewUpdate::Failed(msg) => panic!("{msg}"),
    }
}

#[tokio::test]
async fn installed_locations_lifetimes_and_activation() {
    for optional in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("demo.ncpkg");
        write(&path, optional);
        let service = DefaultPluginHostService::new(tmp.path().join("plugins"));
        service.install_ncpkg(&path).await.unwrap();
        service.set_enabled(ID, true).await.unwrap();
        let (views, palette) = service.host_views_and_palette("zh-CN").unwrap();
        assert_eq!(views.len(), 7);
        assert_eq!(
            palette.iter().map(|v| v.title.as_str()).collect::<Vec<_>>(),
            ["Palette", "Driver"]
        );
        assert_eq!(service.vault_page_views().unwrap().len(), 1);
        let open =
            |name: &str| service.open_host_view(ID, &format!("{ID}.{name}"), name, json!({}));
        assert!(open("missing").is_err());
        assert!(open("hidden").is_err());
        let mut requests = service.plugin_requests();
        let mut live = vec![];
        for v in &views[..4] {
            assert_eq!(v.title, "示例");
            let session = open(&v.location).unwrap();
            assert_eq!(read(&session).await, "open:omitted");
            assert!(session.activate(None));
            assert_eq!(read(&session).await, "activate:omitted");
            assert!(session.activate(Some(Value::Null)));
            assert_eq!(read(&session).await, "activate:null");
            assert!(!session.activate(Some(json!("a".repeat(16383)))));
            live.push(session);
        }
        for kind in ["terminal", "vault"] {
            let session = open(kind).unwrap();
            assert_eq!(read(&session).await, "open:{}");
            assert!(session.activate(Some(Value::Null)));
            assert_eq!(read(&session).await, "activate:null");
            live.push(session);
        }
        let sibling = service
            .open_host_view(ID, &format!("{ID}.tab"), "tab-sibling", json!({}))
            .unwrap();
        assert_eq!(read(&sibling).await, "open:omitted");
        let palette = open("palette").unwrap();
        assert_eq!(read(&palette).await, "open:omitted");
        let driver = open("driver").unwrap();
        let request = tokio::time::timeout(Duration::from_secs(5), requests.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(request.method, "views.open");
        assert_eq!(
            request.args,
            json!([{"viewId":format!("{ID}.tab"),"params":{"note":"中文"}}])
        );
        assert!(live[3].activate(Some(request.args[0]["params"].clone())));
        assert_eq!(read(&live[3]).await, "activate:{\"note\":\"中文\"}");
        assert!(live.iter().all(|s| s.updates().is_empty()));
        assert!(sibling.updates().is_empty());
        request.respond(Ok(Some(
            json!({"opened":true,"focused":true,"location":"tab"}),
        )));
        assert_eq!(read(&driver).await, "10:tab");
        // Keep the other views alive and deliberately recycle a single instance id.
        // Late replies or a leaked registry entry would corrupt the next mount.
        if !optional {
            for cycle in 0..100 {
                let session = service
                    .open_host_view(ID, &format!("{ID}.tab"), "recycled", json!({}))
                    .unwrap();
                assert_eq!(read(&session).await, "open:omitted");
                assert!(session.activate(Some(json!(cycle))));
                assert_eq!(read(&session).await, format!("activate:{cycle}"));
                let updates = session.updates();
                drop(session);
                assert!(tokio::time::timeout(Duration::from_secs(5), updates.recv())
                    .await
                    .unwrap()
                    .is_err());
            }
            assert!(live.iter().all(|s| s.updates().is_empty()));
            assert!(sibling.updates().is_empty());
        }
        service.set_enabled(ID, false).await.unwrap();
        assert!(!driver.activate(None));
        assert!(live.iter().all(|s| !s.activate(None)));
        assert!(service.host_view_contributions("en").unwrap().is_empty());
    }
}

#[test]
fn ambiguous_and_foreign_view_ids_are_rejected_before_launch() {
    let mut manifest = json!({
        "id": ID, "engines":{"api":"0.2.0"}, "contributes":{"views":[
            {"id":format!("{ID}.a"), "location":"tab"},
            {"id":format!("{ID}.a"), "location":"vault-page"}
        ]}
    });
    assert!(super::super::package::check_view_api(&manifest).is_err());
    manifest["contributes"]["views"][1]["id"] = json!("com.example.foreign.b");
    assert!(super::super::package::check_view_api(&manifest).is_err());
    manifest["contributes"]["views"][1]["id"] = json!(format!("{ID}.b"));
    assert!(super::super::package::check_view_api(&manifest).is_ok());
}
