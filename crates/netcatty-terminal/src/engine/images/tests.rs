use super::*;
fn engine() -> TerminalEngine {
    let e = TerminalEngine::new(20, 5, 40);
    e.configure_images(ImageOptions {
        enabled: true,
        ..Default::default()
    });
    e
}

#[test]
fn split_sequences_overwrite_and_reconnect() {
    let e = engine();
    for b in b"X\x1b_Ga=T,f=24,s=1,v=1,c=2,r=1;/wAA\x1b\\Z" {
        e.feed_bytes(&[*b]);
    }
    let s = e.snapshot(false);
    assert_eq!(s.image_spans.len(), 1);
    let span = &s.image_spans[0];
    assert_eq!((span.col, span.len), (1, 2));
    assert_eq!(span.image.as_bytes(0).unwrap(), [0, 0, 255, 255]);
    e.feed_bytes(b"\r12");
    assert_eq!(e.snapshot(false).image_spans[0].col, 2);
    e.prepare_reconnect();
    assert!(e.snapshot(false).image_spans.is_empty());
}

#[test]
fn kitty_chunk_store_place_remove_and_reject_files() {
    let e = engine();
    e.feed_bytes(b"\x1b_Ga=t,i=5,f=24,s=2,v=1,m=1;/wAA\x1b\\\x1b_Gm=0;AAAA\x1b\\");
    assert!(e.snapshot(false).image_spans.is_empty());
    e.feed_bytes(b"\x1b_Ga=p,i=5;\x1b\\");
    assert_eq!(e.snapshot(false).image_spans.len(), 1);
    e.feed_bytes(b"\x1b_Ga=d,d=i,i=5;\x1b\\");
    e.feed_bytes(b"\x1b_Ga=T,t=f,f=24,s=1,v=1;/wAA\x1b\\");
    assert!(e.snapshot(false).image_spans.is_empty());
}

#[test]
fn sixel_pixels_repeat_limits_and_erase() {
    let e = engine();
    e.feed_bytes(b"\x1bP0;1q#2;2;100;0;0!4~\x1b\\");
    let s = e.snapshot(false);
    assert_eq!(s.image_spans[0].image.as_bytes(0).unwrap().len(), 4 * 6 * 4);
    e.feed_bytes(b"\x1b[2J");
    assert!(e.snapshot(false).image_spans.is_empty());
    assert!(
        sixel::Palette::default()
            .decode(b"!9999999999999999999999999999~", 100, image::Rgba([0; 4]))
            .is_none()
    );
    assert!(
        sixel::Palette::default()
            .decode(b"!100~", 100, image::Rgba([0; 4]))
            .is_none()
    );
}

#[test]
fn iip_png_reject_attachments_and_disabled_protocol() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let e = engine();
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(2, 2)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let payload = STANDARD.encode(bytes.into_inner());
    let data = |inline| format!("\x1b]1337;File=inline={inline};width=3;height=2:{payload}\x07");
    e.feed_bytes(data(0).as_bytes());
    assert!(e.snapshot(false).image_spans.is_empty());
    e.feed_bytes(data(1).as_bytes());
    assert_eq!(e.snapshot(false).image_spans.len(), 2);
    e.configure_images(ImageOptions {
        enabled: true,
        iip: false,
        ..Default::default()
    });
    e.feed_bytes(data(1).as_bytes());
    assert!(e.snapshot(false).image_spans.is_empty());
}

#[test]
fn kitty_transfer_lifetime_query_and_cache_limit() {
    let e = engine();
    e.feed_bytes(b"\x1b_Ga=q,i=44,f=24,s=1,v=1;/wAA\x1b\\");
    assert!(e.drain_side_events().iter().any(
        |ev| matches!(ev, TerminalSideEvent::PtyWrite(reply) if reply=="\x1b_Gi=44;OK\x1b\\")
    ));
    assert_eq!(e.inner.lock().images.bytes, 0);
    e.feed_bytes(b"\x1b_Ga=T,i=7,f=24,s=1,v=1;/wAA\x1b\\\x1b_Ga=d,d=i,i=7;\x1b\\");
    assert!(e.snapshot(false).image_spans.is_empty());
    e.feed_bytes(b"\x1b_Ga=p,i=7;\x1b\\");
    assert!(e.snapshot(false).image_spans.is_empty());
    assert_eq!(e.inner.lock().images.bytes, 0);
    e.feed_bytes(b"\x1b_Ga=T,i=7,f=24,s=1,v=1;/wAA\x1b\\");
    assert!(!e.snapshot(false).image_spans.is_empty());
    e.feed_bytes(b"\x1b_Ga=d,d=I,i=7;\x1b\\\x1b_Ga=p,i=7;\x1b\\");
    assert!(e.snapshot(false).image_spans.is_empty());
    assert_eq!(e.inner.lock().images.bytes, 0);
    let mut inner = e.inner.lock();
    let EngineInner { term, images, .. } = &mut *inner;
    for id in 1..=3 {
        let req = decode::Request {
            id: Some(id),
            store_only: true,
            pixels: Some(image::RgbaImage::new(1024, 1024)),
            ..Default::default()
        };
        images.apply(
            req,
            ImageOptions {
                enabled: true,
                cache_mb: 8,
                ..Default::default()
            },
            (8., 16.),
            term,
        );
    }
    assert_eq!(images.entries.len(), 2);
    assert_eq!(images.entries[0].id, Some(2));
    assert_eq!(images.bytes, 8 * 1024 * 1024);
}

#[test]
fn image_oversize_recovery_and_ordinary_escape_sequences() {
    let e = engine();
    e.configure_images(ImageOptions {
        enabled: true,
        sequence_mb: 1,
        ..Default::default()
    });
    e.feed_bytes(b"\x1b_Ga=T,i=4,f=32,s=1,v=1;");
    e.feed_bytes(&vec![b'A'; 1024 * 1024 + 1]);
    e.feed_bytes(b"\x1b\\\x1b[32mordinary\x1b[0m");
    assert_eq!(e.inner.lock().images.bytes, 0);
    assert!(e.screen_snapshot_text(5).contains("ordinary"));
    // A short raster fails. xterm accepts extra decoded bytes, keeping only
    // the declared RGBA pixel even when all channels are transparent.
    e.feed_bytes(b"\x1b_Ga=T,f=32,s=1,v=1;AAAA\x1b\\");
    assert!(e.snapshot(false).image_spans.is_empty());
    e.feed_bytes(b"\x1b_Ga=T,f=32,s=1,v=1;AAAAAAAA\x1b\\");
    assert_eq!(e.snapshot(false).image_spans.len(), 1);
    assert_eq!(e.inner.lock().images.bytes, 4);
    e.feed_bytes(b"\x1b_Ga=T,f=32,s=1,v=1;AAAA/w==\x1b\\");
    assert_eq!(e.inner.lock().images.bytes, 8);
}

#[test]
fn sixel_defaults_hls_and_high_registers_match_electron_palette() {
    for (definition, expected) in [
        ("", [255, 255, 255, 255]),
        ("#1", [51, 51, 204, 255]),
        ("#8", [66, 66, 66, 255]),
        ("#71", [95, 175, 95, 255]),
        ("#192", [215, 255, 135, 255]),
        ("#255", [238, 238, 238, 255]),
        ("#256", [0, 0, 0, 0]),
        ("#4095;2;0;100;20", [0, 255, 51, 255]),
        ("#4096;2;20;10;60", [51, 26, 153, 255]),
        ("#1;1;0;50;100", [0, 0, 255, 255]),
        ("#1;1;0;20;50", [25, 25, 77, 255]),
        ("#1;1;2;50;100", [8, 0, 255, 255]),
        ("#1;1;25;50;100", [106, 0, 255, 255]),
        ("#1;1;99;50;100", [255, 0, 89, 255]),
        ("#1;1;120;50;100", [255, 0, 0, 255]),
        ("#1;1;180;60;40", [194, 194, 112, 255]),
        ("#1;1;220;65;70", [145, 228, 103, 255]),
        ("#1;1;240;30;80", [15, 138, 15, 255]),
        ("#1;1;300;50;100", [0, 255, 255, 255]),
        ("#1;1;360;50;100", [0, 0, 255, 255]),
        ("#1;1;90;50;0", [128, 128, 128, 255]),
    ] {
        let image = sixel::Palette::default()
            .decode(
                format!("{definition}~").as_bytes(),
                100,
                image::Rgba([0; 4]),
            )
            .unwrap();
        assert_eq!(image.get_pixel(0, 0).0, expected, "{definition}");
    }
}

#[test]
fn sixel_registers_persist_across_chunks_and_sequences_until_reset() {
    let e = engine();
    let first_pixel = |e: &TerminalEngine| {
        let snapshot = e.snapshot(false);
        snapshot
            .image_spans
            .last()
            .unwrap()
            .image
            .as_bytes(0)
            .unwrap()[..4]
            .to_vec()
    };
    for byte in b"\x1bP0;1q#1;2;100;0;50~\x1b\\" {
        e.feed_bytes(&[*byte]);
    }
    e.feed_bytes(b"\x1bP0;1q#1~\x1b\\");
    assert_eq!(first_pixel(&e), [128, 0, 255, 255]);
    let fresh = engine();
    fresh.feed_bytes(b"\x1bP0;1q#1~\x1b\\");
    assert_eq!(first_pixel(&fresh), [204, 51, 51, 255]);
    e.feed_bytes(b"\x1bc\x1bP0;1q#1~\x1b\\");
    assert_eq!(first_pixel(&e), [204, 51, 51, 255]);
    e.feed_bytes(b"\x1bP0;1q#1;1;120;50;100~\x1b\\");
    e.prepare_reconnect();
    e.feed_bytes(b"\x1bP0;1q#1~\x1b\\");
    assert_eq!(first_pixel(&e), [204, 51, 51, 255]);
}

#[test]
fn rejected_sixel_does_not_mutate_registers_or_allocate_a_palette_per_identifier() {
    let mut palette = sixel::Palette::default();
    assert!(
        palette
            .decode(b"#4095;2;0;100;20!9999~", 100, image::Rgba([0; 4]))
            .is_none()
    );
    assert_eq!(
        palette
            .decode(b"#4095~", 100, image::Rgba([0; 4]))
            .unwrap()
            .get_pixel(0, 0)
            .0,
        [0; 4]
    );
    assert!(
        palette
            .decode(b"#9999999999999999999999999999~", 100, image::Rgba([0; 4]))
            .is_none()
    );
    assert!(
        palette
            .decode(b"#1;1;99999999999999999;0;0~", 100, image::Rgba([0; 4]))
            .is_some()
    );
}

const PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
const START: &[u8] = b"\x1b]1337;MultipartFile=inline=1;width=3;height=5\x07";
const END: &[u8] = b"\x1b]1337;FileEnd\x1b\\";

fn iip_part(data: &str) -> Vec<u8> {
    format!("\x1b]1337;FilePart={data}\x07").into_bytes()
}

#[test]
fn multipart_waits_for_end_allows_base64_splits_and_respects_aspect_ratio() {
    let e = engine();
    for b in START
        .iter()
        .chain(iip_part(&PNG[..5]).iter())
        .chain(iip_part(&PNG[5..]).iter())
    {
        e.feed_bytes(&[*b]);
    }
    assert!(e.snapshot(false).image_spans.is_empty());
    e.feed_bytes(END);
    e.feed_bytes(END);
    let s = e.snapshot(false);
    assert_eq!(s.image_spans.len(), 2);
    assert_eq!((s.image_spans[0].cols, s.image_spans[0].rows), (3, 2));
    e.feed_bytes(b"\x1b[2J\x1b[H");
    e.feed_bytes(
        format!("\x1b]1337;File=inline=1;width=3;height=5;preserveAspectRatio=0:{PNG}\x07")
            .as_bytes(),
    );
    let s = e.snapshot(false);
    assert_eq!((s.image_spans[0].cols, s.image_spans[0].rows), (3, 5));
}

#[test]
fn sixel_background_uses_inverse_palette_osc_and_explicit_transparency() {
    use crate::themes::{default_dark_theme, hex_rgb};
    for (sgr, params, bgra) in [
        ("", "", [51, 34, 17, 255]),
        ("7", "0;2", [153, 136, 119, 255]),
        ("48;2;15;22;33", "0;0", [33, 22, 15, 255]),
        ("48;5;71", "0;1", [0, 0, 0, 0]),
        ("48;5;71", "0;2", [95, 175, 95, 255]),
        ("38;2;3;5;7;7", "0;0", [7, 5, 3, 255]),
        ("43", "0;0", [16, 32, 48, 255]),
    ] {
        let e = engine();
        let mut palette = default_dark_theme().palette();
        palette.background = hex_rgb(0x112233);
        palette.foreground = hex_rgb(0x778899);
        e.set_base_palette(&palette);
        e.feed_bytes(format!("\x1b]4;3;#302010\x07\x1b[{sgr}m\x1bP{params}q?~\x1b\\").as_bytes());
        let s = e.snapshot(false);
        let pixels = s.image_spans[0].image.as_bytes(0).unwrap();
        assert_eq!(&pixels[..4], &bgra, "{sgr} {params}");
        assert_eq!(&pixels[4..8], &[255; 4]);
    }
}

#[test]
fn multipart_is_session_local_cancellable_and_never_displays_attachments() {
    let e = engine();
    for header in [
        b"\x1b]1337;MultipartFile=inline=0\x07".as_slice(),
        b"\x1b]1337;MultipartFile=name=YWJj\x07",
        b"\x1b]1337;MultipartFile=inline=1;inline=0\x07",
    ] {
        e.feed_bytes(header);
        e.feed_bytes(&iip_part(PNG));
        e.feed_bytes(END);
        assert!(e.snapshot(false).image_spans.is_empty());
    }
    for interruption in [
        b"\x1b]1337;FilePart=\x18".as_slice(),
        b"\x1b]1337;FilePart=!!!\x07",
        b"\x1b]1337;File=inline=0:invalid\x07",
        b"\x1bc",
        START,
    ] {
        e.feed_bytes(START);
        e.feed_bytes(&iip_part(PNG));
        e.feed_bytes(interruption);
        e.feed_bytes(END);
        assert!(e.snapshot(false).image_spans.is_empty());
    }
    e.feed_bytes(START);
    e.feed_bytes(&iip_part(PNG));
    let other = engine();
    other.feed_bytes(END);
    assert!(other.snapshot(false).image_spans.is_empty());
    e.prepare_reconnect();
    e.feed_bytes(END);
    assert!(e.snapshot(false).image_spans.is_empty());
    e.feed_bytes(START);
    e.feed_bytes(&iip_part(PNG));
    e.feed_bytes(END);
    assert!(!e.snapshot(false).image_spans.is_empty());
}

#[test]
fn multipart_oversize_frame_and_cumulative_limit_recover() {
    let e = engine();
    e.configure_images(ImageOptions {
        enabled: true,
        sequence_mb: 1,
        ..Default::default()
    });
    e.feed_bytes(START);
    e.feed_bytes(&iip_part(PNG));
    e.feed_bytes(&iip_part(&"A".repeat(1024 * 1024 + 1)));
    e.feed_bytes(END);
    assert!(e.snapshot(false).image_spans.is_empty());

    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let mut padded = STANDARD.decode(PNG).unwrap();
    padded.resize(800_000, 0);
    e.feed_bytes(START);
    let encoded = STANDARD.encode(padded);
    for chunk in encoded.as_bytes().chunks(128 * 1024) {
        e.feed_bytes(&iip_part(std::str::from_utf8(chunk).unwrap()));
    }
    e.feed_bytes(END);
    assert!(e.snapshot(false).image_spans.is_empty());
    e.feed_bytes(START);
    e.feed_bytes(&iip_part(PNG));
    e.feed_bytes(END);
    assert!(!e.snapshot(false).image_spans.is_empty());
}

#[test]
fn iip_reports_fractional_cell_size_and_scale_without_disturbing_pending_parts() {
    let e = engine();
    let query = b"\x1b]1337;ReportCellSize\x07";
    let replies = || {
        e.drain_side_events()
            .into_iter()
            .filter_map(|event| match event {
                TerminalSideEvent::PtyWrite(reply) => Some(reply),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    e.feed_bytes(query);
    assert_eq!(
        replies(),
        ["\x1b]1337;ReportCellSize=14.000;7.000;1.000\x1b\\"]
    );
    e.image_cell_size(8.25, 16.5, 2.);
    e.feed_bytes(START);
    e.feed_bytes(&iip_part(PNG));
    for b in query {
        e.feed_bytes(&[*b]);
    }
    e.feed_bytes(END);
    assert_eq!(
        replies(),
        ["\x1b]1337;ReportCellSize=16.500;8.250;2.000\x1b\\"]
    );
    assert!(!e.snapshot(false).image_spans.is_empty());
    e.configure_images(ImageOptions {
        enabled: true,
        iip: false,
        ..Default::default()
    });
    e.feed_bytes(START);
    e.feed_bytes(&iip_part(PNG));
    e.feed_bytes(query);
    e.feed_bytes(END);
    assert!(replies().is_empty());
    assert!(e.snapshot(false).image_spans.is_empty());
}

#[test]
fn iip_qoi_matches_rgba_pixels_and_rejects_invalid_frames() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let bytes = b"qoif\0\0\0\x01\0\0\0\x01\x04\0\xff\x11\x22\x33\xff\0\0\0\0\0\0\0\x01";
    let e = engine();
    let send = |body: &[u8], width: &str| {
        e.feed_bytes(
            format!(
                "\x1b]1337;File=inline=1;width={width}:{}\x07",
                STANDARD.encode(body)
            )
            .as_bytes(),
        );
    };
    let mut big = bytes.to_vec();
    big[4..8].copy_from_slice(&8193u32.to_be_bytes());
    send(&big, "2");
    send(&bytes[..15], "2");
    send(bytes, "not-a-size");
    send(bytes, "4294967295px");
    assert!(e.snapshot(false).image_spans.is_empty());
    send(bytes, "2");
    let s = e.snapshot(false);
    assert_eq!(
        s.image_spans[0].image.as_bytes(0).unwrap(),
        &[51, 34, 17, 255]
    );
    assert_eq!(s.image_spans[0].cols, 2);
}

#[test]
fn iip_uses_viewport_percent_pixel_and_cell_dimensions() {
    for (params, size) in [
        ("width=25%;height=45px;preserveAspectRatio=0", (5, 3)),
        ("height=32px", (4, 2)),
        ("width=2;name=YWJj", (2, 1)),
    ] {
        let e = engine();
        e.image_cell_size(8., 16., 2.);
        e.feed_bytes(format!("\x1b]1337;MultipartFile=inline=1;{params}\x1b\\").as_bytes());
        e.feed_bytes(&iip_part(PNG));
        e.feed_bytes(END);
        let s = e.snapshot(false);
        let span = &s.image_spans[0];
        assert_eq!((span.cols, span.rows), size, "{params}");
    }
}

#[test]
fn clearing_history_releases_anonymous_images_but_keeps_live_and_addressable_ones() {
    let e = engine();
    e.feed_bytes(b"\x1b_Ga=t,i=7,f=24,s=1,v=1;/wAA\x1b\\");
    e.feed_bytes(b"\x1bP0;1q#2;2;100;0;0!4~\x1b\\");
    let image = Arc::downgrade(&e.snapshot(false).image_spans[0].image);
    e.clear_scrollback();
    assert!(image.upgrade().is_some());
    e.feed_bytes(&b"\r\n".repeat(8));
    assert!(e.snapshot(false).image_spans.is_empty());
    assert!(image.upgrade().is_some());
    e.clear_scrollback();
    assert!(image.upgrade().is_none());
    assert_eq!(e.inner.lock().images.bytes, 4);
    e.feed_bytes(b"\x1b_Ga=p,i=7;\x1b\\");
    assert_eq!(e.snapshot(false).image_spans.len(), 1);
}

#[test]
fn screen_erase_releases_unreachable_sixel_pixels() {
    for user_action in [false, true] {
        let e = engine();
        e.feed_bytes(b"\x1bP0;1q#2;2;100;0;0!4~\x1b\\\r\n");
        assert!(e.inner.lock().images.bytes > 0);
        if user_action {
            assert!(e.clear_viewport(true));
        } else {
            e.feed_bytes(b"\x1b[2J\x1b[3J");
        }
        let inner = e.inner.lock();
        assert_eq!(inner.images.bytes, 0);
        assert!(inner.images.markers.is_empty());
    }
}
