use super::*;

#[cfg(test)]
mod tests {
    use gpui_kit::{BoxShadow, Styled, div, px};
    use netcatty_ui::card::vault_item_surface;

    use super::{
        OFFICIAL_ROOT_RADIUS_PX, VAULT_DROPDOWN_ITEM_RADIUS, VAULT_DROPDOWN_PADDING,
        VAULT_DROPDOWN_RADIUS, VAULT_NEW_HOST_EXPANDED_MAX_W,
        VAULT_SESSION_ACTIONS_EXPANDED_MAX_W, VAULT_SURFACE_RADIUS, VAULT_TOOLBAR_BUTTON_RADIUS,
        VAULT_TOOLBAR_COLLAPSE_MS, toolbar_collapse_metrics, vault_new_host_split_radii,
    };
    use crate::chrome::protocol_visuals::TINTED_ICON_WELL_RADIUS;
    use crate::chrome::vault::host_collection::{
        VAULT_GRID_CARD_RADIUS, VAULT_LIST_ROW_RADIUS,
    };
    use crate::theme::NetcattyTokens;

    /// Count corner pixels on row `dy` whose SDF coverage is below 50% for a circular corner of `radius`.
    fn corner_top_row_inset_px(radius: f32) -> usize {
        let mut inset = 0usize;
        for dx in 0..=(radius.ceil() as usize) {
            let cx = (radius - (dx as f32 + 0.5)).max(0.0);
            let cy = (radius - 0.5).max(0.0);
            let sdf = cx.hypot(cy) - radius;
            let alpha = (0.5 - sdf).clamp(0.0, 1.0);
            if alpha < 0.5 {
                inset += 1;
            }
        }
        inset
    }

    #[test]
    fn vault_item_surface_matches_host_shadow_and_preserves_grid_and_list_radii() {
        assert_eq!(VAULT_SURFACE_RADIUS, 12.0);
        assert_eq!(VAULT_GRID_CARD_RADIUS, 12.0);
        assert_eq!(VAULT_LIST_ROW_RADIUS, 8.0);
        assert_eq!(VAULT_DROPDOWN_RADIUS, 6.0);
        assert_eq!(VAULT_DROPDOWN_PADDING, 4.0);
        assert_eq!(VAULT_DROPDOWN_ITEM_RADIUS, 6.0);
        assert_eq!(TINTED_ICON_WELL_RADIUS, 6.0);

        // Official Electron `--radius: 0.65rem` (10.4px) and `--radius-md: calc(var(--radius) - 2px)` (8.4px).
        assert!((OFFICIAL_ROOT_RADIUS_PX - 10.4).abs() < 1e-4);
        assert!((VAULT_TOOLBAR_BUTTON_RADIUS - 8.4).abs() < 1e-4);
        assert_ne!(VAULT_TOOLBAR_BUTTON_RADIUS, 0.0);
        assert_ne!(VAULT_TOOLBAR_BUTTON_RADIUS, 4.0);
        // Rendered top-row corner inset matches ~6px (vs 4px when using stock Tailwind 6.0px).
        assert_eq!(corner_top_row_inset_px(VAULT_TOOLBAR_BUTTON_RADIUS), 6);
        assert_eq!(corner_top_row_inset_px(6.0), 4);

        let (outer_r, left_r, right_r) = vault_new_host_split_radii();
        assert_eq!(outer_r, VAULT_TOOLBAR_BUTTON_RADIUS);
        assert_eq!(left_r, VAULT_TOOLBAR_BUTTON_RADIUS);
        assert_eq!(right_r, VAULT_TOOLBAR_BUTTON_RADIUS);

        for tokens in [NetcattyTokens::midnight(), NetcattyTokens::snow()] {
            let mut card = vault_item_surface(div(), tokens.card, tokens.border, tokens.foreground);
            let style = card.style();
            let shadow = BoxShadow::new(px(0.), px(4.), tokens.foreground.alpha(0.06))
                .blur_radius(px(12.));
            assert_eq!(style.box_shadow, Some(vec![shadow]));
            assert_eq!(style.border_color, Some(tokens.border.alpha(0.8)));
        }
    }

    #[test]
    fn vault_toolbar_auto_collapse_and_expand_metrics() {
        assert_eq!(VAULT_TOOLBAR_COLLAPSE_MS, 200);
        assert_eq!(VAULT_NEW_HOST_EXPANDED_MAX_W, 260.0);
        assert_eq!(VAULT_SESSION_ACTIONS_EXPANDED_MAX_W, 320.0);

        // Collapsing (`is_host_aside_open = true`): start -> mid -> collapsed
        let (w0, op0, ml0) = toolbar_collapse_metrics(true, 0.0, 260.0, 12.0);
        assert_eq!((w0, op0, ml0), (260.0, 1.0, 0.0));
        let (wm, opm, mlm) = toolbar_collapse_metrics(true, 0.5, 260.0, 12.0);
        assert_eq!((wm, opm, mlm), (130.0, 0.5, -6.0));
        let (w1, op1, ml1) = toolbar_collapse_metrics(true, 1.0, 260.0, 12.0);
        assert_eq!((w1, op1, ml1), (0.0, 0.0, -12.0));

        // Expanding (`is_host_aside_open = false`): collapsed -> expanded
        let (ew0, eop0, eml0) = toolbar_collapse_metrics(false, 0.0, 320.0, 12.0);
        assert_eq!((ew0, eop0, eml0), (0.0, 0.0, -12.0));
        let (ew1, eop1, eml1) = toolbar_collapse_metrics(false, 1.0, 320.0, 12.0);
        assert_eq!((ew1, eop1, eml1), (320.0, 1.0, 0.0));
    }

    #[test]
    fn toolbar_collapse_anim_plays_200ms_ease_in_out_both_ways_even_after_slow_mount() {
        use std::time::{Duration, Instant};

        use super::ToolbarCollapseAnim;

        let t0 = Instant::now();
        let mut anim = ToolbarCollapseAnim::expanded();
        assert!(!anim.is_animating());
        assert_eq!(anim.sample(t0), 1.0);

        // Trigger collapse when aside opens.
        anim.trigger(true, t0);
        assert!(anim.is_animating());
        // Frame 0 stays at 1.0 even if first mount takes 250ms on software Vulkan.
        let t_mount_done = t0 + Duration::from_millis(250);
        assert_eq!(anim.sample(t_mount_done), 1.0);

        // Frame 1 advances PendingStart -> Running (seeded by 16ms) and plays smoothly over 200ms.
        assert!(anim.advance(t_mount_done));
        let o1 = anim.sample(t_mount_done);
        let o_mid = anim.sample(t_mount_done + Duration::from_millis(84)); // 100ms total
        let o_late = anim.sample(t_mount_done + Duration::from_millis(134)); // 150ms total
        assert!(o1 > 0.90 && o1 < 1.0, "expected smooth start, got {o1}");
        assert!((o_mid - 0.5).abs() < 0.02, "expected ~0.5 at midpoint, got {o_mid}");
        assert!(o_late > 0.05 && o_late < 0.25, "expected smooth tail, got {o_late}");

        // Settles cleanly at 0.0 once 200ms elapses.
        let t_end = t_mount_done + Duration::from_millis(200);
        assert!(!anim.advance(t_end));
        assert!(!anim.is_animating());
        assert_eq!(anim.sample(t_end), 0.0);

        // Trigger expand when aside closes — mirrors smoothly back to 1.0.
        anim.trigger(false, t_end);
        assert!(anim.is_animating());
        assert_eq!(anim.sample(t_end), 0.0);
        assert!(anim.advance(t_end + Duration::from_millis(16)));
        let e_mid = anim.sample(t_end + Duration::from_millis(100));
        assert!((e_mid - 0.5).abs() < 0.02, "expected ~0.5 on expand midpoint, got {e_mid}");
        assert!(!anim.advance(t_end + Duration::from_millis(220)));
        assert_eq!(anim.sample(t_end + Duration::from_millis(220)), 1.0);
    }

    /// Port of `VaultPageHeader.test.ts:10-17` & `VaultViewLayout.tsx` group dialogs (`02a-091`, `02a-165`).
    #[test]
    fn vault_header_wraps_and_group_dialogs_validate_paths() {
        use super::{filter_move_target_group_paths, validate_rename_group_input};

        let border = NetcattyTokens::midnight().border;
        let mut header = netcatty_ui::vault::vault_toolbar(border);
        let style = header.style();
        assert_eq!(style.flex_wrap, Some(gpui_kit::FlexWrap::Wrap));
        assert_eq!(style.border_color, Some(border.alpha(0.40)));
        assert_eq!(style.border_widths.bottom, Some(gpui_kit::px(1.).into()));
        assert!(style.border_widths.top.is_none());
        assert!(style.border_widths.left.is_none());
        assert!(style.border_widths.right.is_none());
        let src = include_str!("toolbar.rs");
        assert!(src.contains("VaultModal::Serial"), "vault serial button must open SerialConnectModal");

        let existing = ["Staging".to_string()];
        for (name, key) in [
            (" ", "vault.groups.errors.required"),
            ("a/b", "vault.groups.errors.invalidChars"),
            ("Staging", "vault.groups.errors.duplicatePath"),
        ] {
            assert_eq!(validate_rename_group_input("Production", name, &existing), Err(key));
        }

        // Move target hides implicit General unless explicitly in custom_groups or has General/* child
        let all_implicit = vec!["General".to_string(), "Production".to_string()];
        assert_eq!(
            filter_move_target_group_paths(&all_implicit, &["Production".to_string()]),
            vec!["Production".to_string()]
        );
        let all_with_child = vec!["General".to_string(), "General/Sub".to_string()];
        assert_eq!(
            filter_move_target_group_paths(&all_with_child, &[]),
            vec!["General".to_string(), "General/Sub".to_string()]
        );
    }
}
