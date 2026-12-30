//! One foreground contribution, backed by persistent work tabs or a transient
//! aside, panel or dialog. Mounts share the same worker and eviction policy.
use super::*;
use gpui_kit::{FocusHandle, WeakFocusHandle};
use netcatty_transport::plugin_host::PluginRequest;
use serde_json::Value;

type View = HostViewContribution;
pub(crate) const PREFIX: &str = "plugin-view:";

#[derive(Default)]
pub(super) struct Catalog {
    views: Vec<View>,
    palette: Vec<View>,
    open: Vec<Slot>,
    selected: Option<String>,
}

struct Slot {
    key: String,
    view: View,
    palette: bool,
    focus: FocusHandle,
    previous: Option<WeakFocusHandle>,
    autofocus: bool,
}

impl Catalog {
    pub(super) fn update(&mut self, views: &[View], palette: Vec<View>) {
        self.views = views.iter().filter(|v| supported(v)).cloned().collect();
        self.palette = palette;
        self.open.retain_mut(|slot| {
            let views = if slot.palette {
                &self.palette
            } else {
                &self.views
            };
            let Some(new) = views.iter().find(|v| {
                v.plugin_id == slot.view.plugin_id
                    && v.version == slot.view.version
                    && v.view_id == slot.view.view_id
                    && v.location == slot.view.location
            }) else {
                return false;
            };
            if new != &slot.view {
                slot.view = new.clone();
            }
            true
        });
        self.prune_selected();
    }
    fn prune_selected(&mut self) {
        if self.selected.as_ref().is_some_and(|id| !self.contains(id)) {
            self.selected = None;
        }
    }
    pub(super) fn invalidate(&mut self, plugin: Option<&str>) {
        self.open
            .retain(|s| plugin.is_some_and(|id| s.view.plugin_id != id));
        self.prune_selected();
    }
    pub(super) fn contains(&self, key: &str) -> bool {
        self.open.iter().any(|s| s.key == key)
    }
    pub(super) fn active_key(&self) -> Option<&str> {
        self.open
            .iter()
            .find(|s| s.view.location != "tab")
            .map(|s| s.key.as_str())
            .or(self.selected.as_deref())
    }
}

fn supported(v: &View) -> bool {
    matches!(v.location.as_str(), "aside" | "modal" | "panel" | "tab")
}
fn catalog(cx: &App) -> Option<&Catalog> {
    cx.try_global::<HostViewRegistry>()
        .filter(|r| !r.locked)
        .map(|r| &r.overlay)
}
pub(crate) fn palette(cx: &App) -> &[View] {
    catalog(cx).map_or(&[], |c| &c.palette)
}
pub(crate) fn contributions(cx: &App) -> &[View] {
    catalog(cx).map_or(&[], |c| &c.views)
}
pub(crate) fn active_key(cx: &App) -> Option<&str> {
    catalog(cx)?.active_key()
}
pub(crate) fn tab<'a>(key: &str, cx: &'a App) -> Option<&'a View> {
    catalog(cx)?
        .open
        .iter()
        .find(|s| s.key == key && s.view.location == "tab")
        .map(|s| &s.view)
}
pub(crate) fn sync_tabs(ids: &mut Vec<String>, selected: &str, cx: &mut App) {
    if !cx.has_global::<HostViewRegistry>() {
        return;
    }
    let c = &mut cx.global_mut::<HostViewRegistry>().overlay;
    let tabs = || {
        c.open
            .iter()
            .filter(|s| s.view.location == "tab")
            .map(|s| &s.key)
    };
    if !ids.iter().eq(tabs()) {
        ids.clear();
        ids.extend(tabs().cloned());
    }
    if ids.iter().any(|id| id == selected) {
        if c.selected.as_deref() != Some(selected) {
            c.selected = Some(selected.into());
        }
    } else {
        c.selected = None;
    }
}

pub(crate) fn close(key: &str, cx: &mut App) -> Option<FocusHandle> {
    let r = cx.global_mut::<HostViewRegistry>();
    let index = r.overlay.open.iter().position(|s| s.key == key)?;
    let slot = r.overlay.open.remove(index);
    r.overlay.prune_selected();
    r.views.remove(key);
    cx.refresh_windows();
    slot.previous.and_then(|h| h.upgrade())
}

pub(crate) fn open(
    plugin: &str,
    id: &str,
    from_palette: bool,
    params: Option<Value>,
    reply: Option<PluginRequest>,
    w: &mut gpui_kit::Window,
    cx: &mut App,
) -> Option<String> {
    let list = if from_palette {
        palette(cx)
    } else {
        contributions(cx)
    };
    let view = list
        .iter()
        .find(|v| v.plugin_id == plugin && v.view_id == id && supported(v))?
        .clone();
    if reply.as_ref().is_some_and(|req| {
        req.plugin_id != plugin || req.version != view.version || req.cancellation.is_cancelled()
    }) {
        return None;
    }
    let key = format!("{PREFIX}{plugin}:{id}");
    let transient = catalog(cx)?
        .open
        .iter()
        .find(|s| s.view.location != "tab" && s.key != key)
        .map(|s| s.key.clone());
    if let Some(old) = transient {
        close(&old, cx);
    }
    let previous = w.focused(cx).map(|h| h.downgrade());
    let focus = cx.focus_handle();
    let c = &mut cx.global_mut::<HostViewRegistry>().overlay;
    if !c.contains(&key) {
        c.open.push(Slot {
            key: key.clone(),
            view,
            palette: from_palette,
            focus,
            previous,
            autofocus: true,
        });
    }
    let slot = c.open.iter_mut().find(|s| s.key == key)?;
    slot.palette = from_palette;
    let location = slot.view.location.clone();
    slot.autofocus = true;
    if slot.view.location == "tab" {
        c.selected = Some(key.clone());
    }
    ensure(plugin, id, &key, cx);
    if let Some(reply) = reply {
        activate(&key, location, params, reply, cx);
    }
    cx.refresh_windows();
    Some(key)
}

fn ensure(plugin: &str, id: &str, key: &str, cx: &mut App) {
    if !cx.global::<HostViewRegistry>().views.contains_key(key) {
        ensure_slot(
            plugin,
            id,
            key.into(),
            uuid::Uuid::new_v4().to_string(),
            None,
            json!({}),
            cx,
        );
    }
}

pub(crate) fn foreground(is_tab: bool, cx: &mut App) -> Option<(String, View, FocusHandle, bool)> {
    let key = active_key(cx)?.to_owned();
    let slot = cx
        .global_mut::<HostViewRegistry>()
        .overlay
        .open
        .iter_mut()
        .find(|s| s.key == key && (s.view.location == "tab") == is_tab)?;
    let view = slot.view.clone();
    let focus = slot.focus.clone();
    let autofocus = std::mem::take(&mut slot.autofocus);
    ensure(&view.plugin_id, &view.view_id, &key, cx);
    Some((key, view, focus, autofocus))
}
