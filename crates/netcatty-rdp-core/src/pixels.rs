//! RGBA (wire/recording) and BGRA (GPUI) differ only in red and blue.
pub fn swap_red_blue(src: &[u8], dst: &mut [u8]) {
    assert_eq!(src.len(), dst.len());
    assert_eq!(src.len() % 4, 0);
    for (a, b) in src.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
        b.copy_from_slice(&[a[2], a[1], a[0], a[3]]);
    }
}
