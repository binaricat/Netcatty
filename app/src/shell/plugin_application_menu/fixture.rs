use serde_json::json;
use std::io::Write;

pub fn package(path: &std::path::Path) {
    let manifest = json!({
        "manifestVersion":1,"id":"org.example.apps","name":"apps","publisher":"example",
        "version":"1.0.0","displayName":"Inspector","main":{"browser":"index.js"},
        "engines":{"api":">=0.2.0 <0.3.0","netcatty":">=0.0.0"},
        "features":{"required":["views.host-drawn","commands.interactive"]},
        "activationEvents":["onView:org.example.apps.result","onCommand:org.example.apps.run","onCommand:org.example.apps.alt"],
        "permissions":{"required":["views","commands","menus"]},
        "contributes":{
           "views":[{"id":"org.example.apps.result","location":"panel","title":"Output"}],
           "commands":[{"id":"org.example.apps.run","title":"Run","icon":{"kind":"theme","name":"gear"}},{"id":"org.example.apps.alt","title":"Alternate"}],
           "keybindings":[{"command":"org.example.apps.run","key":"Ctrl+L"}],
           "menus":[
              {"location":"application","title":"Unavailable","icon":{"kind":"package","light":"chip.png"},"command":"org.example.apps.run","group":"b","order":1,"enablement":"false"},
              {"location":"application","title":"Inspect","command":"org.example.apps.run","alt":"org.example.apps.alt","group":"a","order":2,"checked":"true","when":"netcatty.surface == 'application'"},
              {"location":"application","title":"Hidden","command":"org.example.apps.run","when":"false"},
              {"location":"commandPalette","title":"Other menu","command":"org.example.apps.run"}
           ]
        }
    });
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("netcatty.plugin.json", options).unwrap();
    writer.write_all(manifest.to_string().as_bytes()).unwrap();
    writer.start_file("chip.png", options).unwrap();
    writer
        .write_all(include_bytes!(
            "../../../assets/tray/tray-iconTemplate@2x.png"
        ))
        .unwrap();
    writer.start_file("index.js", options).unwrap();
    writer.write_all(br#"
export default {activate(api) {
 const viewId = "org.example.apps.result";
 let marker = "none";
 for (const suffix of ["run","alt"]) {
  api.subscriptions.add(api.commands.registerCommand("org.example.apps."+suffix, async (args,invocation)=>{
   marker=args===undefined && invocation.source==="application-menu" && invocation.context["netcatty.surface"]==="application" ? suffix : "bad invocation";
   return await api.views.open({viewId});
  }));
 }
 api.subscriptions.add(api.views.onDidReceiveMessage(viewId,m=>{
   if(m.kind==="host-ui.open")api.views.postMessage(viewId,{kind:"host-ui.v2.update",instanceId:m.instanceId,sequence:1,
     ops:[{op:"insert",parentId:"~",index:0,node:{id:"marker",kind:"text",text:marker}}]});
 }));
}};
"#).unwrap();
    writer.finish().unwrap();
}

pub fn cycles() -> usize {
    std::env::var("NETCATTY_COMMAND_CYCLES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1)
        .max(1)
}
