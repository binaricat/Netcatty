//! The website icon belongs to the current host and origin, not the saved
//! bookmark. Never include it in the shared or synced custom image.
use super::*;
use crate::chrome::side_panel::state::{BookmarkSites, HostBrowserPanelState};
use netcatty_domain::{storage::FileVaultStore, BrowserBookmark};

pub(super) fn tile(bookmark: &BrowserBookmark, icon: Option<&icons::SiteIcon>) -> Tile {
    let mut tile = Tile::from(bookmark);
    if bookmark.icon_mode == Some(BrowserBookmarkIconMode::Custom) {
        return tile;
    }
    if let Some(icon) = icon {
        tile.site_icon_color = Some(icon.color.clone());
        tile.site_icon_data_url.clone_from(&icon.data_url);
        tile.custom_image.clone_from(&icon.data_url);
        if !icon.glyph.is_empty() {
            tile.site_icon_glyph = Some(icon.glyph.clone());
            tile.glyph.clone_from(&icon.glyph);
        }
    }
    tile
}

pub(super) fn fill_draft(panel: &mut HostBrowserPanelState, url: &str) {
    let Some(icon) = panel.site_icon(url).cloned() else {
        return;
    };
    let draft = &mut panel.bookmark_icon;
    draft.site_icon_data_url = icon.data_url;
    draft.site_icon_glyph = (!icon.glyph.is_empty()).then_some(icon.glyph);
    draft.site_icon_color = Some(icon.color);
}

impl NetcattyShell {
    pub(super) fn refresh_browser_bookmark_sites(
        &mut self,
        owner: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let panel = &mut self.side_panel_state.browser;
        let (Some(vault), Some(host)) = (self.vault_runtime.as_ref(), owner) else {
            panel.bookmark_sites = None;
            return;
        };
        let root = vault.root_dir();
        let epoch = site_editor::epoch(cx);
        if panel
            .bookmark_sites
            .as_ref()
            .is_some_and(|s| s.host == host && s.root == root && s.epoch == epoch)
        {
            return;
        }
        let root = root.to_owned();
        let host = host.to_owned();
        let request = uuid::Uuid::new_v4();
        let icons = panel
            .bookmark_sites
            .take()
            .filter(|old| old.root == root && old.host == host)
            .map(|old| old.icons)
            .unwrap_or_default();
        panel.bookmark_sites = Some(BookmarkSites {
            request,
            root: root.clone(),
            host: host.clone(),
            icons,
            epoch,
        });
        cx.spawn(async move |this, cx| {
            let icons = cx
                .background_executor()
                .spawn(async move { FileVaultStore::browser_site_icons(&root, &host) })
                .await;
            let _ = this.update(cx, |shell, cx| {
                // The requesting panel may have been parked during a tab
                // switch. Populate that panel rather than the new host.
                let Some(panel) = std::iter::once(&mut shell.side_panel_state.browser)
                    .chain(shell.host_browsers.parked.values_mut().map(|(p, _)| p))
                    .find(|p| {
                        p.bookmark_sites
                            .as_ref()
                            .is_some_and(|s| s.request == request)
                    })
                else {
                    return;
                };
                let Some(cache) = panel.bookmark_sites.as_mut() else {
                    return;
                };
                cache.icons = icons.into();
                cache.request = uuid::Uuid::new_v4();
                if panel.add_bookmark_open {
                    if let Some(url) = panel
                        .editing_bookmark
                        .as_ref()
                        .and_then(|id| panel.bookmarks.iter().find(|b| &b.id == id))
                        .map(|b| b.url.clone())
                    {
                        let draft = &mut panel.bookmark_icon;
                        draft.site_icon_data_url = None;
                        draft.site_icon_glyph = None;
                        draft.site_icon_color = None;
                        fill_draft(panel, &url);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
