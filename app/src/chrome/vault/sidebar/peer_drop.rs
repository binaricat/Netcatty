use super::*;
use crate::ui_bridge::WindowState;

type Rows = WindowState<Vec<(String, Hitbox)>>;

pub(super) fn reset(owner: WindowId, cx: &mut App) {
    Rows::get_mut(owner, cx).clear();
}

pub(super) fn target(id: String) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let hit = window.insert_hitbox(bounds, HitboxBehavior::Normal);
            Rows::get_mut(window.window_handle().window_id(), cx).push((id, hit));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

pub(crate) fn row_at(
    window: &Window,
    at: Point<Pixels>,
    cx: &App,
) -> Option<(String, VaultNavDropPosition)> {
    let prefs = cx.global::<VaultNavSidebarPrefs>();
    if prefs.context_menu.is_some() || prefs.customize_open {
        return None;
    }
    let rows = Rows::get(window.window_handle().window_id(), cx)?;
    let (id, hit) = rows.iter().find(|(_, hit)| hit.is_hovered_at(at, window))?;
    let position = if at.y < hit.bounds.center().y {
        VaultNavDropPosition::Before
    } else {
        VaultNavDropPosition::After
    };
    Some((id.clone(), position))
}

pub(super) fn hover(window: &Window, at: Point<Pixels>, cx: &mut App) {
    let owner = window.window_handle().window_id();
    let prefs = cx.global::<VaultNavSidebarPrefs>();
    if prefs.customize_drag || prefs.drag_owner != Some(owner) {
        return;
    }
    let next = if Bounds::new(Point::default(), window.viewport_size()).contains(&at) {
        // Local row listeners own the indicator once the pointer returns.
        if !prefs.active_drop.as_ref().is_some_and(|d| d.window != owner) {
            return;
        }
        None
    } else {
        peer_target(window, at, cx)
    };
    if cx.global::<VaultNavSidebarPrefs>().active_drop != next {
        cx.global_mut::<VaultNavSidebarPrefs>().active_drop = next;
        cx.refresh_windows();
    }
}

// Pointer grabs send moves and mouse-up to the source. Recheck the frontmost
// destination at release even if no move arrived at the final coordinates.
pub(super) fn release(event: &MouseUpEvent, window: &mut Window, cx: &mut App) {
    let owner = window.window_handle().window_id();
    let prefs = cx.global::<VaultNavSidebarPrefs>();
    if prefs.customize_drag || prefs.drag_owner != Some(owner)
        || !cx.has_active_drag()
        || Bounds::new(Point::default(), window.viewport_size()).contains(&event.position)
    {
        return;
    }
    let Some(source) = prefs.dragged_item.clone() else { return };
    if let Some(hit) = peer_target(window, event.position, cx) {
        VaultNavSidebarPrefs::reorder_item(&source, &hit.target_id, hit.position, cx);
    } else {
        cx.global_mut::<VaultNavSidebarPrefs>().clear_drag();
        cx.refresh_windows();
    }
}

fn peer_target(window: &Window, at: Point<Pixels>, cx: &mut App) -> Option<VaultNavDropIndicator> {
    let owner = window.window_handle().window_id();
    let destination = destination(window, at)?;
    for peer in cx.windows() {
        if peer.window_id() == owner || Rows::get(peer.window_id(), cx).is_none() {
            continue;
        }
        let hit = peer.update(cx, |_, other, cx| {
            row_at(other, destination(other)?, cx)
        });
        if let Ok(Some((id, position))) = hit {
            let source = cx.global::<VaultNavSidebarPrefs>().dragged_item.as_deref()?;
            #[cfg(target_os = "linux")]
            if is_plugin_vault_nav_id(source) || is_plugin_vault_nav_id(&id) {
                return None;
            }
            return (source != id).then_some(VaultNavDropIndicator {
                window: peer.window_id(),
                target_id: id,
                position,
            });
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn destination(window: &Window, at: Point<Pixels>) -> Option<impl Fn(&Window) -> Option<Point<Pixels>>> {
    use crate::shell::tray::native_window;
    use objc2_app_kit::NSWindow;
    use objc2_foundation::{MainThreadMarker, NSPoint};
    let native = native_window(window)?;
    let screen = native.convertPointToScreen(NSPoint::new(
        f32::from(at.x) as f64,
        f32::from(window.viewport_size().height - at.y) as f64,
    ));
    let number = NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(
        screen,
        0,
        MainThreadMarker::new().unwrap(),
    );
    Some(move |other: &Window| {
        let target = native_window(other)?;
        if target.windowNumber() != number {
            return None;
        }
        let local = target.convertPointFromScreen(screen);
        Some(point(px(local.x as f32), other.viewport_size().height - px(local.y as f32)))
    })
}

#[cfg(any(target_os = "linux", test))]
mod x11 {
    use super::*;
    #[cfg(target_os = "linux")]
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    #[cfg(target_os = "linux")]
    use x11rb::{connection::Connection, protocol::xproto::ConnectionExt};

    #[cfg(target_os = "linux")]
    fn xid(window: &Window) -> Option<u32> {
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            RawWindowHandle::Xcb(handle) => Some(handle.window.get()),
            _ => None,
        }
    }

    #[cfg(target_os = "linux")]
    pub(super) fn destination(window: &Window, at: Point<Pixels>) -> Option<impl Fn(&Window) -> Option<Point<Pixels>>> {
        let source = xid(window)?;
        let x = (f32::from(at.x) * window.scale_factor()).round() as i16;
        let y = (f32::from(at.y) * window.scale_factor()).round() as i16;
        // Reuse the connection across pointer moves, never the stacking order.
        thread_local! {
            static DISPLAY: Option<(x11rb::rust_connection::RustConnection, usize)> = x11rb::connect(None).ok();
        }
        let path = DISPLAY.with(|display| {
            let (conn, screen) = display.as_ref()?;
            path_at(conn, conn.setup().roots[*screen].root, source, x, y)
        })?;
        Some(move |other: &Window| local(&path, xid(other)?, other.scale_factor()))
    }

    #[cfg(target_os = "linux")]
    fn path_at(conn: &impl Connection, mut parent: u32, source: u32, x: i16, y: i16) -> Option<Vec<(u32, i16, i16)>> {
        // Follow the topmost child through WM frames. Never select a covered
        // peer just because its rectangle contains the release position.
        let mut path = Vec::new();
        for _ in 0..16 {
            let pos = conn.translate_coordinates(source, parent, x, y).ok()?.reply().ok()?;
            if !pos.same_screen { return None; }
            path.push((parent, pos.dst_x, pos.dst_y));
            if pos.child == 0 { break; }
            parent = pos.child;
        }
        Some(path)
    }

    fn local(path: &[(u32, i16, i16)], id: u32, scale: f32) -> Option<Point<Pixels>> {
        let &(_, x, y) = path.iter().find(|entry| entry.0 == id)?;
        Some(point(px(x as f32 / scale), px(y as f32 / scale)))
    }

    #[cfg(test)]
    #[::core::prelude::v1::test]
    fn builtin_nav_x11_drop_uses_client_coordinates_and_rejects_covered_peers() {
        let path = [(1, 941, 331), (4, 86, 115), (7, 82, 90)];
        assert_eq!(local(&path, 7, 2.), Some(point(px(41.), px(45.))));
        assert_eq!(local(&path[2..], 7, 1.), Some(point(px(82.), px(90.))));
        assert_eq!(local(&path, 8, 1.), None);
    }
}

#[cfg(target_os = "linux")]
use x11::destination;
