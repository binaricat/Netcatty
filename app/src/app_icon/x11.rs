use x11rb::{
    connection::Connection,
    protocol::xproto::{AtomEnum, ConnectionExt, PropMode},
    wrapper::ConnectionExt as _,
};

/// EWMH stores one unpremultiplied 32-bit ARGB value per pixel after each size.
pub fn set_window_icon<C: Connection>(
    connection: &C,
    window: u32,
    pixels: &[u32],
) -> Result<(), Box<dyn std::error::Error>> {
    let property = connection
        .intern_atom(false, b"_NET_WM_ICON")?
        .reply()?
        .atom;
    connection
        .change_property32(
            PropMode::REPLACE,
            window,
            property,
            AtomEnum::CARDINAL,
            pixels,
        )?
        .check()?;
    connection.flush()?;
    Ok(())
}

pub fn icon_pixels(bytes: &[u8]) -> image::ImageResult<Vec<u32>> {
    let source = image::load_from_memory(bytes)?.into_rgba8();
    let mut data = Vec::new();
    for size in [16, 32, 48, 64, 128] {
        data.extend([size, size]);
        let scaled =
            image::imageops::resize(&source, size, size, image::imageops::FilterType::Triangle);
        data.extend(
            scaled
                .pixels()
                .map(|p| u32::from_be_bytes([p[3], p[0], p[1], p[2]])),
        );
    }
    Ok(data)
}
