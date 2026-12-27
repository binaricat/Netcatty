use super::*;

fn engine() -> TerminalEngine {
    let engine = TerminalEngine::new(40, 8, 10);
    engine.configure_images(ImageOptions {
        enabled: true,
        ..Default::default()
    });
    engine
}

fn send(engine: &TerminalEngine, payload: &str, expected: Option<&str>) {
    for byte in format!("\x1b_G{payload}\x1b\\").bytes() {
        engine.feed_bytes(&[byte]);
    }
    let replies: Vec<_> = engine
        .drain_side_events()
        .into_iter()
        .filter_map(|ev| match ev {
            TerminalSideEvent::PtyWrite(s) => Some(s),
            _ => None,
        })
        .collect();
    let want: Vec<_> = expected
        .map(|body| format!("\x1b_G{body}\x1b\\"))
        .into_iter()
        .collect();
    assert_eq!(replies, want, "{payload}");
}

#[test]
fn kitty_capability_queries_reply_without_rendering_or_retaining_images() {
    let e = engine();
    for (command, reply) in [
        ("a=q", Some("i=0;OK")),
        ("a=q,i=12;", Some("i=12;OK")),
        ("a=q,i=20,q=1", None),
        (
            "a=q,i=21,t=f;AAAA",
            Some("i=21;EINVAL:unsupported transmission medium"),
        ),
        (
            "a=q,i=22,q=1;AAAA",
            Some("i=22;EINVAL:width and height required for raw pixel data"),
        ),
        ("a=q,i=23,q=2;AAAA", None),
        (
            "a=q,i=24,f=32,s=1,v=1;AAAA",
            Some("i=24;EINVAL:insufficient pixel data"),
        ),
        (
            "a=q,i=4,I=3;",
            Some("i=4;EINVAL:cannot specify both i and I keys"),
        ),
        ("a=f,i=7;", Some("i=7;EINVAL:unsupported action")),
        ("a=q,i=5;!!!!", Some("i=5;EINVAL:invalid base64 data")),
        (
            "a=t,i=4,t=f;AAAA",
            Some("i=4;EINVAL:unsupported transmission medium"),
        ),
    ] {
        send(&e, command, reply);
    }
    assert_eq!(e.inner.lock().images.bytes, 0);
    assert!(e.snapshot(false).image_spans.is_empty());
}

#[test]
fn kitty_upload_and_placement_replies_include_ids_and_honor_quiet_levels() {
    let e = engine();
    send(&e, "a=t,i=1,f=24,s=1,v=1;/wAA", Some("i=1;OK"));
    send(&e, "a=p,i=1,p=44", Some("i=1,p=44;OK"));
    send(
        &e,
        "a=p,i=4,p=45,q=1",
        Some("i=4,p=45;ENOENT:image not found"),
    );
    send(&e, "a=p,i=4,p=45,q=2", None);
    send(&e, "a=T,i=2,f=24,s=1,v=1;/wAA", Some("i=2;OK"));
    assert_eq!(e.snapshot(false).image_spans.len(), 2);
    send(&e, "a=d,d=I,i=1", None);
    send(&e, "a=p,i=1,p=44", Some("i=1,p=44;ENOENT:image not found"));
    send(&e, "a=d,d=A", None);
    send(&e, "a=p,i=2", Some("i=2;ENOENT:image not found"));
    assert_eq!(e.inner.lock().images.bytes, 0);
}

#[test]
fn kitty_delete_all_does_not_erase_iip_or_sixel() {
    let e = engine();
    e.feed_bytes(b"\x1bP0;1q#2;2;100;0;0!4~\x1b\\\r\n");
    e.feed_bytes(b"\x1b]1337;File=inline=1;width=1;height=1:iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=\x07\r\n");
    let initial = e.inner.lock().images.bytes;
    assert_eq!(e.snapshot(false).image_spans.len(), 2);
    for selector in ["a", "A"] {
        send(&e, "a=T,i=3,q=1,f=24,s=1,v=1;/wAA", None);
        send(&e, "a=T,f=24,s=1,v=1;/wAA", None);
        assert_eq!(e.snapshot(false).image_spans.len(), 4);
        send(&e, &format!("a=d,d={selector}"), None);
        assert_eq!(e.snapshot(false).image_spans.len(), 2);
    }
    assert_eq!(e.inner.lock().images.bytes, initial);
}

#[test]
fn kitty_interleaved_uploads_follow_ids_and_delete_cancels_only_the_target() {
    let e = engine();
    for id in [7, 8, 9] {
        let first = if id == 9 { "AAAA" } else { "/wAA" };
        send(&e, &format!("a=t,i={id},f=24,s=2,v=1,m=1;{first}"), None);
    }
    send(&e, "a=d,d=I,i=7", None);
    send(&e, "a=p,i=7", Some("i=7;ENOENT:image not found"));
    send(&e, "i=8,m=0;AAAA", Some("i=8;OK"));
    send(&e, "i=9,m=0;/wAA", Some("i=9;OK"));
    send(&e, "a=p,i=8,p=81", Some("i=8,p=81;OK"));
    send(&e, "a=p,i=9,p=91", Some("i=9,p=91;OK"));
    let s = e.snapshot(false);
    assert_eq!(s.image_spans.len(), 2);
    assert_eq!(
        s.image_spans[0].image.as_bytes(0).unwrap(),
        [0, 0, 255, 255, 0, 0, 0, 255]
    );
    assert_eq!(
        s.image_spans[1].image.as_bytes(0).unwrap(),
        [0, 0, 0, 255, 0, 0, 255, 255]
    );
    send(&e, "a=t,i=6,f=24,s=2,v=1,m=1;/wAA", None);
    send(&e, "a=d,d=A", None);
    send(
        &e,
        "i=6,m=0;AAAA",
        Some("i=6;EINVAL:image rendering failed"),
    );
    assert_eq!(e.inner.lock().images.bytes, 0);
}

#[test]
fn kitty_interleaved_budget_and_disabled_protocol_are_session_local() {
    let e = engine();
    let options = ImageOptions {
        enabled: true,
        sequence_mb: 1,
        ..Default::default()
    };
    e.configure_images(options);
    // Neither frame alone hits the sequence limit, only their combined size.
    let bytes = "AAAA".repeat(139_999);
    for id in [1, 2] {
        e.feed_bytes(format!("\x1b_Ga=t,i={id},f=24,s=350,v=400,m=1;{bytes}\x1b\\").as_bytes());
    }
    send(&e, "a=d,d=I,i=1", None);
    send(
        &e,
        "i=2,m=0;AAAA",
        Some("i=2;EINVAL:image rendering failed"),
    );
    assert!(!e.has_inline_images());
    for id in 3..=35 {
        send(&e, &format!("a=t,i={id},f=24,s=2,v=1,m=1;/wAA"), None);
    }
    send(
        &e,
        "i=35,m=0;AAAA",
        Some("i=35;EINVAL:image rendering failed"),
    );
    send(&e, "i=3,m=0;AAAA", Some("i=3;OK"));
    assert!(!e.has_inline_images());
    assert_eq!(e.inner.lock().images.bytes, 8);
    send(&e, "a=p,i=3", Some("i=3;OK"));
    assert!(e.has_inline_images());
    e.configure_images(ImageOptions {
        kitty: false,
        ..options
    });
    send(&e, "a=q,i=1", None);
    send(&e, "a=T,i=1,f=24,s=1,v=1;/wAA", None);
    assert!(!e.has_inline_images());
    e.configure_images(options);
    send(
        &e,
        "i=4,m=0;AAAA",
        Some("i=4;EINVAL:image rendering failed"),
    );
    send(&e, "a=q,i=1", Some("i=1;OK"));
}

#[test]
fn kitty_delete_variants_drop_cached_id_and_reply_missing_afterwards() {
    let e = engine();
    for selector in [
        "a=d,d=i,i=8,p=23",
        "a=d,d=I,i=8",
        "a=d,d=a",
        "a=d,d=A",
        "a=d",
    ] {
        send(&e, "a=t,i=8,f=24,s=1,v=1;/wAA", Some("i=8;OK"));
        send(&e, "a=p,i=8,p=24", Some("i=8,p=24;OK"));
        assert!(e.has_inline_images());
        send(&e, selector, None);
        assert_eq!(e.inner.lock().images.bytes, 0, "{selector}");
        assert!(!e.has_inline_images());
        send(&e, "a=p,i=8,p=25", Some("i=8,p=25;ENOENT:image not found"));
        assert!(e.snapshot(false).image_spans.is_empty());
    }
}

#[test]
fn kitty_implicit_ids_advance_after_delete_and_reset_on_reconnect() {
    let e = engine();
    for id in [1, 2, 1] {
        send(&e, "a=t,f=24,s=1,v=1;/wAA", None);
        send(&e, &format!("a=p,i={id}"), Some(&format!("i={id};OK")));
        send(&e, "a=d", None);
        assert!(!e.has_inline_images());
        if id == 2 {
            e.prepare_reconnect();
        }
    }
}

#[test]
fn kitty_repeated_placements_keep_older_grid_tiles_but_invalidate_the_id() {
    let e = engine();
    send(&e, "a=T,i=9,f=24,s=1,v=1;/wAA", Some("i=9;OK"));
    send(&e, "a=p,i=9,p=1", Some("i=9,p=1;OK"));
    assert_eq!(e.snapshot(false).image_spans.len(), 2);
    send(&e, "a=d,d=i,i=9", None);
    send(&e, "a=p,i=9,p=2", Some("i=9,p=2;ENOENT:image not found"));
    let snapshot = e.snapshot(false);
    assert_eq!(snapshot.image_spans.len(), 1);
    assert_eq!(snapshot.image_spans[0].col, 0);
    assert!(e.has_inline_images());
}

#[test]
fn kitty_source_rectangle_and_scaled_limit_are_validated_before_placing() {
    let e = engine();
    e.configure_images(ImageOptions {
        enabled: true,
        megapixels: 1,
        ..Default::default()
    });
    e.image_cell_size(4., 6., 1.);
    send(&e, "a=t,i=1,f=24,s=2,v=2;/wAAAP8AAAD/////", Some("i=1;OK"));
    for cmd in [
        "x=2",
        "y=2",
        "c=1000,r=1000",
        "w=-1",
        "h=-1",
        "c=4294967295",
    ] {
        send(
            &e,
            &format!("a=p,i=1,{cmd}"),
            Some("i=1;EINVAL:image rendering failed"),
        );
        assert!(e.snapshot(false).image_spans.is_empty());
    }
    send(&e, "a=p,i=1,X=3,Y=5", Some("i=1;OK"));
    let s = e.snapshot(false);
    assert_eq!((s.image_spans[0].cols, s.image_spans[0].rows), (2, 2));
}

#[test]
fn kitty_placements_reuse_texture_with_independent_crop_scale_and_cell_offsets() {
    use gpui_kit::{point, px};
    let e = engine();
    e.image_cell_size(4., 6., 1.);
    send(&e, "a=t,i=1,f=24,s=2,v=2;/wAAAP8AAAD/////", Some("i=1;OK"));
    let image = e.inner.lock().images.entries[0].image.clone();
    // Same top-left and bottom-right source colors as the Chromium reference:
    // red/green in the first row, blue/white in the second.
    assert_eq!(
        image.as_bytes(0).unwrap(),
        [0, 0, 255, 255, 0, 255, 0, 255, 255, 0, 0, 255, 255, 255, 255, 255]
    );
    for (params, texture, visible) in [
        ("x=1,y=0,w=1,h=1", [-1, 0, 2, 2], [0, 0, 1, 1]),
        (
            "x=1,y=1,w=100,h=100,X=200,Y=200",
            [2, 4, 2, 2],
            [3, 5, 1, 1],
        ),
        (
            "x=0,y=1,w=1,h=1,c=2,r=1,X=1,Y=1",
            [1, -5, 16, 12],
            [1, 1, 7, 5],
        ),
        ("w=1,h=2,c=1", [0, 0, 8, 12], [0, 0, 4, 12]),
        ("X=3,Y=5", [3, 5, 2, 2], [3, 5, 2, 2]),
        ("C=1", [0, 0, 2, 2], [0, 0, 2, 2]),
    ] {
        send(&e, &format!("a=p,i=1,{params}"), Some("i=1;OK"));
        let s = e.snapshot(false);
        let span = s.image_spans.last().unwrap();
        assert!(Arc::ptr_eq(&image, &span.image));
        let (full, clip) = span
            .drawing
            .unwrap()
            .bounds(point(px(0.), px(0.)), px(4.), px(6.));
        for (bounds, expected) in [(full, texture), (clip, visible)] {
            let actual = [
                bounds.left(),
                bounds.top(),
                bounds.size.width,
                bounds.size.height,
            ]
            .map(|p| f32::from(p));
            assert_eq!(actual, expected.map(|v| v as f32), "{params}");
        }
    }
    let s = e.snapshot(false);
    assert_eq!(s.cursor_col, 7);
    assert_eq!(e.inner.lock().images.bytes, 16);
}

#[test]
fn kitty_direct_display_preserves_natural_height_and_clips_at_the_right_margin() {
    let e = engine();
    e.image_cell_size(4., 6., 1.);
    send(
        &e,
        "a=T,i=1,f=24,s=2,v=2,x=1;/wAAAP8AAAD/////",
        Some("i=1;OK"),
    );
    let s = e.snapshot(false);
    assert_eq!(s.image_spans.len(), 1);
    assert_eq!(s.cursor_row, 0);
    e.feed_bytes(b"\x1b[1;40H");
    send(&e, "a=p,i=1,c=3,r=1", Some("i=1;OK"));
    let s = e.snapshot(false);
    let span = s.image_spans.last().unwrap();
    assert_eq!((span.col, span.len), (39, 1));
    // Horizontal clipping must not squeeze a 3-cell image into one.
    let (_, visible) =
        span.drawing
            .unwrap()
            .bounds(Default::default(), gpui_kit::px(4.), gpui_kit::px(6.));
    assert_eq!(visible.size.width, gpui_kit::px(12.));
}

#[test]
fn kitty_bottom_placement_scrolls_then_restores_cursor_by_actual_history_growth() {
    for (rows, restore, history, x, y, base) in [
        (3, 1, 10, 2, 1, 2),
        (6, 1, 10, 2, 0, 5),
        (3, 0, 10, 3, 3, 2),
        (6, 0, 10, 3, 3, 5),
        (3, 1, 1, 2, 2, 1),
        (6, 1, 1, 2, 2, 1),
    ] {
        let e = TerminalEngine::new(20, 4, history);
        e.configure_images(ImageOptions {
            enabled: true,
            ..Default::default()
        });
        e.feed_bytes(b"\x1b[4;3H");
        send(
            &e,
            &format!("a=T,i=1,f=24,s=1,v=1,c=1,r={rows},C={restore};/wAA"),
            Some("i=1;OK"),
        );
        let s = e.snapshot(false);
        assert_eq!(
            (s.cursor_col, s.cursor_row, e.scroll_position().1),
            (x, y, base),
            "rows={rows},C={restore},history={history}"
        );
        assert_eq!(s.image_spans.len(), rows.min(4));
        assert_eq!(s.image_spans.last().unwrap().y, rows - 1);
        e.scroll_display(base);
        let first = e.snapshot(false).image_spans[0].y;
        assert_eq!(first, rows.saturating_sub(4 + base as usize));
        send(&e, "a=d,d=i,i=1", None);
        assert!(e.snapshot(false).image_spans.is_empty());
        e.scroll_to_bottom();
        assert!(e.snapshot(false).image_spans.is_empty());
    }
}

#[test]
fn kitty_extreme_vertical_stretch_rejects_before_scrolling() {
    let e = engine();
    e.image_cell_size(1., 1., 1.);
    e.feed_bytes(b"first");
    send(
        &e,
        "a=T,i=3,f=24,s=1,v=1,c=1,r=50000;/wAA",
        Some("i=3;EINVAL:image rendering failed"),
    );
    let s = e.snapshot(false);
    assert_eq!(
        (s.cursor_col, s.cursor_row, e.scroll_position().1),
        (5, 0, 0)
    );
    assert!(s.image_spans.is_empty());
}

#[test]
fn kitty_compressed_rgb_accepts_zlib_and_raw_deflate_with_complete_pixel_data() {
    for body in [
        "eJz7z8AAAAMAAQA=",
        "+8/AAAA=", // One red RGB pixel
        "eJz7z8DwnxEABv8CAA==",
        "+8/A8J8RAA==", // Two extra decoded bytes
    ] {
        let e = engine();
        send(
            &e,
            &format!("a=T,i=1,f=24,o=z,s=1,v=1;{body}"),
            Some("i=1;OK"),
        );
        let s = e.snapshot(false);
        assert_eq!(s.cursor_col, 1);
        assert_eq!(
            s.image_spans[0].image.as_bytes(0).unwrap(),
            [0, 0, 255, 255]
        );
        assert_eq!(e.inner.lock().images.bytes, 4);
    }
}

#[test]
fn kitty_compressed_rgb_rejects_truncated_streams_and_trailing_encoded_bytes() {
    for body in [
        "eJz7z8AAAAMAAQ==",
        "+8/AAA==",
        "eJz7z8AAAAMAAQAB",
        "+8/AAAAB",
    ] {
        let e = engine();
        send(
            &e,
            &format!("a=T,i=1,f=24,o=z,s=1,v=1;{body}"),
            Some("i=1;EINVAL:image rendering failed"),
        );
        let s = e.snapshot(false);
        assert_eq!(s.cursor_col, 0);
        assert!(s.image_spans.is_empty());
        assert_eq!(e.inner.lock().images.bytes, 0);
    }
}

#[test]
fn kitty_inflate_checks_output_budget_across_blocks() {
    use std::io::Write;
    for len in [8192, 8193, 65536] {
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        let pixels = vec![42; len];
        encoder.write_all(&pixels).unwrap();
        let encoded = encoder.finish().unwrap();
        assert_eq!(kitty::inflate(&encoded, len, true).unwrap(), pixels);
        assert!(kitty::inflate(&encoded, len - 1, true).is_none());
    }
}

#[test]
fn alternate_buffer_exit_drops_latest_placements_but_preserves_primary_tiles_and_uploads() {
    for mode in [47, 1047, 1049] {
        let e = engine();
        send(&e, "a=T,i=1,f=24,s=1,v=1;/wAA", Some("i=1;OK"));
        send(&e, "a=T,i=2,f=24,s=1,v=1;/wAA", Some("i=2;OK"));
        e.feed_bytes(format!("\x1b[?{mode}h").as_bytes());
        send(&e, "a=T,i=3,f=24,s=1,v=1;/wAA", Some("i=3;OK"));
        send(&e, "a=t,i=4,f=24,s=1,v=1;/wAA", Some("i=4;OK"));
        send(&e, "a=p,i=2", Some("i=2;OK"));
        // Exit and re-enter in a single read. Comparing the final mode alone
        // would leave the previous full-screen program's image IDs alive.
        e.feed_bytes(format!("\x1b[?{mode}l\x1b[?{mode}h").as_bytes());
        send(&e, "a=p,i=3", Some("i=3;ENOENT:image not found"));
        e.feed_bytes(format!("\x1b[?{mode}l").as_bytes());
        send(&e, "a=p,i=2", Some("i=2;ENOENT:image not found"));
        assert_eq!(e.snapshot(false).image_spans.len(), 2);
        assert_eq!(e.inner.lock().images.bytes, 12);
        send(&e, "a=p,i=1", Some("i=1;OK"));
        send(&e, "a=p,i=4", Some("i=4;OK"));
    }
}

#[test]
fn alternate_buffer_releases_repeated_tiles_without_blocking_hibernation() {
    let e = engine();
    e.feed_bytes(b"\x1b[?1049h");
    send(&e, "a=T,i=3,f=24,s=1,v=1;/wAA", Some("i=3;OK"));
    send(&e, "a=p,i=3", Some("i=3;OK"));
    send(&e, "a=d,d=i,i=3", None);
    assert!(e.has_inline_images());
    for b in b"\x1b[?1049l" {
        e.feed_bytes(&[*b]);
    }
    assert_eq!(e.inner.lock().images.bytes, 0);
    assert!(!e.has_inline_images());
}

#[test]
fn kitty_id_pressure_evicts_the_oldest_unplaced_uploads_before_visible_tiles() {
    let e = engine();
    send(&e, "a=T,i=1,f=24,s=1,v=1;/wAA", Some("i=1;OK"));
    for id in 2..=257 {
        send(&e, &format!("a=t,i={id},f=24,s=1,v=1,q=1;/wAA"), None);
    }
    assert_eq!(e.snapshot(false).image_spans.len(), 1);
    assert_eq!(e.inner.lock().images.bytes, 129 * 4);
    send(&e, "a=p,i=1", Some("i=1;OK"));
    send(&e, "a=p,i=2", Some("i=2;ENOENT:image not found"));
    send(&e, "a=p,i=129", Some("i=129;ENOENT:image not found"));
    send(&e, "a=p,i=130", Some("i=130;OK"));
    send(&e, "a=p,i=257", Some("i=257;OK"));
}

#[test]
fn kitty_id_pressure_keeps_the_hard_limit_when_no_upload_can_be_evicted() {
    let e = engine();
    for id in 1..=257 {
        if id % 35 == 0 {
            e.feed_bytes(b"\r\n");
        }
        e.feed_bytes(format!("\x1b_Ga=T,i={id},f=24,s=1,v=1,q=1;/wAA\x1b\\").as_bytes());
    }
    assert_eq!(e.inner.lock().images.bytes, 256 * 4);
    assert_eq!(e.snapshot(false).image_spans.len(), 256);
    send(&e, "a=p,i=1", Some("i=1;ENOENT:image not found"));
    send(&e, "a=p,i=2", Some("i=2;OK"));
}
