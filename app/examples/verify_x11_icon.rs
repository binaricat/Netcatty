//! Run with DISPLAY pointing to an isolated X server.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[allow(dead_code)]
#[path = "../src/app_icon/x11.rs"]
mod x11;

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use x11rb::{
        connection::Connection,
        protocol::xproto::{AtomEnum, ConnectionExt, CreateWindowAux, WindowClass},
        COPY_DEPTH_FROM_PARENT,
    };
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let windows = [conn.generate_id()?, conn.generate_id()?];
    for id in windows {
        conn.create_window(
            COPY_DEPTH_FROM_PARENT,
            id,
            root,
            0,
            0,
            32,
            32,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new(),
        )?
        .check()?;
    }
    let property = conn.intern_atom(false, b"_NET_WM_ICON")?.reply()?.atom;
    let art = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/brand/variants");
    let mut previous = Vec::new();
    let mut count = 0;
    for file in std::fs::read_dir(art)? {
        let path = file?.path();
        if path.extension().and_then(|p| p.to_str()) != Some("png") {
            continue;
        }
        let data = x11::icon_pixels(&std::fs::read(&path)?)?;
        assert_ne!(data.as_slice(), previous.as_slice());
        for window in windows {
            x11::set_window_icon(&conn, window, &data)?;
            let result = conn
                .get_property(false, window, property, AtomEnum::CARDINAL, 0, u32::MAX)?
                .reply()?;
            assert_eq!(result.format, 32);
            assert!(result.value32().unwrap().eq(data.iter().copied()));
        }
        count += 1;
        previous = data;
    }
    assert_eq!(count, 12);
    println!("Verified all 12 native icon properties on two X11 windows");
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn main() {}
