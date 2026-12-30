use super::*;
use crate::plugin_host::HostViewSession;

fn launch(
    pool: &Pool,
    root: &std::path::Path,
    storage: &std::path::Path,
    manifest: Json,
) -> HostViewSession {
    let id = manifest["id"].as_str().unwrap().to_owned();
    let launch = HostViewLaunch {
        root: root.into(),
        entry: root.join("browser.js"),
        storage_dir: storage.into(),
        view_id: format!("{id}.workbench"),
        instance_id: "main".into(),
        params: Json::Null,
    };
    HostViewSession::semantic(pool, &id, launch, manifest).unwrap()
}

async fn registered(session: &HostViewSession, n: usize) -> SidebarTools {
    let tools = session.sidebar_tools();
    let frames = session.updates();
    tokio::time::timeout(Duration::from_secs(8), async {
        let mut rendered = false;
        loop {
            if rendered && tools.snapshot().unwrap().tools.len() == n {
                break;
            }
            tokio::select! {
                frame = frames.recv() => {
                    assert!(matches!(frame, Ok(HostViewUpdate::Semantic(_))), "view failed");
                    rendered = true;
                },
                _ = tokio::time::sleep(Duration::from_millis(5)) => {},
            }
        }
    })
    .await
    .expect("plugin did not render and register tools");
    tools
}

#[tokio::test]
async fn scoped_executor_replaced_and_released_on_close() {
    let pool = Pool::default();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("late.js"), "export const ready = true;").unwrap();
    std::fs::write(dir.path().join("browser.js"),r#"
 import {definePlugin} from "@netcatty/plugin-sdk";
 export default definePlugin({async activate(ctx){
 const viewId="com.example.test.workbench";
 const tool={name:"echo",description:"echo",inputSchema:{type:"object"}};
 const old=await ctx.ai.registerTools([tool],()=>false,{viewId});
 await ctx.ai.registerTools([tool],async(name,args)=>{
   if(args.replace){
     await ctx.ai.registerTools([tool], async(_name,data)=>{
       await new Promise(r=>setTimeout(r,data.wait||1)); return "replacement";
     },{viewId});
     return "old result";
   }
   new TextDecoder().decode(new Uint8Array([65]));
   if (!(await import("./late.js")).ready) throw new Error("dynamic import failed");
   await new Promise(r=>setTimeout(r,args.wait||1));
   return args.big ? "x".repeat(530000) : args;
 },{viewId});
 old.dispose();
 await ctx.ai.registerTools([{...tool,name:"foreign"}],()=>true,{viewId:"com.example.test.other"});
 await ctx.ai.setContext({viewId,title:"test"});
 ctx.subscriptions.add(ctx.views.onDidReceiveMessage(viewId,msg=>{
   if(msg.kind==="host-ui.open")ctx.views.postMessage(viewId,{kind:"host-ui.v2.update",instanceId:msg.instanceId,sequence:1,
   ops:[{op:"insert",parentId:"~",index:0,node:{kind:"text",id:"ok",text:"ready"}}]});
 }));
 }});
 "#).unwrap();
    for i in 0..24 {
        let session = launch(
            &pool,
            dir.path(),
            &dir.path().join("data"),
            json!({"id":"com.example.test","version":"1","permissions":{"required":["views","ai.invoke"]},"features":{"required":["ai.sidebar-tools"]},"contributes":{"views":[{"id":"com.example.test.workbench"}]}}),
        );
        let tools = registered(&session, 1).await;
        assert_eq!(tools.snapshot().unwrap().contexts.len(), 1);
        assert_eq!(
            tools.call("echo".into(), json!({"i":i})).await.unwrap(),
            json!({"i":i})
        );
        assert!(tools.call("foreign".into(), json!({})).await.is_err());
        assert!(tools
            .call("echo".into(), json!({"big":true}))
            .await
            .is_err());
        let original = tools.snapshot().unwrap().tools[0].registration;
        assert!(tools.call("echo".into(), json!({"replace":true})).await.is_err());
        assert!(tools.call_registered("echo".into(), original, json!({})).await.is_err());
        assert_eq!(tools.call("echo".into(), json!({})).await.unwrap(), "replacement");
        let pending = tools.call("echo".into(), json!({"wait":60000}));
        tokio::pin!(pending);
        assert!(tokio::time::timeout(Duration::from_millis(5), &mut pending)
            .await
            .is_err());
        drop(session);
        assert!(pending.await.is_err());
        assert!(tools.snapshot().is_none());
        assert!(pool.workers.lock().values().all(|w| w.upgrade().is_none()));
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let s = pool.ai_broker.sidebar_snapshot();
                if s.tools.is_empty() && s.contexts.is_empty() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .unwrap();
    }
}

#[tokio::test]
#[ignore = "set NETCATTY_DATABASE_NCPKG to a Database V2 archive"]
async fn database_v2_sidebar() {
    use crate::plugin_host::DefaultPluginHostService;
    use crate::traits::PluginHostService;
    let archive = PathBuf::from(std::env::var_os("NETCATTY_DATABASE_NCPKG").unwrap());
    let dir = tempfile::tempdir().unwrap();
    let host = DefaultPluginHostService::new(dir.path().join("plugins"));
    let entry = host.install_ncpkg(&archive).await.unwrap();
    host.set_enabled(&entry.id, true).await.unwrap();
    let view = host
        .vault_page_views()
        .unwrap()
        .into_iter()
        .find(|v| v.plugin_id == entry.id)
        .unwrap();
    let session = host
        .open_host_view(&entry.id, &view.view_id, "main", json!({}))
        .unwrap();
    let tools = registered(&session, 7).await;
    assert!(tools
        .snapshot()
        .unwrap()
        .tools
        .iter()
        .any(|t| t.name == "db_create_bi_chart"));
    let result = tools
        .call("db_list_connections".into(), json!({}))
        .await
        .unwrap();
    assert!(result["connections"].is_array());
}
