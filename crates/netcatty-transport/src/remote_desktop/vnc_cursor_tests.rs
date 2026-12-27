use super::*;
#[tokio::test]
async fn vnc_cursor_masks_are_msb_first_and_padded_by_row() {
    let mut raw = vec![7; 9 * 2 * 4];
    raw.extend([128, 128, 64, 0]);
    let c = read(&mut raw.as_slice(), RICH, 1, 1, 9, 2).await.unwrap();
    assert_eq!(&c.rgba[..8], &[7, 7, 7, 255, 7, 7, 7, 0]);
    assert_eq!(&c.rgba[35..44], &[255, 7, 7, 7, 0, 7, 7, 7, 255]);
    let c = read(&mut &[1, 2, 3, 4, 5, 6, 128, 192][..], X_CURSOR, 0, 0, 2, 1)
        .await
        .unwrap();
    assert_eq!(c.rgba.as_ref(), &[1, 2, 3, 255, 4, 5, 6, 255]);
}
#[tokio::test]
async fn vnc_cursor_vmware_classic_and_alpha() {
    let c = read(
        &mut &[0, 0, 255, 255, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 3, 0][..],
        VMWARE,
        0,
        0,
        2,
        1,
    )
    .await
    .unwrap();
    assert_eq!(c.rgba.as_ref(), &[0, 0, 0, 0, 1, 2, 3, 255]);
    let c = read(&mut &[1, 0, 9, 8, 7, 56][..], VMWARE, 0, 0, 1, 1)
        .await
        .unwrap();
    assert_eq!(c.rgba.as_ref(), &[9, 8, 7, 56]);
}
#[tokio::test]
async fn vnc_cursor_bounds_hotspot_and_hidden_shape() {
    let c = read(
        &mut vec![0; 256 * 2 * 4 + 64].as_slice(),
        RICH,
        255,
        255,
        256,
        2,
    )
    .await
    .unwrap();
    assert_eq!(
        (c.width, c.height, c.hotspot_x, c.hotspot_y),
        (128, 1, 127, 0)
    );
    assert!(
        read(&mut &[][..], X_CURSOR, 0, 0, 0, 0)
            .await
            .unwrap()
            .rgba
            .is_empty()
    );
    assert_eq!(
        read(&mut &[][..], RICH, 0, 0, 1025, 1)
            .await
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidData
    );
    assert_eq!(
        read(&mut &[][..], RICH, 0, 0, 1, 1)
            .await
            .unwrap_err()
            .kind(),
        ErrorKind::UnexpectedEof
    );
}
