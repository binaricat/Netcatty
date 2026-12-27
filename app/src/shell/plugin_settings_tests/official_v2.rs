//! Explicit online smoke. Use only temporary profiles, never the user's installation.
use super::*;
use crate::chrome::vault::sidebar::VaultNavSidebarPrefs;
use crate::runtime::plugin_host_views as views;
use netcatty_domain::plugin_market::DISTRIBUTION_ORIGIN;
use netcatty_transport::plugin_host::download::{self, RemoteCatalogSource};
use netcatty_transport::traits::PluginHostService;
use std::sync::{Arc, atomic::AtomicU8};

#[::core::prelude::v1::test]
#[ignore = "requires the live GPUI marketplace"]
fn live_official_v2_workbenches() {
    workbenches(false);
}

#[::core::prelude::v1::test]
#[ignore = "requires the live GPUI marketplace"]
fn live_github_v2_workbenches() {
    workbenches(true);
}

fn workbenches(via_github: bool) {
    for (name, version) in [("database", "0.4.0"), ("monitor", "0.3.1")] {
        let root = tempfile::tempdir().unwrap();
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
        let id = format!("com.binaricat.netcatty-{name}");
        runtime.block_on(async {
            let installed = if via_github {
                let url = format!("https://github.com/binaricat/netcatty-{name}-plugin");
                let preview = download::prepare_github_install_review(
                    &url,
                    root.path().to_owned(),
                    Arc::new(AtomicU8::new(0)),
                )
                .await
                .unwrap();
                assert!(preview.official_catalog);
                assert_eq!(preview.manifest.version, version);
                assert!(host.list_installed().await.unwrap().is_empty());
                host.install_reviewed_github_package(&preview)
                    .await
                    .unwrap()
            } else {
                let result = download::fetch_remote_catalog("", true).await;
                assert!(
                    matches!(result.source, RemoteCatalogSource::Registry),
                    "{:?}",
                    result.error
                );
                let entry = result.entries.iter().find(|e| e.id == id).unwrap();
                assert_eq!(entry.version, version);
                let asset = entry.artifact.as_ref().unwrap();
                assert_eq!(
                    asset.url,
                    format!("{DISTRIBUTION_ORIGIN}/assets/{}.ncpkg", asset.sha256)
                );
                let path = root.path().join(format!("{name}.ncpkg"));
                download::download_package_file(
                    asset.url.clone(),
                    path.clone(),
                    0,
                    Some(asset.sha256.clone()),
                    true,
                    Some(DISTRIBUTION_ORIGIN.into()),
                    Arc::new(AtomicU8::new(0)),
                )
                .await
                .unwrap();
                host.install_ncpkg(&path).await.unwrap()
            };
            if via_github {
                assert_eq!(installed.extras["installSource"]["kind"], "official");
            }
            assert_eq!(installed.id, id);
            assert_eq!(installed.version, version);
            host.set_enabled(&id, true).await.unwrap();
        });
        if name == "monitor" {
            for perm in ["storage", "ui.interact"] {
                let policy = host.permission_snapshot(&id, version).unwrap();
                host.set_permission_mode(&id, perm, "allow", &policy.policy_revision)
                    .unwrap();
            }
        }
        ui.update(|_, cx| views::sync_vault_pages(cx));
        wait_for(&mut ui, |ui| {
            ui.read(|cx| !cx.global::<VaultNavSidebarPrefs>().plugin_pages.is_empty())
        });
        let view = ui.update(|w, cx| {
            shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx));
            let prefs = cx.global_mut::<VaultNavSidebarPrefs>();
            let page = prefs.plugin_pages[0].clone();
            prefs.selected_plugin_nav_id = Some(page.nav_id);
            cx.refresh_windows();
            page.plugin_view_id
        });
        wait_for(&mut ui, |ui| {
            ui.read(|cx| views::semantic_state(&view, cx).is_some())
        });
        if name == "monitor" {
            wait_for(&mut ui, |ui| {
                ui.debug_bounds("plugin-button-New Panel").is_some()
            });
            click(&mut ui, "plugin-button-New Panel");
            wait_for(&mut ui, |ui| {
                ui.debug_bounds("plugin-button-Save").is_some()
            });
        } else {
            wait_for(&mut ui, |ui| {
                ui.read(|cx| {
                    views::active_sidebar_tools(cx)
                        .and_then(|(_, tools)| tools.snapshot())
                        .is_some_and(|s| s.tools.len() == 7)
                })
            });
            click(&mut ui, "top-tabs-ai");
            assert!(ui.debug_bounds("ai-composer-shell").is_some());
        }
        runtime.block_on(host.set_enabled(&id, false)).unwrap();
        ui.update(|_, cx| views::sync_vault_pages(cx));
        wait_for(&mut ui, |ui| {
            ui.read(|cx| views::semantic_state(&view, cx).is_none())
        });
        close_plugin_window(app, shell, ui);
        eprintln!("{name} {version} installed, opened and closed");
    }
}
