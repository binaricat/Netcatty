use gpui_kit::{App, Global, WindowId};
use std::collections::HashMap;

/// App-context lookups explicitly select an owning window, including when it is in the background.
#[derive(Default)]
pub(crate) struct WindowState<T>(HashMap<WindowId, T>);

impl<T: 'static> Global for WindowState<T> {}

impl<T: Default + 'static> WindowState<T> {
    pub(crate) fn init(cx: &mut App) {
        if !cx.has_global::<Self>() {
            cx.set_global(Self::default());
            cx.on_window_closed(|cx, id| {
                cx.global_mut::<Self>().0.remove(&id);
            })
            .detach();
        }
    }

    pub(crate) fn get(owner: WindowId, cx: &App) -> Option<&T> {
        cx.try_global::<Self>()?.0.get(&owner)
    }

    pub(crate) fn get_existing_mut(owner: WindowId, cx: &mut App) -> Option<&mut T> {
        if !cx.has_global::<Self>() {
            return None;
        }
        cx.global_mut::<Self>().0.get_mut(&owner)
    }

    pub(crate) fn get_mut(owner: WindowId, cx: &mut App) -> &mut T {
        Self::init(cx);
        cx.global_mut::<Self>().0.entry(owner).or_default()
    }
}
