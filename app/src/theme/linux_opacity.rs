use gpui_kit::Window;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, PropMode};
use x11rb::wrapper::ConnectionExt as _;

/// Let the X11 compositor blend the finished window, including terminal surfaces.
pub(super) fn apply(window: &Window, opacity: f32) -> anyhow::Result<()> {
    let Some(xid) = crate::main_window::window_x11_xid(window) else {
        return Ok(());
    };
    let (conn, _) = x11rb::connect(None)?;
    let atom = conn
        .intern_atom(false, b"_NET_WM_WINDOW_OPACITY")?
        .reply()?
        .atom;
    if opacity >= 1.0 {
        conn.delete_property(xid, atom)?.check()?;
    } else {
        let alpha = (f64::from(opacity) * f64::from(u32::MAX)).round() as u32;
        conn.change_property32(PropMode::REPLACE, xid, atom, AtomEnum::CARDINAL, &[alpha])?
            .check()?;
    }
    Ok(())
}
