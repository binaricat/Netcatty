//! Measure the mounted page rather than the outer window (sidebar excluded).
use super::*;
use crate::chrome::plugins::remote_surface::HostDrawnPageStatus;
use crate::chrome::vault::sidebar::VaultNavSidebarPrefs;
use crate::runtime::plugin_host_views as views;
use crate::theme::ThemeModePreference;
use netcatty_transport::traits::PluginHostService;
use std::io::Write;

fn probe(path: &std::path::Path) {
    let manifest = serde_json::json!({
        "manifestVersion":1,"id":"com.example.dimensions","name":"dimensions","publisher":"example",
        "version":"1.0.0","displayName":"Dimensions","main":{"browser":"index.js"},
        "engines":{"api":">=0.2.0 <0.3.0","netcatty":">=0.0.0"},
        "features":{"required":["views.host-drawn","views.vault-pages"],"optional":["views.viewport"]},
        "activationEvents":["onView:com.example.dimensions.page"],"permissions":{"required":["views"]},
        "contributes":{"views":[{"id":"com.example.dimensions.page","title":"Dimensions","location":"vault-page"}]}
    });
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("netcatty.plugin.json", options).unwrap();
    writer.write_all(manifest.to_string().as_bytes()).unwrap();
    writer.start_file("index.js", options).unwrap();
    writer
        .write_all(
            br#"
export default {activate(api) {
  const view="com.example.dimensions.page";
  let instanceId, sequence=0, size="";
  function paint() {
    if (!instanceId) return;
    const env=api.environment;
    const text=size+" "+env.theme+" "+env.themeTokens["--accent"];
    const op=sequence ? {op:"setText",nodeId:"t",text}
        : {op:"insert",parentId:"~",index:0,node:{id:"t",kind:"text",text}};
    api.views.postMessage(view,{kind:"host-ui.v2.update",instanceId,sequence:++sequence,ops:[op]});
  }
  api.subscriptions.add(api.environment.onDidChange(paint));
  api.subscriptions.add(api.views.onDidReceiveMessage(view,m=>{
    if (m.kind==="host-ui.open") instanceId=m.instanceId;
    if (m.kind==="host-ui.viewport") size=m.width+"x"+m.height;
    if (m.kind==="host-ui.close") instanceId=null;
    paint();
  }));
}};
"#,
        )
        .unwrap();
    writer.finish().unwrap();
}

#[::core::prelude::v1::test]
fn viewport_tracks_content_bounds_and_live_palette() {
    let root = tempfile::tempdir().unwrap();
    let package = root.path().join("probe.ncpkg");
    probe(&package);
    let (app, shell, mut ui) = window(root.path());
    let (host, runtime) = ui.read(|cx| {
        let profile = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
        (
            views::controller(Some(profile), cx)
                .unwrap()
                .plugin_host_service(),
            TokioRuntime::handle(cx),
        )
    });
    let plugin = runtime.block_on(host.install_ncpkg(&package)).unwrap();
    runtime
        .block_on(host.set_enabled(&plugin.id, true))
        .unwrap();
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait_for(&mut ui, |ui| {
        ui.read(|cx| !cx.global::<VaultNavSidebarPrefs>().plugin_pages.is_empty())
    });
    let id = ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx));
        let prefs = cx.global_mut::<VaultNavSidebarPrefs>();
        let page = prefs.plugin_pages[0].clone();
        prefs.selected_plugin_nav_id = Some(page.nav_id);
        cx.refresh_windows();
        page.plugin_view_id
    });
    for (width, mode, name) in [
        (1200., ThemeModePreference::Light, "light"),
        (900., ThemeModePreference::Light, "light"),
        (900., ThemeModePreference::Dark, "dark"),
    ] {
        ui.simulate_resize(gpui_kit::size(px(width), px(760.)));
        ui.update(|_, cx| {
            shell
                .read(cx)
                .appearance
                .clone()
                .update(cx, |s, cx| s.set_theme_mode(mode, cx))
        });
        wait_for(&mut ui, |ui| {
            let Some(bounds) = ui.debug_bounds("plugin-vault-page") else {
                return false;
            };
            assert!(bounds.size.width < px(width));
            let prefix = format!(
                "{}x{} {name} ",
                bounds.size.width.as_f32().round(),
                bounds.size.height.as_f32().round()
            );
            ui.read(|cx| {
                if let HostDrawnPageStatus::Error(e) = views::render_state(&id, cx) {
                    panic!("{e}");
                }
                views::semantic_state(&id, cx)
                    .and_then(|v| v.node("t").map(|t| t.text.clone()))
                    .is_some_and(|text| text.starts_with(&prefix) && text.ends_with('%'))
            })
        });
    }
    let owner = ui.read(|cx| views::mount(&id, cx));
    runtime
        .block_on(host.set_enabled(&plugin.id, false))
        .unwrap();
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait_for(&mut ui, |_| owner.upgrade().is_none());
    app.quit();
}
