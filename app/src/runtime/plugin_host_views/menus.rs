//! Menu results depend on the active host / pane and the current declaration
//! snapshot. No per-frame package inspection or guest code on the render path.
use super::{HostCommandContribution, HostViewRegistry};
use gpui_kit::*;
use netcatty_transport::plugin_host::HostMenus;
use serde_json::Value;
use std::{cell::RefCell, collections::VecDeque, sync::Arc};

#[derive(Default)]
pub(super) struct Catalog {
    declarations: HostMenus,
    terminal: bool,
    recent: RefCell<VecDeque<(Value, Vec<HostCommandContribution>)>>,
    images: RefCell<VecDeque<(String, bool, Arc<Image>)>>,
}

impl Catalog {
    pub(super) fn update(&mut self, declarations: HostMenus) {
        self.terminal = declarations.has_terminal_menus();
        self.declarations = declarations;
        self.recent.get_mut().clear();
        self.images.get_mut().clear();
    }

    pub(super) fn remove(&mut self, plugin: &str) {
        self.declarations.remove(plugin);
        self.terminal = self.declarations.has_terminal_menus();
        self.recent.get_mut().clear();
        self.images.get_mut().clear();
    }
}

pub(crate) fn has_terminal_menus(cx: &App) -> bool {
    cx.try_global::<HostViewRegistry>()
        .is_some_and(|registry| !registry.locked && registry.menus.terminal)
}

pub(crate) fn menus(cx: &App, context: &Value) -> Vec<HostCommandContribution> {
    let Some(registry) = cx.try_global::<HostViewRegistry>().filter(|r| !r.locked) else {
        return vec![];
    };
    let catalog = &registry.menus;
    if catalog.declarations.is_empty() {
        return vec![];
    }
    let mut cache = catalog.recent.borrow_mut();
    if let Some((_, items)) = cache.iter().find(|(key, _)| key == context) {
        return items.clone();
    }
    let result = catalog.declarations.resolve(context);
    // Bound both the number of remembered panes and the rows per pane.
    if result.len() <= 128 {
        cache.truncate(15);
        cache.push_front((context.clone(), result.clone()));
    }
    result
}

pub(crate) fn menu_icon(
    cx: &App,
    item: &HostCommandContribution,
    size: f32,
    color: Hsla,
) -> AnyElement {
    if let Some(r) = cx.try_global::<HostViewRegistry>().filter(|r| !r.locked) {
        let dark = r
            .environment
            .as_ref()
            .is_some_and(|env| env.palette.is_dark);
        if let Some(bytes) = item.icon_png(dark) {
            let mut images = r.menus.images.borrow_mut();
            // Reuse the shared preview lifecycle. Only small compressed
            // sources stay here. Last unmount releases both decoded pixels
            // and the atlas entry, even if the declaration is still enabled.
            let image = images
                .iter()
                .find(|(key, mode, _)| *key == item.menu_id && *mode == dark)
                .map(|(_, _, img)| img.clone())
                .unwrap_or_else(|| {
                    let image = Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec()));
                    images.truncate(127);
                    images.push_front((item.menu_id.clone(), dark, image.clone()));
                    image
                });
            return netcatty_ui::preview::image_preview(image)
                .size(px(size))
                .object_fit(ObjectFit::Contain)
                .into_any_element();
        }
    }
    crate::chrome::plugins::render_plugin_contribution_icon(
        (!item.icon.is_empty()).then_some(item.icon.as_str()),
        size,
        color,
    )
    .into_any_element()
}
