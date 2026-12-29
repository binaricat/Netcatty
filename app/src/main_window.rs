use gpui_kit::*;

#[derive(Clone, Copy, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SavedBounds {
    width: f32,
    height: f32,
    x: Option<f32>,
    y: Option<f32>,
    #[serde(default)]
    is_maximized: bool,
    #[serde(default)]
    is_full_screen: bool,
}

impl Global for SavedBounds {}

// Reopening a UI-test window must never read or write the installed window state.
fn window_profile() -> Option<std::path::PathBuf> {
    #[cfg(feature = "ui-tests")]
    if let Some(profile) = std::env::var_os("NETCATTY_UI_TEST_PROFILE") {
        return Some(profile.into());
    }
    netcatty_domain::profile_directory::profile_directory()
}

pub(super) fn saved_bounds() -> Option<SavedBounds> {
    let profile = window_profile()?;
    let data = std::fs::read(profile.join("window-state.json")).ok()?;
    let saved: SavedBounds = serde_json::from_slice(&data).ok()?;
    (saved.width.is_finite() && saved.height.is_finite() && saved.width > 0. && saved.height > 0.)
        .then_some(saved)
}

pub(super) fn options(
    background: WindowBackgroundAppearance,
    cx: &App,
) -> (WindowOptions, WindowBounds) {
    let saved = if netcatty_domain::profile_directory::profile_detached() {
        cx.try_global::<SavedBounds>().copied()
    } else {
        saved_bounds()
    };
    let mut areas = Vec::new();
    if let Some(primary) = cx.primary_display() {
        areas.push(primary.visible_bounds());
        areas.extend(
            cx.displays()
                .into_iter()
                .filter(|d| d.id() != primary.id())
                .map(|d| d.visible_bounds()),
        );
    }
    #[cfg(target_os = "linux")]
    let x11_scale = if cx.compositor_name() == "X11" {
        areas.first_mut().and_then(x11_work_area)
    } else {
        None
    };
    let (bounds, minimum) = startup_bounds(saved.as_ref(), &areas);
    let mode = if saved.is_some_and(SavedBounds::restore_maximized) {
        WindowBounds::Maximized
    } else {
        WindowBounds::Windowed
    };
    let startup = mode(bounds);
    #[cfg(target_os = "linux")]
    let bounds = {
        // gpui-linux adds two physical pixels to CreateWindow's x coordinate.
        let mut bounds = bounds;
        if let Some(scale) = x11_scale {
            bounds.origin.x -= px(2. / scale);
        }
        bounds
    };
    // On Windows GPUI adds a non-client frame before applying the startup
    // mode. Fit that normal frame first so Restore uses the saved outer rect.
    #[cfg(windows)]
    let mode = WindowBounds::Windowed;
    let mut options =
        super::shell_window_options(super::WINDOW_TITLE, mode(bounds), minimum, background);
    options.display_id = cx
        .displays()
        .into_iter()
        .find(|d| d.bounds().contains(&bounds.center()))
        .map(|d| d.id());
    (options, startup)
}

impl SavedBounds {
    fn restore_maximized(self) -> bool {
        self.is_maximized && !self.is_full_screen
    }

    fn normal(bounds: Bounds<Pixels>) -> Self {
        Self {
            x: Some(bounds.origin.x.into()),
            y: Some(bounds.origin.y.into()),
            width: bounds.size.width.into(),
            height: bounds.size.height.into(),
            is_maximized: false,
            is_full_screen: false,
        }
    }

    fn updated(self, bounds: WindowBounds) -> Self {
        match bounds {
            WindowBounds::Maximized(_) => Self {
                is_maximized: true,
                ..self
            },
            WindowBounds::Windowed(b) if b.size.width >= px(320.) && b.size.height >= px(240.) => {
                Self::normal(b)
            }
            _ => self,
        }
    }

    fn save(self, profile: &std::path::Path) -> std::io::Result<()> {
        std::fs::create_dir_all(profile)?;
        let mut tmp = tempfile::NamedTempFile::new_in(profile)?;
        serde_json::to_writer(&mut tmp, &self)?;
        tmp.persist(profile.join("window-state.json"))?;
        Ok(())
    }
}

// An X11 WM can resize to the work area before announcing MAXIMIZED. Keep
// that resize reversible until it settles as an ordinary user resize.
#[cfg(any(target_os = "linux", test))]
#[derive(Default)]
struct PendingFill {
    requested: std::cell::Cell<bool>,
    external: std::cell::Cell<Option<SavedBounds>>,
}

#[cfg(target_os = "linux")]
struct MainZoom(WindowId, std::rc::Rc<PendingFill>);

#[cfg(target_os = "linux")]
impl Global for MainZoom {}

pub(super) fn zoom(window: &mut Window, _cx: &App) {
    #[cfg(target_os = "linux")]
    if let Some(main) = _cx.try_global::<MainZoom>() {
        if main.0 == window.window_handle().window_id() {
            main.1.request(!window.is_maximized());
        }
    }
    window.zoom_window();
}

#[cfg(any(target_os = "linux", test))]
impl PendingFill {
    fn snapshot(&self, current: SavedBounds, exiting: bool) -> SavedBounds {
        // A debounce tick cannot distinguish a manual fill from a late WM property.
        if exiting {
            current
        } else {
            self.external.get().unwrap_or(current)
        }
    }

    fn request(&self, maximize: bool) {
        // A fresh click accepts even an unflushed manual fill as the restore frame.
        self.external.set(None);
        self.requested.set(maximize);
    }

    #[cfg(test)]
    fn update(&self, current: SavedBounds, event: WindowBounds, area: Bounds<Pixels>) -> SavedBounds {
        self.observe(current, event, area, event.get_bounds().size)
    }

    fn observe(
        &self,
        current: SavedBounds,
        event: WindowBounds,
        area: Bounds<Pixels>,
        outer: gpui_kit::Size<Pixels>,
    ) -> SavedBounds {
        let next = current.updated(event);
        if matches!(event, WindowBounds::Maximized(_)) {
            self.requested.set(false);
            return self.external.take().unwrap_or(current).updated(event);
        }
        let filled = next == SavedBounds::normal(area);
        let normal = SavedBounds {
            is_maximized: false,
            ..current
        };
        if self.requested.get() {
            // On cold start the WM may first echo the saved normal frame.
            if filled || next == normal {
                return current;
            }
            self.requested.set(false);
        }
        // Mutter keeps the normal client shadow outside a manually filled work
        // area. A geometry-first maximize fits the raw window to the area.
        // With no such evidence keep the old frame, regardless of elapsed time.
        if filled && outer.width > area.size.width && outer.height > area.size.height {
            self.external.set(None);
            return next;
        }
        if current == next {
            return current;
        }
        if current.is_maximized && filled {
            // Restore can clear the property before moving back to the normal frame.
            return normal;
        }
        self.external.set(filled.then_some(current));
        next
    }
}

#[cfg(any(target_os = "linux", test))]
fn x11_visible_frame(
    outer: Bounds<Pixels>,
    mut inner: Bounds<Pixels>,
    origin: Point<Pixels>,
    server_size: gpui_kit::Size<Pixels>,
) -> Option<Bounds<Pixels>> {
    // A queued callback may still have the pre-resize size while the server
    // already reports the maximized origin. Wait for the matching ConfigureNotify.
    if outer.size != server_size {
        return None;
    }
    inner.origin = origin + (inner.origin - outer.origin);
    Some(inner)
}

// Register only at primary window creation, never in the shared shell constructor.
pub(super) fn track(
    startup: WindowBounds,
    window: &mut Window,
    cx: &mut Context<super::NetcattyShell>,
) {
    use std::{cell::Cell, rc::Rc, time::Duration};
    let latest = Rc::new(Cell::new(
        SavedBounds::normal(startup.get_bounds()).updated(startup),
    ));
    let written = Rc::new(Cell::new(None));
    #[cfg(target_os = "linux")]
    let fill = Rc::new(PendingFill::default());
    let flush = {
        let latest = latest.clone();
        #[cfg(target_os = "linux")]
        let fill = fill.clone();
        move |_exiting: bool| {
            let state = latest.get();
            #[cfg(target_os = "linux")]
            let state = fill.snapshot(state, _exiting);
            if written.get() != Some(state) {
                // A loading window may move before the profile is authorized.
                let Some(profile) = window_profile() else { return };
                match state.save(&profile) {
                    Ok(()) => written.set(Some(state)),
                    Err(error) => eprintln!("Cannot save main window bounds: {error}"),
                }
            }
        }
    };
    let close = flush.clone();
    cx.on_release(move |_, _| close(true)).detach();
    let quit = flush.clone();
    cx.on_app_quit(move |_, _| {
        quit(true);
        std::future::ready(())
    })
    .detach();
    #[cfg(target_os = "linux")]
    let x11 = (cx.compositor_name() == "X11")
        .then(|| x11rb::connect(None).ok())
        .flatten();
    #[cfg(target_os = "linux")]
    let work_area = x11.as_ref().and_then(|_| {
        let mut area = cx.primary_display()?.visible_bounds();
        x11_work_area(&mut area)?;
        Some(area)
    });
    #[cfg(target_os = "linux")]
    if work_area.is_some() {
        fill.request(latest.get().is_maximized && !window.is_maximized());
        cx.set_global(MainZoom(window.window_handle().window_id(), fill.clone()));
    }
    let mut pending = None;
    cx.observe_window_bounds(window, move |_, window, cx| {
        if !window.is_visible() || window.is_fullscreen() {
            return;
        }
        let bounds = if window.is_maximized() {
            WindowBounds::Maximized(window.bounds())
        } else {
            #[cfg(target_os = "linux")]
            let bounds = {
                use raw_window_handle::{HasWindowHandle, RawWindowHandle};
                use x11rb::{connection::Connection, protocol::xproto::ConnectionExt};
                let mut b = window.bounds();
                // X11 GPUI retains the old origin on simultaneous moves and resizes.
                if let (Some((conn, screen)), Some(RawWindowHandle::Xcb(handle))) = (
                    &x11,
                    HasWindowHandle::window_handle(window)
                        .ok()
                        .map(|h| h.as_raw()),
                ) {
                    let root = conn.setup().roots[*screen].root;
                    let Ok(cookie) = conn.translate_coordinates(handle.window.get(), root, 0, 0)
                    else {
                        return;
                    };
                    let Ok(geometry) = conn.get_geometry(handle.window.get()) else { return };
                    let Ok(pos) = cookie.reply() else { return };
                    let Ok(raw) = geometry.reply() else { return };
                    let scale = window.scale_factor();
                    let Some(frame) = x11_visible_frame(
                        b,
                        window.inner_window_bounds().get_bounds(),
                        point(px(pos.dst_x as f32 / scale), px(pos.dst_y as f32 / scale)),
                        size(px(raw.width as f32 / scale), px(raw.height as f32 / scale)),
                    ) else { return };
                    b = frame;
                }
                b
            };
            #[cfg(windows)]
            let Some(bounds) = outer_frame(window) else {
                return;
            };
            #[cfg(not(any(windows, target_os = "linux")))]
            let bounds = window.bounds();
            WindowBounds::Windowed(bounds)
        };
        #[cfg(target_os = "linux")]
        let next = match work_area {
            Some(area) => fill.observe(latest.get(), bounds, area, window.bounds().size),
            None => latest.get().updated(bounds),
        };
        #[cfg(not(target_os = "linux"))]
        let next = latest.get().updated(bounds);
        if latest.replace(next) == next {
            return;
        }
        let save = flush.clone();
        let timer = cx.background_executor().timer(Duration::from_millis(500));
        drop(pending.replace(cx.spawn(async move |_, _| {
            timer.await;
            save(false);
        })));
    })
    .detach();
}

#[cfg(windows)]
fn outer_frame(window: &Window) -> Option<Bounds<Pixels>> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsIconic, IsZoomed};
    let RawWindowHandle::Win32(raw) = HasWindowHandle::window_handle(window).ok()?.as_raw() else {
        return None;
    };
    let hwnd = raw.hwnd.get() as _;
    let mut r = windows_sys::Win32::Foundation::RECT::default();
    // SAFETY: the window owns this HWND throughout the bounds notification.
    unsafe {
        if IsIconic(hwnd) != 0 || IsZoomed(hwnd) != 0 || GetWindowRect(hwnd, &mut r) == 0 {
            return None;
        }
    }
    let dip = |v: i32| px(v as f32 / window.scale_factor());
    Some(Bounds::new(
        point(dip(r.left), dip(r.top)),
        size(dip(r.right - r.left), dip(r.bottom - r.top)),
    ))
}

// GPUI's Windows backend expands the supplied client bounds by the measured frame.
// Electron's startup rectangle already includes that frame.
#[cfg(windows)]
pub(super) fn fit_outer_frame(window: &Window, bounds: Bounds<Pixels>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER,
    };
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(raw) = handle.as_raw() else {
        return;
    };
    let hwnd = raw.hwnd.get() as _;
    let frame = bounds.to_device_pixels(window.scale_factor());
    let (x, y) = (frame.origin.x.0, frame.origin.y.0);
    let (w, h) = (frame.size.width.0, frame.size.height.0);
    let mut actual = windows_sys::Win32::Foundation::RECT::default();
    // SAFETY: the main window owns this HWND throughout its creation callback.
    unsafe {
        if GetWindowRect(hwnd, &mut actual) != 0
            && (actual.left, actual.top, actual.right, actual.bottom) != (x, y, x + w, y + h)
        {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                x,
                y,
                w,
                h,
                SWP_NOACTIVATE | SWP_NOZORDER,
            );
        }
    }
}

// X11's GPUI visible_bounds covers the entire root, including desktop panels.
#[cfg(target_os = "linux")]
fn x11_work_area(area: &mut Bounds<Pixels>) -> Option<f32> {
    use x11rb::{
        connection::Connection,
        protocol::xproto::{AtomEnum, ConnectionExt},
    };
    let (conn, index) = x11rb::connect(None).ok()?;
    let screen = &conn.setup().roots[index];
    let scale = f32::from(screen.width_in_pixels) / f32::from(area.size.width);
    let property = |name: &[u8], offset, count| {
        let atom = conn.intern_atom(true, name).ok()?.reply().ok()?.atom;
        if atom == 0 {
            return None;
        }
        let result = conn
            .get_property(false, screen.root, atom, AtomEnum::CARDINAL, offset, count)
            .ok()?
            .reply()
            .ok()?;
        let values = result.value32()?.collect::<Vec<_>>();
        Some(values)
    };
    let desktop = property(b"_NET_CURRENT_DESKTOP", 0, 1)
        .and_then(|v| v.first().copied())
        .unwrap_or(0);
    if let Some([x, y, w, h]) = property(b"_NET_WORKAREA", desktop.saturating_mul(4), 4)
        .and_then(|v| <[u32; 4]>::try_from(v).ok())
    {
        let dip = |n: u32| px(n as f32 / scale);
        let visible = area.intersect(&Bounds::new(point(dip(x), dip(y)), size(dip(w), dip(h))));
        if !visible.is_empty() {
            *area = visible;
        }
    }
    Some(scale)
}

fn startup_bounds(
    saved: Option<&SavedBounds>,
    areas: &[Bounds<Pixels>],
) -> (Bounds<Pixels>, Size<Pixels>) {
    let intended = saved.map_or(size(px(1400.), px(900.)), |s| {
        size(px(s.width), px(s.height))
    });
    let position = saved
        .and_then(|s| s.x.zip(s.y))
        .map(|(x, y)| point(px(x), px(y)));
    let mut target = areas.first();
    if let Some(origin) = position {
        let rect = Bounds::new(origin, intended);
        let mut best = 0.;
        for area in areas {
            let overlap = area.intersect(&rect).size;
            let score = f32::from(overlap.width) * f32::from(overlap.height);
            if score > best {
                best = score;
                target = Some(area);
            }
        }
    }
    let nominal = size(px(960.), px(540.));
    let Some(area) = target else {
        return (
            Bounds::new(position.unwrap_or_default(), intended.max(&nominal)),
            nominal,
        );
    };
    let tile = |length: Pixels| px((f32::from(length) / 2.).floor() - 16.);
    let minimum = size(tile(area.size.width), tile(area.size.height))
        .min(&nominal)
        .max(&size(px(320.), px(240.)));
    let fitted = intended.min(&area.size).max(&minimum);
    let mut bounds = Bounds::centered_at(area.center(), fitted);
    if let Some(origin) = position {
        let candidate = Bounds::new(origin, intended.max(&minimum));
        if areas.len() > 1 && covered(candidate, areas) {
            return (candidate, minimum);
        }
        bounds.origin.x = origin.x.min(area.right() - fitted.width).max(area.origin.x);
        bounds.origin.y = origin
            .y
            .min(area.bottom() - fitted.height)
            .max(area.origin.y);
    }
    (bounds, minimum)
}

// A saved window may span adjacent displays, but not the gap between offset displays.
fn covered(rect: Bounds<Pixels>, areas: &[Bounds<Pixels>]) -> bool {
    let mut remaining = vec![rect];
    for area in areas {
        let mut next = Vec::new();
        for r in remaining {
            let cut = r.intersect(area);
            if cut.is_empty() {
                next.push(r);
                continue;
            }
            next.extend(
                [
                    Bounds::from_corners(r.origin, point(r.right(), cut.origin.y)),
                    Bounds::from_corners(point(r.origin.x, cut.bottom()), r.bottom_right()),
                    Bounds::from_corners(point(r.origin.x, cut.origin.y), cut.bottom_left()),
                    Bounds::from_corners(cut.top_right(), point(r.right(), cut.bottom())),
                ]
                .into_iter()
                .filter(|piece| !piece.is_empty()),
            );
        }
        remaining = next;
    }
    remaining.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_window_app_id_matches_desktop_entry() {
        let options = crate::shell_window_options(
            crate::WINDOW_TITLE,
            WindowBounds::Windowed(rect(0., 0., 1200., 800.)),
            size(px(640.), px(420.)),
            WindowBackgroundAppearance::Opaque,
        );
        assert_eq!(options.app_id, Some("netcatty".into()));
    }

    #[test]
    fn requested_zoom_ignores_transient_fill_but_accepts_manual_fill() {
        let area = rect(0., 27., 1600., 825.);
        let normal = rect(137., 89., 1137., 697.);
        let custom = SavedBounds::normal(normal);
        let pending = PendingFill::default();
        let fill = WindowBounds::Windowed(area);
        let max = WindowBounds::Maximized(area);
        for start in [custom, custom.updated(max)] {
            pending.request(true);
            let echo = pending.update(start, WindowBounds::Windowed(normal), area);
            assert!(pending.update(echo, fill, area) == start);
            let confirmed = pending.update(start, max, area);
            assert!(confirmed == custom.updated(max));
            assert!(pending.update(confirmed, fill, area) == custom);
        }
        let manual = pending.update(custom, fill, area);
        pending.request(true);
        assert!(pending.update(manual, max, area) == SavedBounds::normal(area).updated(max));
    }

    #[test]
    fn manual_fill_survives_exit_and_resize_supersedes_pending_zoom() {
        let area = rect(0., 0., 1440., 1000.);
        let custom = SavedBounds::normal(rect(157., 113., 1087., 689.));
        let resized = rect(121., 98., 1100., 701.);
        let max = WindowBounds::Maximized(area);
        for ignored in [false, true] {
            let pending = PendingFill::default();
            if ignored {
                pending.request(true);
            }
            let filled = pending.update(custom, WindowBounds::Windowed(area), area);
            assert!(pending.snapshot(filled, false) == custom);
            let expected = if ignored { custom } else { SavedBounds::normal(area) };
            assert!(pending.snapshot(filled, true) == expected);
            let next = pending.update(filled, WindowBounds::Windowed(resized), area);
            assert!(pending.snapshot(next, false) == SavedBounds::normal(resized));
            assert!(pending.update(next, max, area) == SavedBounds::normal(resized).updated(max));
        }
    }

    #[test]
    fn x11_rejects_mixed_resize_but_keeps_real_moves_and_shadows() {
        let old = rect(157., 113., 1087., 689.);
        let area = rect(0., 0., 1440., 1000.);
        assert_eq!(x11_visible_frame(old, old, area.origin, area.size), None);
        assert_eq!(x11_visible_frame(old, old, area.origin, old.size), Some(rect(0., 0., 1087., 689.)));
        let raw = rect(137., 93., 1480., 1040.);
        let inner = rect(157., 113., 1440., 1000.);
        assert_eq!(x11_visible_frame(raw, inner, point(px(-20.), px(-20.)), raw.size), Some(area));
    }

    #[test]
    fn shadowed_manual_fill_survives_external_maximize_and_cold_exit() {
        let area = rect(0., 0., 1440., 1000.);
        let outer = rect(-20., -20., 1480., 1040.);
        let start = SavedBounds::normal(rect(157., 113., 1087., 689.));
        let pending = PendingFill::default();
        let fill = WindowBounds::Windowed(area);
        let manual = pending.observe(start, fill, area, outer.size);
        assert!(pending.snapshot(manual, false) == SavedBounds::normal(area));
        let max = WindowBounds::Maximized(area);
        let saved = pending.snapshot(pending.update(manual, max, area), true);
        assert!(saved.is_maximized);
        assert_eq!(startup_bounds(Some(&saved), &[area]).0, area);
        let cold = PendingFill::default();
        cold.request(true);
        let echo = cold.observe(saved, fill, area, outer.size);
        let again = cold.update(echo, max, area);
        assert!(cold.snapshot(again, true) == saved);
    }

    #[test]
    fn same_fill_at_origin_needs_an_explicit_request_to_confirm_the_restore_frame() {
        let area = rect(0., 0., 1440., 1000.);
        let start = SavedBounds::normal(rect(157., 113., 1087., 689.));
        let moved = rect(0., 0., 1087., 689.);
        let fill = WindowBounds::Windowed(area);
        for app_request in [false, true] {
            let pending = PendingFill::default();
            let normal = pending.update(start, WindowBounds::Windowed(moved), area);
            let filled = pending.update(normal, fill, area);
            // The WM can resize before publishing maximization. Neither a flush nor
            // a repeated configure proves that the user committed a manual resize.
            assert!(pending.snapshot(filled, false) == SavedBounds::normal(moved));
            let repeated = pending.update(filled, fill, area);
            assert!(pending.snapshot(repeated, true) == SavedBounds::normal(area));
            if app_request {
                pending.request(true);
            }
            let max = pending.update(repeated, WindowBounds::Maximized(area), area);
            let saved = pending.snapshot(max, true);
            assert!(saved.is_maximized);
            // Without an app request this models a delayed external maximize from
            // `moved`, not a known manual fill followed by a separate WM action.
            let expected = if app_request { area } else { moved };
            assert_eq!(startup_bounds(Some(&saved), &[area]).0, expected);
        }
    }

    #[test]
    fn external_maximize_after_flush_restores_custom_frame_on_restart() {
        let area = rect(0., 0., 1440., 1000.);
        let frame = rect(157., 113., 1087., 689.);
        let pending = PendingFill::default();
        let filled = pending.update(SavedBounds::normal(frame), WindowBounds::Windowed(area), area);
        let dir = tempfile::tempdir().unwrap();
        pending.snapshot(filled, false).save(dir.path()).unwrap();
        let max = pending.update(filled, WindowBounds::Maximized(area), area);
        pending.snapshot(max, true).save(dir.path()).unwrap();
        let data = std::fs::read(dir.path().join("window-state.json")).unwrap();
        let saved: SavedBounds = serde_json::from_slice(&data).unwrap();
        assert!(saved.is_maximized);
        assert_eq!(startup_bounds(Some(&saved), &[area]).0, frame);
    }

    #[test]
    fn maximize_after_configure_keeps_the_last_custom_frame() {
        let area = rect(0., 27., 1600., 825.);
        let custom = SavedBounds::normal(rect(137., 89., 1137., 697.));
        let pending = PendingFill::default();
        let filled = pending.update(custom, WindowBounds::Windowed(area), area);
        let repeated = pending.update(filled, WindowBounds::Windowed(area), area);
        let max = pending.update(repeated, WindowBounds::Maximized(area), area);
        assert!(max == custom.updated(WindowBounds::Maximized(area)));
        let pending = PendingFill::default();
        let regular = pending.update(
            custom,
            WindowBounds::Windowed(rect(2., 40., 1311., 671.)),
            area,
        );
        assert!(
            pending.update(regular, WindowBounds::Maximized(area), area)
                == regular.updated(WindowBounds::Maximized(area))
        );
    }

    #[test]
    fn transient_frames_never_replace_normal_bounds() {
        let normal = rect(71., 122., 1127., 673.);
        let full = rect(0., 0., 1920., 1080.);
        let maximized = SavedBounds::normal(normal)
            .updated(WindowBounds::Maximized(full))
            .updated(WindowBounds::Fullscreen(full))
            .updated(WindowBounds::Windowed(rect(-32000., -32000., 1., 1.)));
        let dir = tempfile::tempdir().unwrap();
        maximized.save(dir.path()).unwrap();
        let data = std::fs::read(dir.path().join("window-state.json")).unwrap();
        let saved: SavedBounds = serde_json::from_slice(&data).unwrap();
        assert!(saved.restore_maximized());
        let mut frame = serde_json::to_value(saved).unwrap();
        frame["isFullScreen"] = true.into();
        let fullscreen: SavedBounds = serde_json::from_value(frame).unwrap();
        assert!(!fullscreen.restore_maximized());
        assert_eq!(startup_bounds(Some(&fullscreen), &[full]).0, normal);
        assert_eq!(startup_bounds(Some(&saved), &[full]).0, normal);
        assert!(!saved.updated(WindowBounds::Windowed(normal)).is_maximized);
    }

    #[test]
    fn default_and_small_work_areas() {
        for (area, expected, min) in [
            (
                rect(0., 0., 1920., 1080.),
                rect(260., 90., 1400., 900.),
                size(px(944.), px(524.)),
            ),
            (
                rect(0., 0., 1600., 852.),
                rect(100., 0., 1400., 852.),
                size(px(784.), px(410.)),
            ),
            (
                rect(0., 33., 1470., 848.),
                rect(35., 33., 1400., 848.),
                size(px(719.), px(408.)),
            ),
            (
                rect(23., 17., 639., 479.),
                rect(23., 17., 639., 479.),
                size(px(320.), px(240.)),
            ),
        ] {
            assert_eq!(startup_bounds(None, &[area]), (expected, min));
        }
        assert_eq!(startup_bounds(None, &[]).1, size(px(960.), px(540.)));
    }

    #[test]
    fn restore_topology_preserves_negative_span_but_not_a_gap() {
        let primary = rect(0., 0., 1920., 1080.);
        let left = rect(-1440., -900., 1440., 1800.);
        let above = rect(0., -900., 1600., 900.);
        let frame = rect(-800., -360., 1200., 720.);
        let saved = SavedBounds::normal(frame);
        assert_eq!(startup_bounds(Some(&saved), &[primary, left, above]).0, frame);

        // A one-DIP gap above the primary breaks coverage. Most of the frame is on the left.
        let raised = rect(0., -901., 1600., 900.);
        assert_eq!(
            startup_bounds(Some(&saved), &[primary, left, raised]).0,
            rect(-1200., -360., 1200., 720.)
        );
    }

    #[test]
    fn restore_topology_refits_after_scale_change_and_display_removal() {
        let primary = rect(0., 0., 1366., 768.);
        let frame = rect(-1700., 100., 1500., 900.);
        let saved = SavedBounds::normal(frame);
        // The same 1920x1080 panel at 100% and 150%, expressed in logical work areas.
        let original = rect(-1920., 0., 1920., 1080.);
        let scaled = rect(-1280., 0., 1280., 720.);
        assert_eq!(startup_bounds(Some(&saved), &[primary, original]).0, frame);
        let (fitted, minimum) = startup_bounds(Some(&saved), &[primary, scaled]);
        assert_eq!(fitted, scaled);
        assert_eq!(minimum, size(px(624.), px(344.)));
        let device = fitted.to_device_pixels(1.5);
        assert_eq!((device.origin.x.0, device.size.width.0, device.size.height.0), (-1920, 1920, 1080));

        // After unplugging the left display, the remaining right display is not the primary.
        let right = rect(1366., 0., 1920., 1080.);
        assert_eq!(startup_bounds(Some(&saved), &[primary, right]).0, primary);
    }

    #[test]
    fn saved_position_and_size_survive_unless_off_screen() {
        let saved = SavedBounds {
            x: Some(-300.),
            y: Some(16.),
            width: 1220.,
            height: 611.,
            is_maximized: false,
            is_full_screen: false,
        };
        let primary = rect(0., 0., 1920., 1080.);
        let secondary = rect(-1280., 0., 1280., 900.);
        assert_eq!(
            startup_bounds(Some(&saved), &[primary, secondary]).0,
            rect(-300., 16., 1220., 611.)
        );
        assert_eq!(
            startup_bounds(Some(&saved), &[primary]).0,
            rect(0., 16., 1220., 611.)
        );
        let small = SavedBounds {
            x: Some(-600.),
            y: Some(810.),
            width: 100.,
            height: 800.,
            ..saved
        };
        assert_eq!(
            startup_bounds(Some(&small), &[primary, secondary]).0,
            rect(-624., 100., 624., 800.)
        );
    }

    #[test]
    fn recover_offscreen_bounds_clamps_unplugged_display_and_keeps_visible_window() {
        let primary = rect(0., 0., 1920., 1080.);
        // Window still inside primary display -> None (no move needed)
        let visible = rect(100., 100., 1200., 800.);
        assert_eq!(super::recover_offscreen_bounds(visible, &[primary]), None);
        // Window stranded on an unplugged left monitor -> clamped onto primary
        let stranded = rect(-1800., 100., 1200., 800.);
        let recovered = super::recover_offscreen_bounds(stranded, &[primary])
            .expect("off-screen window must be recovered onto primary display");
        assert!(recovered.origin.x >= primary.origin.x);
        assert!(recovered.origin.y >= primary.origin.y);
    }

    #[test]
    fn x11_wm_hints_urgency_flag_sets_and_clears_bit_8() {
        assert_eq!(super::build_wm_hints_urgency_flags(0, true), 1 << 8);
        assert_eq!(super::build_wm_hints_urgency_flags(0x3 | (1 << 8), false), 0x3);
    }
}

/// Runtime display-unplug recovery (`electron/bridges/displayRecovery.cjs`):
/// returns `Some(clamped)` if `bounds` has insufficient visible overlap with all `areas`.
pub(crate) fn recover_offscreen_bounds(
    bounds: Bounds<Pixels>,
    areas: &[Bounds<Pixels>],
) -> Option<Bounds<Pixels>> {
    if areas.is_empty() {
        return None;
    }
    let has_visible_overlap = areas.iter().any(|area| {
        let inter_w = (bounds.right().min(area.right()) - bounds.left().max(area.left())).max(px(0.));
        let inter_h = (bounds.bottom().min(area.bottom()) - bounds.top().max(area.top())).max(px(0.));
        inter_w >= px(100.) && inter_h >= px(60.)
    });
    if has_visible_overlap {
        return None;
    }
    let saved = SavedBounds::normal(bounds);
    let (clamped, _) = startup_bounds(Some(&saved), areas);
    Some(clamped)
}

/// Extract the X11 window ID (`Window`) for a GPUI window when running on Linux X11.
#[cfg(target_os = "linux")]
pub(crate) fn window_x11_xid(window: &Window) -> Option<u32> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Xcb(handle) => Some(handle.window.get()),
        RawWindowHandle::Xlib(handle) => u32::try_from(handle.window).ok(),
        _ => None,
    }
}

/// Check whether `window` is stranded off-screen (e.g. after monitor unplug / display change)
/// and reposition it onto a visible display area when `recover_offscreen_bounds` returns `Some`.
pub(crate) fn recover_if_offscreen(window: &mut Window, cx: &App) -> Option<Bounds<Pixels>> {
    if !window.is_visible() || window.is_maximized() || window.is_fullscreen() {
        return None;
    }
    let mut areas = Vec::new();
    if let Some(primary) = cx.primary_display() {
        areas.push(primary.visible_bounds());
        areas.extend(
            cx.displays()
                .into_iter()
                .filter(|d| d.id() != primary.id())
                .map(|d| d.visible_bounds()),
        );
    }
    #[cfg(target_os = "linux")]
    if cx.compositor_name() == "X11" {
        if let Some(first) = areas.first_mut() {
            let _ = x11_work_area(first);
        }
    }
    let current = window.bounds();
    let clamped = recover_offscreen_bounds(current, &areas)?;
    #[cfg(target_os = "linux")]
    if cx.compositor_name() == "X11" {
        if let Some(xid) = window_x11_xid(window) {
            use x11rb::connection::Connection;
            use x11rb::protocol::xproto::{ConfigureWindowAux, ConnectionExt};
            if let Ok((conn, _)) = x11rb::connect(None) {
                let scale = window.scale_factor();
                let x = (f32::from(clamped.origin.x) * scale).round() as i32;
                let y = (f32::from(clamped.origin.y) * scale).round() as i32;
                let w = (f32::from(clamped.size.width) * scale).round().max(1.) as u32;
                let h = (f32::from(clamped.size.height) * scale).round().max(1.) as u32;
                let _ = conn.configure_window(
                    xid,
                    &ConfigureWindowAux::new().x(x).y(y).width(w).height(h),
                );
                let _ = conn.flush();
            }
        }
    }
    #[cfg(windows)]
    fit_outer_frame(window, clamped);
    if clamped.size != current.size {
        window.resize(clamped.size);
    }
    Some(clamped)
}

#[cfg(any(test, target_os = "linux"))]
/// Set or clear X11 `XUrgencyHint` (`1 << 8`) in `WM_HINTS` flags.
pub(crate) fn build_wm_hints_urgency_flags(existing_flags: u32, urgent: bool) -> u32 {
    const X_URGENCY_HINT: u32 = 1 << 8;
    if urgent {
        existing_flags | X_URGENCY_HINT
    } else {
        existing_flags & !X_URGENCY_HINT
    }
}

/// Request or clear Linux X11 window attention via `WM_HINTS` `XUrgencyHint` (`WIN-05`).
#[cfg(target_os = "linux")]
pub(crate) fn set_x11_urgency_hint(xid: u32, urgent: bool) -> bool {
    let flags = build_wm_hints_urgency_flags(0, urgent);
    std::process::Command::new("xprop")
        .args([
            "-id",
            &format!("0x{xid:x}"),
            "-f",
            "WM_HINTS",
            "32i",
            "-set",
            "WM_HINTS",
            &format!("{flags},0,0,0,0,0,0,0,0"),
        ])
        .status()
        .is_ok_and(|s| s.success())
}
