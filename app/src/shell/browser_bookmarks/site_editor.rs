use super::*;
#[cfg(any(test, target_os = "macos"))]
use crate::chrome::side_panel::state::BrowserRouteStatus;
use crate::chrome::side_panel::{
    state::{BookmarkIconDraft, SiteIconEditor},
    tools::BROWSER_SITE_GLYPH_KEY,
};
use netcatty_domain::{browser_bookmarks::icons::SiteIcon, storage::FileVaultStore};

// Different windows may display the same host. Queue writes in user action order
// and invalidate cached snapshots after each committed change.
#[derive(Default)]
struct IconWrites {
    tail: Option<Task<()>>,
    epoch: u64,
}
impl Global for IconWrites {}

pub(super) fn epoch(cx: &mut App) -> u64 {
    cx.default_global::<IconWrites>().epoch
}

// A small compressed file can still decode to a huge bitmap. Validate page
// assets on the worker before they can be persisted or handed to GPUI.
fn readable_favicon(data: &str) -> bool {
    use base64::{engine::general_purpose::STANDARD, Engine};
    if !icons::valid_image(data) {
        return false;
    }
    let Some((_, raw)) = data.split_once(',') else {
        return false;
    };
    let Ok(bytes) = STANDARD.decode(raw) else {
        return false;
    };
    let Ok(mut reader) = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()
    else {
        return false;
    };
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(32 << 20);
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    reader.limits(limits);
    reader.decode().is_ok()
}

enum Change {
    Save(uuid::Uuid),
    Reset(String),
    #[cfg(any(test, target_os = "macos"))]
    Page,
}

impl NetcattyShell {
    pub(in crate::shell) fn handle_site_icon_action(
        &mut self,
        action: &SidePanelAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use SidePanelAction::*;
        match action {
            BrowserEditSiteIcon(id) | BrowserResetSiteIcon(id) => {
                let panel = &mut self.side_panel_state.browser;
                panel.site_icon_menu = None;
                cx.notify();
                let Some(tab) = panel.tabs.iter().find(|tab| &tab.id == id) else {
                    return true;
                };
                let url = tab.url.clone();
                if icons::origin(&url).is_none() {
                    return true;
                }
                if matches!(action, BrowserResetSiteIcon(_)) {
                    self.persist_site_icon(url, None, Change::Reset(id.clone()), cx);
                    return true;
                }
                let existing = panel.site_icon(&url);
                let image = existing.and_then(|icon| icon.data_url.clone());
                let color = existing.map_or("#247969", |icon| &icon.color).to_owned();
                let glyph = existing.map_or("", |icon| icon.glyph.as_str()).to_owned();
                let mode = if image.is_some() {
                    BookmarkIconChoice::Image
                } else {
                    BookmarkIconChoice::Text
                };
                panel.site_icon_editor = Some(SiteIconEditor {
                    tab_id: id.clone(),
                    url,
                    saving: false,
                    draft: BookmarkIconDraft {
                        mode,
                        image,
                        color,
                        ..Default::default()
                    },
                });
                UiInputRegistry::ensure(BROWSER_SITE_GLYPH_KEY, "", "A", window, cx).update(
                    cx,
                    |input, cx| {
                        input.set_validator(|value, _| value.encode_utf16().count() <= 4, cx);
                        input.set_value(glyph, window, cx);
                    },
                );
            }
            BrowserSaveSiteIcon => {
                let panel = &mut self.side_panel_state.browser;
                let Some(editor) = panel.site_icon_editor.as_mut() else {
                    return true;
                };
                if editor.saving || editor.draft.busy {
                    return true;
                }
                if !panel.tabs.iter().any(|t| {
                    t.id == editor.tab_id && icons::origin(&t.url) == icons::origin(&editor.url)
                }) {
                    panel.site_icon_editor = None;
                    cx.notify();
                    return true;
                }
                let mut icon = SiteIcon {
                    mode: "custom".into(),
                    color: editor.draft.color.clone(),
                    ..Default::default()
                };
                match editor.draft.mode {
                    BookmarkIconChoice::Text => {
                        let glyph = UiInputRegistry::value(
                            window.window_handle().window_id(),
                            BROWSER_SITE_GLYPH_KEY,
                            cx,
                        );
                        icon.glyph = icons::glyph(&glyph);
                        if icon.glyph.is_empty() {
                            return true;
                        }
                    }
                    BookmarkIconChoice::Image if editor.draft.image.is_some() => {
                        icon.data_url = editor.draft.image.clone()
                    }
                    _ => return true,
                }
                let url = editor.url.clone();
                editor.draft.error = None;
                editor.saving = true;
                let revision = editor.draft.revision;
                self.persist_site_icon(url, Some(icon), Change::Save(revision), cx);
                cx.notify();
            }
            BrowserBookmarkIconMode(_)
            | BrowserBookmarkColor(_)
            | BrowserChooseBookmarkImage
            | BrowserDropBookmarkImage(_)
            | BrowserRemoveBookmarkImage
                if self
                    .side_panel_state
                    .browser
                    .site_icon_editor
                    .as_ref()
                    .is_some_and(|e| e.saving) => {}
            _ => return false,
        }
        true
    }

    #[cfg(any(test, target_os = "macos"))]
    pub(in crate::shell) fn accept_browser_favicon(
        &mut self,
        image: String,
        cx: &mut Context<Self>,
    ) {
        let panel = &self.side_panel_state.browser;
        if panel.route != BrowserRouteStatus::Connected
            || icons::origin(&panel.url).is_none()
            || image.len() > 92_000
            || panel
                .site_icon(&panel.url)
                .is_some_and(|i| i.mode == "custom" || i.data_url.as_deref() == Some(&image))
        {
            return;
        }
        let icon = SiteIcon {
            mode: "auto".into(),
            color: "#247969".into(),
            data_url: Some(image),
            ..Default::default()
        };
        self.persist_site_icon(panel.url.clone(), Some(icon), Change::Page, cx);
    }

    fn persist_site_icon(
        &mut self,
        url: String,
        icon: Option<SiteIcon>,
        change: Change,
        cx: &mut Context<Self>,
    ) {
        let Some((host, vault)) = self
            .browser_bookmark_owner(cx)
            .zip(self.vault_runtime.as_ref())
            .filter(|(host, _)| {
                self.side_panel_state.browser.bookmark_owner.as_ref() == Some(host)
            })
        else {
            self.side_panel_state.browser.site_icon_editor = None;
            cx.notify();
            return;
        };
        let root = vault.root_dir().to_owned();
        let previous = cx.default_global::<IconWrites>().tail.take();
        let task = cx.spawn(async move |this, cx| {
            if let Some(previous) = previous {
                previous.await;
            }
            let write_host = host.clone();
            let write_url = url.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    if icon.as_ref().is_some_and(|value| {
                        value.mode == "auto"
                            && !value.data_url.as_deref().is_some_and(readable_favicon)
                    }) {
                        return Err(DomainError::Validation("Invalid website icon".into()));
                    }
                    FileVaultStore::set_browser_site_icon(&root, &write_host, &write_url, icon)
                })
                .await;
            if result.is_ok() {
                let _ = cx.update(|cx| {
                    cx.default_global::<IconWrites>().epoch += 1;
                    cx.refresh_windows();
                });
            }
            let _ = this.update(cx, |shell, cx| {
                let panel = &mut shell.side_panel_state.browser;
                if panel.bookmark_owner.as_ref() != Some(&host) {
                    return;
                }
                // Apply the committed entry before WebKit can deliver the
                // freshly requested icon. Ignore any older in-flight read.
                if let (Ok(icon), Some(cache), Some(origin)) =
                    (&result, panel.bookmark_sites.as_mut(), icons::origin(&url))
                {
                    cache.request = uuid::Uuid::new_v4();
                    let entries = std::sync::Arc::make_mut(&mut cache.icons);
                    if let Some(icon) = icon {
                        entries.insert(origin, icon.clone());
                    } else {
                        entries.remove(&origin);
                    }
                }
                match change {
                    #[cfg(any(test, target_os = "macos"))]
                    Change::Page => {}
                    Change::Save(revision) => {
                        let Some(editor) = panel
                            .site_icon_editor
                            .as_mut()
                            .filter(|editor| editor.draft.revision == revision)
                        else {
                            return;
                        };
                        match result {
                            Ok(_) => panel.site_icon_editor = None,
                            Err(e) => {
                                editor.saving = false;
                                editor.draft.error = Some(e.to_string());
                            }
                        }
                    }
                    Change::Reset(id) => match result {
                        Ok(_)
                            if panel.tabs.iter().any(|tab| {
                                tab.id == id && icons::origin(&tab.url) == icons::origin(&url)
                            }) =>
                        {
                            shell.refresh_tab_favicon(&id)
                        }
                        Err(e) => panel.status_notice = Some(e.to_string()),
                        _ => {}
                    },
                }
                cx.notify();
            });
        });
        cx.default_global::<IconWrites>().tail = Some(task);
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests;
