use super::*;
use std::prelude::v1::test;

#[test]
fn asset_and_rate_limit_security_policy() {
    // Non-asset image URLs & path traversal rejected (`PluginRemoteSurface.test.tsx`)
    assert!(validate_asset_src("asset:icons/logo.png").is_ok());
    assert!(validate_asset_src("https://evil.test/x.png").is_err());
    assert!(validate_asset_src("data:image/svg+xml;base64,PHN2Zz4=").is_err());
    assert!(validate_asset_src("asset:../secret.png").is_err());

    let mut cache = PluginAssetResourceCache::default();
    cache.insert("asset:icons/logo.png", vec![1, 2]).unwrap();
    assert_eq!(cache.get("asset:icons/logo.png"), Some([1, 2].as_slice()));
    cache.clear();
    assert!(cache.get("asset:icons/logo.png").is_none());

    // 120 updates/sec rate limiter
    let mut rl = PluginSurfaceRateLimiter::default();
    let t0 = Instant::now();
    for _ in 0..PLUGIN_UI_MAX_UPDATES_PER_SEC {
        assert!(rl.record_update(t0).is_ok());
    }
    assert_eq!(
        rl.record_update(t0),
        Err(SurfaceValidationError::RateLimitExceeded)
    );
    assert!(rl.record_update(t0 + Duration::from_secs(2)).is_ok());
}

#[test]
fn settled_local_input_reconciliation_prevents_stale_clobber() {
    let mut buf = LocalInputBuffer::default();
    buf.record_local_input("input-1", "hello world".to_string(), 5);
    // Stale remote update with ack_seq=3 must NOT clobber local typing
    assert_eq!(buf.reconcile_text("input-1", "hello", 3), "hello world");
    // Once ack_seq >= 5 (`settled == true`), remote value takes effect
    assert_eq!(
        buf.reconcile_text("input-1", "hello world!", 5),
        "hello world!"
    );

    buf.record_local_input("input-1", "unmounted".to_string(), 9);
    buf.on_node_unmounted("input-1");
    assert_eq!(buf.reconcile_text("input-1", "new", 1), "new");

    buf.record_local_checked("chk-1", true, 2);
    assert!(buf.reconcile_checked("chk-1", false, 1));
    assert!(!buf.reconcile_checked("chk-1", false, 2));
}

#[test]
fn retained_view_cache_enforces_16_instances_5min_ttl_and_plugin_teardown() {
    let mut cache = RetainedPluginViewCache::default();
    let t0 = Instant::now();
    for i in 0..20 {
        let id = format!("inst-{i}");
        let reused = cache
            .activate(
                id.clone(),
                "com.acme.db".to_string(),
                "1.0.0".to_string(),
                "v1".to_string(),
                PluginViewStateScope::Tab,
                None,
                t0 + Duration::from_secs(i as u64),
            )
            .unwrap();
        assert!(!reused);
        cache.hide(&id, t0 + Duration::from_secs(i as u64));
    }
    assert_eq!(cache.len(), PLUGIN_UI_MAX_RETAINED_INSTANCES);

    // 16 KiB params guard
    let big = serde_json::Value::String("x".repeat(PLUGIN_UI_MAX_ACTIVATE_PARAMS_BYTES + 10));
    assert!(matches!(
        cache.activate(
            "inst-big".to_string(),
            "p".to_string(),
            "1".to_string(),
            "v".to_string(),
            PluginViewStateScope::Window,
            Some(&big),
            t0,
        ),
        Err(SurfaceValidationError::ActivateParamsTooLarge(_))
    ));

    // 5-minute idle TTL eviction
    let evicted = cache.evict_expired(t0 + Duration::from_secs(PLUGIN_UI_IDLE_TTL_SECS + 30));
    assert_eq!(evicted, PLUGIN_UI_MAX_RETAINED_INSTANCES);
    assert!(cache.is_empty());
    cache.activate("global".into(), "plugin".into(), "1".into(), "view".into(),
        PluginViewStateScope::Global, None, t0).unwrap();
    cache.set_state("plugin", "view", PluginViewStateScope::Global, serde_json::json!(1));
    assert_eq!(cache.get_state("plugin", "view", PluginViewStateScope::Global), Some(&serde_json::json!(1)));
    assert_eq!(cache.get_state("plugin", "view", PluginViewStateScope::Tab), None);
    assert_eq!(cache.dispose_plugin("plugin"), 1);
}

#[test]
fn popover_position_flips_vertically_and_clamps_to_viewport() {
    let anchor_bottom = RectF {
        left: 100.0,
        top: 720.0,
        width: 80.0,
        height: 30.0,
    };
    let pos = compute_popover_position(
        Some(anchor_bottom),
        None,
        (200.0, 150.0),
        (1000.0, 800.0),
        PopoverPlacement::BottomStart,
        6.0,
        8.0,
    );
    assert!(pos.flipped_vertical);
    assert!((pos.top - (720.0 - 150.0 - 6.0)).abs() < 0.01);

    for placement in [PopoverPlacement::TopStart, PopoverPlacement::TopEnd, PopoverPlacement::BottomEnd] {
        let p = compute_popover_position(Some(anchor_bottom), None, (200., 150.), (1000., 800.), placement, 6., 8.);
        assert!(p.left >= 8. && p.left + 200. <= 992.);
        assert!(p.top >= 8. && p.top + 150. <= 792.);
    }

    // Cursor clamped inside right edge
    let cpos = compute_popover_position(
        None,
        Some((950.0, 100.0)),
        (200.0, 120.0),
        (1000.0, 800.0),
        PopoverPlacement::BottomStart,
        4.0,
        8.0,
    );
    assert!((cpos.left - (1000.0 - 200.0 - 8.0)).abs() < 0.01);
}

#[test]
fn rounded_surface_corner_mask_aligns_to_surface_arc_and_leaves_interior_transparent() {
    // Surface outer bounds: [100, 50, 800, 600] with 1px border -> inner clip [101, 51, 798, 598].
    let inner = Bounds {
        origin: point(px(101.0), px(51.0)),
        size: size(px(798.0), px(598.0)),
    };
    let outer_bg: Hsla = rgb(0x161922).into();
    let q = rounded_surface_corner_mask_quad(inner, 12.0, 1.0, outer_bg);

    assert!(q.background.is_transparent());
    assert_eq!(q.border_color, outer_bg);
    assert_eq!(q.border_widths, Edges::all(px(12.0)));
    assert_eq!(q.corner_radii, Corners::all(px(23.5)));

    // Mask origin + corner_radius must land on the exact surface corner circle center (100+12, 50+12).
    let center_x = q.bounds.origin.x + q.corner_radii.top_left;
    let center_y = q.bounds.origin.y + q.corner_radii.top_left;
    assert!((center_x.as_f32() - 112.0).abs() < 1e-4);
    assert!((center_y.as_f32() - 62.0).abs() < 1e-4);

    // Mask inner border edge lands at surface + 0.5px (midline of the 1px border) so interior
    // straight edges and pixels inside the 11px inner corner arc receive 0.0 alpha.
    let inner_left = q.bounds.origin.x + q.border_widths.left;
    let inner_right = q.bounds.right() - q.border_widths.right;
    let inner_top = q.bounds.origin.y + q.border_widths.top;
    let inner_bottom = q.bounds.bottom() - q.border_widths.bottom;
    assert!((inner_left.as_f32() - 100.5).abs() < 1e-4);
    assert!((inner_right.as_f32() - 899.5).abs() < 1e-4);
    assert!((inner_top.as_f32() - 50.5).abs() < 1e-4);
    assert!((inner_bottom.as_f32() - 649.5).abs() < 1e-4);
}
