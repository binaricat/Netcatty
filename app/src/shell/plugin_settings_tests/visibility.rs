//! Build scripts/plugin-baseline/visibility with the SDK source build.mjs and
//! pass the resulting .ncpkg as NETCATTY_TEST_VISIBILITY. No network or data.
use super::*;
use crate::chrome::plugins::remote_surface::HostDrawnPageStatus;
use crate::chrome::vault::sidebar::VaultNavSidebarPrefs;
use crate::runtime::plugin_host_views as views;
use netcatty_domain::plugin_semantic::SemanticView;
use netcatty_transport::traits::PluginHostService;
use std::sync::Arc;

const A: &str = "com.example.schedule.a";
const B: &str = "com.example.schedule.b";

fn clock(ui: &VisualTestContext, id: &str) -> Option<[u32; 4]> {
    fn read(tree: &SemanticView, id: &str) -> Option<[u32; 4]> {
        let n = tree.node(id)?;
        if n.text.contains('|') {
            let counts: Vec<u32> = n.text.split('|').map(|v| v.parse().unwrap()).collect();
            return Some(counts.try_into().unwrap());
        }
        n.children.iter().find_map(|child| read(tree, child))
    }
    ui.read(|cx| {
        if let HostDrawnPageStatus::Error(e) = views::render_state(id, cx) {
            panic!("{id}: {e}")
        }
        let tree = views::semantic_state(id, cx)?;
        tree.roots().iter().find_map(|n| read(&tree, n))
    })
}

#[::core::prelude::v1::test]
#[ignore = "requires the packed SDK visibility example"]
fn explicit_refresh_pauses_per_page_while_alarms_and_drafts_progress() {
    let root = tempfile::tempdir().unwrap();
    let package = std::env::var("NETCATTY_TEST_VISIBILITY").unwrap();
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
    let plugin = runtime
        .block_on(host.install_ncpkg(std::path::Path::new(&package)))
        .unwrap();
    runtime
        .block_on(host.set_enabled(&plugin.id, true))
        .unwrap();
    ui.update(|w, cx| {
        views::sync_vault_pages(cx);
        shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx));
    });
    wait_for(&mut ui, |ui| {
        ui.read(|cx| cx.global::<VaultNavSidebarPrefs>().plugin_pages.len() == 2)
    });
    let select = |ui: &mut VisualTestContext, id: &str| {
        let prior = clock(ui, id);
        ui.update(|_, cx| {
            let prefs = cx.global_mut::<VaultNavSidebarPrefs>();
            let page = prefs
                .plugin_pages
                .iter()
                .find(|p| p.plugin_view_id == id)
                .unwrap();
            prefs.selected_plugin_nav_id = Some(page.nav_id.clone());
            cx.refresh_windows();
        });
        wait_for(ui, |ui| {
            clock(ui, id).is_some_and(|c| c[0] == 1 && c[1] > prior.map_or(1, |before| before[1]))
        });
        if let Some(before) = prior {
            // Read the hidden interval at resume. The shell no longer
            // receives a new snapshot for each background alarm tick.
            let after = clock(ui, id).unwrap();
            eprintln!("{id} parked {before:?} -> resumed {after:?}");
            assert!(after[2] >= before[2] + 4, "alarm stopped while hidden");
            assert_eq!(after[3], 1, "draft not saved");
            // One immediate refresh on resume. Allow one timer tick if
            // the test platform delivered the next frame in the same turn.
            assert!(after[1] <= before[1] + 2, "page refreshed while hidden");
        }
    };
    select(&mut ui, A);
    for (show, hide) in [(B, A), (A, B), (B, A), (A, B)] {
        select(&mut ui, show);
        let active = clock(&ui, show).unwrap();
        // Drain any in-flight snapshot from the previous foreground page.
        wait_for(&mut ui, |ui| clock(ui, show).unwrap()[1] > active[1]);
        let parked = ui.read(|cx| Arc::downgrade(&views::semantic_state(hide, cx).unwrap()));
        wait_for(&mut ui, |ui| clock(ui, show).unwrap()[1] >= active[1] + 7);
        assert!(parked.upgrade().is_some(), "hidden page redrew");
    }
    select(&mut ui, B);
    let refs = ui.read(|cx| {
        [A, B].map(|id| {
            (
                views::mount(id, cx),
                Arc::downgrade(&views::semantic_state(id, cx).unwrap()),
            )
        })
    });
    runtime
        .block_on(host.set_enabled(&plugin.id, false))
        .unwrap();
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait_for(&mut ui, |_| {
        refs.iter()
            .all(|(owner, tree)| owner.upgrade().is_none() && tree.upgrade().is_none())
    });
    app.quit();
}
