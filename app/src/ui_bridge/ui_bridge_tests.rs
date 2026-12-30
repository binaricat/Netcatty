use super::*;

#[cfg(test)]
mod tests {
    use super::{
        ActiveResizeDrag, HOST_TREE_MAX_W, HOST_TREE_MIN_W, LayoutDimensions,
        NOTES_SIDEBAR_DEFAULT_W, NOTES_SIDEBAR_MAX_W, NOTES_SIDEBAR_MIN_W, ResizeTarget, SFTP_SPLIT_MAX_RATIO,
        SFTP_SPLIT_MIN_RATIO, SFTP_TRANSFER_MAX_H, SFTP_TRANSFER_MIN_H, SIDE_PANEL_MAX_H,
        SIDE_PANEL_MAX_W, SIDE_PANEL_MIN_H, SIDE_PANEL_MIN_W, VAULT_ASIDE_MAX_W,
        VAULT_ASIDE_MIN_W, VAULT_SIDEBAR_MAX_W, VAULT_SIDEBAR_MIN_W, apply_resize_drag,
        to_ui_tokens,
    };
    use crate::theme::{
        AccentMode, DEFAULT_CUSTOM_ACCENT, DEFAULT_DARK_UI_THEME, DEFAULT_LIGHT_UI_THEME,
        NetcattyTokens, ResolvedThemeMode,
    };

    #[test]
    fn to_ui_tokens_maps_all_19_tokens_for_light_and_dark() {
        let light = NetcattyTokens::resolve(
            ResolvedThemeMode::Light,
            DEFAULT_LIGHT_UI_THEME,
            AccentMode::Theme,
            DEFAULT_CUSTOM_ACCENT,
        );
        let ui_light = to_ui_tokens(&light);
        assert!(!ui_light.is_dark);
        assert_eq!(ui_light.background, light.background);
        assert_eq!(ui_light.foreground, light.foreground);
        assert_eq!(ui_light.card, light.card);
        assert_eq!(ui_light.card_foreground, light.card_foreground);
        assert_eq!(ui_light.popover, light.popover);
        assert_eq!(ui_light.popover_foreground, light.popover_foreground);
        assert_eq!(ui_light.primary, light.primary);
        assert_eq!(ui_light.primary_foreground, light.primary_foreground);
        assert_eq!(ui_light.secondary, light.secondary);
        assert_eq!(ui_light.secondary_foreground, light.secondary_foreground);
        assert_eq!(ui_light.muted, light.muted);
        assert_eq!(ui_light.muted_foreground, light.muted_foreground);
        assert_eq!(ui_light.accent, light.accent);
        assert_eq!(ui_light.accent_foreground, light.accent_foreground);
        assert_eq!(ui_light.destructive, light.destructive);
        assert_eq!(ui_light.destructive_foreground, light.destructive_foreground);
        assert_eq!(ui_light.border, light.border);
        assert_eq!(ui_light.input, light.input);
        assert_eq!(ui_light.ring, light.ring);

        let dark = NetcattyTokens::resolve(
            ResolvedThemeMode::Dark,
            DEFAULT_DARK_UI_THEME,
            AccentMode::Theme,
            DEFAULT_CUSTOM_ACCENT,
        );
        let ui_dark = to_ui_tokens(&dark);
        assert!(ui_dark.is_dark);
        assert_eq!(ui_dark.background, dark.background);
        assert_eq!(ui_dark.card, dark.card);
        assert_eq!(ui_dark.input, dark.input);
        assert_eq!(ui_dark.ring, dark.ring);
    }

    #[test]
    fn every_resize_handle_updates_monotonically_and_clamps() {
        let mut dims = LayoutDimensions::default();

        // 1. Vault left sidebar
        let d = ActiveResizeDrag {
            target: ResizeTarget::VaultSidebar,
            start_pos: 208.0,
            start_value: 208.0,
            container_extent: 1280.0,
        };
        apply_resize_drag(&mut dims, &d, 260.0, 0.0);
        assert_eq!(dims.vault_sidebar_width, 260.0);
        apply_resize_drag(&mut dims, &d, 900.0, 0.0);
        assert_eq!(dims.vault_sidebar_width, VAULT_SIDEBAR_MAX_W);
        apply_resize_drag(&mut dims, &d, -50.0, 0.0);
        assert_eq!(dims.vault_sidebar_width, VAULT_SIDEBAR_MIN_W);

        // 2. Vault right aside (left edge drags left to widen)
        let d = ActiveResizeDrag {
            target: ResizeTarget::VaultAside,
            start_pos: 860.0,
            start_value: 420.0,
            container_extent: 1280.0,
        };
        apply_resize_drag(&mut dims, &d, 760.0, 0.0);
        assert_eq!(dims.vault_aside_width, 520.0);
        apply_resize_drag(&mut dims, &d, 100.0, 0.0);
        assert_eq!(dims.vault_aside_width, VAULT_ASIDE_MAX_W);
        apply_resize_drag(&mut dims, &d, 1200.0, 0.0);
        assert_eq!(dims.vault_aside_width, VAULT_ASIDE_MIN_W);

        let plugin = ActiveResizeDrag { target: ResizeTarget::PluginAi, ..d };
        for (x, expected) in [(760., 520.), (100., 680.), (1200., 320.)] {
            apply_resize_drag(&mut dims, &plugin, x, 0.);
            assert_eq!(dims.plugin_ai_width, expected);
        }
        assert_eq!(dims.vault_aside_width, VAULT_ASIDE_MIN_W);

        // 3. Notes sidebar
        let d = ActiveResizeDrag {
            target: ResizeTarget::NotesSidebar,
            start_pos: NOTES_SIDEBAR_DEFAULT_W,
            start_value: NOTES_SIDEBAR_DEFAULT_W,
            container_extent: 1280.0,
        };
        assert_eq!(LayoutDimensions::default().notes_sidebar_width, NOTES_SIDEBAR_DEFAULT_W);
        apply_resize_drag(&mut dims, &d, 340.0, 0.0);
        assert_eq!(dims.notes_sidebar_width, 340.0);
        apply_resize_drag(&mut dims, &d, 900.0, 0.0);
        assert_eq!(dims.notes_sidebar_width, NOTES_SIDEBAR_MAX_W);
        apply_resize_drag(&mut dims, &d, 10.0, 0.0);
        assert_eq!(dims.notes_sidebar_width, NOTES_SIDEBAR_MIN_W);

        // 4. Terminal HostTree sidebar
        let d = ActiveResizeDrag {
            target: ResizeTarget::HostTree,
            start_pos: 220.0,
            start_value: 220.0,
            container_extent: 1280.0,
        };
        apply_resize_drag(&mut dims, &d, 280.0, 0.0);
        assert_eq!(dims.host_tree_width, 280.0);
        apply_resize_drag(&mut dims, &d, 600.0, 0.0);
        assert_eq!(dims.host_tree_width, HOST_TREE_MAX_W);
        apply_resize_drag(&mut dims, &d, 20.0, 0.0);
        assert_eq!(dims.host_tree_width, HOST_TREE_MIN_W);

        // 5. SidePanel Right / Left / Bottom
        let d_right = ActiveResizeDrag {
            target: ResizeTarget::SidePanelRight,
            start_pos: 920.0,
            start_value: 360.0,
            container_extent: 1280.0,
        };
        apply_resize_drag(&mut dims, &d_right, 800.0, 0.0);
        assert_eq!(dims.side_panel_width, 480.0);
        apply_resize_drag(&mut dims, &d_right, 1500.0, 0.0);
        assert_eq!(dims.side_panel_width, SIDE_PANEL_MIN_W);

        let d_left = ActiveResizeDrag {
            target: ResizeTarget::SidePanelLeft,
            start_pos: 360.0,
            start_value: 360.0,
            container_extent: 1280.0,
        };
        apply_resize_drag(&mut dims, &d_left, 500.0, 0.0);
        assert_eq!(dims.side_panel_width, 500.0);
        apply_resize_drag(&mut dims, &d_left, 2000.0, 0.0);
        assert_eq!(dims.side_panel_width, SIDE_PANEL_MAX_W);

        let d_bottom = ActiveResizeDrag {
            target: ResizeTarget::SidePanelBottom,
            start_pos: 520.0,
            start_value: 280.0,
            container_extent: 800.0,
        };
        apply_resize_drag(&mut dims, &d_bottom, 0.0, 420.0);
        assert_eq!(dims.side_panel_height, 380.0);
        apply_resize_drag(&mut dims, &d_bottom, 0.0, 900.0);
        assert_eq!(dims.side_panel_height, SIDE_PANEL_MIN_H);
        apply_resize_drag(&mut dims, &d_bottom, 0.0, -900.0);
        assert_eq!(dims.side_panel_height, SIDE_PANEL_MAX_H);

        // 6. SFTP Split Ratio & Transfer Queue Height
        let d_sftp = ActiveResizeDrag {
            target: ResizeTarget::SftpSplit,
            start_pos: 500.0,
            start_value: 0.50,
            container_extent: 1000.0,
        };
        apply_resize_drag(&mut dims, &d_sftp, 650.0, 0.0);
        assert!((dims.sftp_split_ratio - 0.65).abs() < 1e-4);
        apply_resize_drag(&mut dims, &d_sftp, 1500.0, 0.0);
        assert_eq!(dims.sftp_split_ratio, SFTP_SPLIT_MAX_RATIO);
        apply_resize_drag(&mut dims, &d_sftp, -500.0, 0.0);
        assert_eq!(dims.sftp_split_ratio, SFTP_SPLIT_MIN_RATIO);

        let d_q = ActiveResizeDrag {
            target: ResizeTarget::SftpTransferQueue,
            start_pos: 600.0,
            start_value: 210.0,
            container_extent: 800.0,
        };
        apply_resize_drag(&mut dims, &d_q, 0.0, 500.0);
        assert_eq!(dims.sftp_transfer_height, 310.0);
        apply_resize_drag(&mut dims, &d_q, 0.0, 900.0);
        assert_eq!(dims.sftp_transfer_height, SFTP_TRANSFER_MIN_H);
        apply_resize_drag(&mut dims, &d_q, 0.0, 0.0);
        assert_eq!(dims.sftp_transfer_height, SFTP_TRANSFER_MAX_H);
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod window_input_tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn resize_preview_lives_in_its_window_and_commits_only_its_handle() {
        let mut app = TestAppContext::single();
        let mut other_app = app.clone();
        let first = app.add_empty_window();
        let second = other_app.add_empty_window();
        let a = first.update(|w, _| w.window_handle().window_id());
        let b = second.update(|w, _| w.window_handle().window_id());
        let at = |x: f32| point(px(x), px(12.));
        second.update(|_, cx| {
            ResizeLayoutGlobal::begin_drag(a, ResizeTarget::HostTree, at(218.001), 220., 1280., cx);
            ResizeLayoutGlobal::update_drag(a, at(290.002), cx);
            assert_eq!(ResizeLayoutGlobal::snapshot(a, cx).dims.host_tree_width, 292.);
            assert_eq!(ResizeLayoutGlobal::snapshot(b, cx).dims.host_tree_width, 220.);
            assert_eq!(ResizeLayoutGlobal::end_drag(b, cx), None);
            ResizeLayoutGlobal::begin_drag(b, ResizeTarget::VaultSidebar, at(208.), 208., 1280., cx);
            ResizeLayoutGlobal::update_drag(b, at(248.), cx);
            assert_eq!(ResizeLayoutGlobal::end_drag(b, cx), Some(ResizeTarget::VaultSidebar));
            assert_eq!(ResizeLayoutGlobal::end_drag(a, cx), Some(ResizeTarget::HostTree));
            let dims = ResizeLayoutGlobal::snapshot(b, cx).dims;
            assert_eq!((dims.host_tree_width, dims.vault_sidebar_width), (292., 248.));

            ResizeLayoutGlobal::begin_drag(a, ResizeTarget::HostTree, at(290.), 292., 1280., cx);
            ResizeLayoutGlobal::update_drag(a, at(330.), cx);
        });
        first.update(|w, _| w.remove_window());
        second.run_until_parked();
        second.update(|_, cx| {
            assert!(WindowState::<WindowResize>::get(a, cx).is_none());
            assert_eq!(ResizeLayoutGlobal::snapshot(b, cx).dims.host_tree_width, 292.);
        });
        other_app.quit();
    }

    #[::core::prelude::v1::test]
    fn registered_inputs_and_subscriptions_belong_to_their_native_window() {
        let mut config = test_scheduler::TestSchedulerConfig::with_seed(0);
        config.randomize_order = false;
        let scheduler = std::sync::Arc::new(test_scheduler::TestScheduler::new(config));
        let dispatcher = gpui_kit::TestDispatcher::from_scheduler(scheduler);
        let mut app = TestAppContext::build(dispatcher, None);
        app.update(|cx| {
            gpui_kit::init(cx);
            netcatty_ui::init_markdown_editor(cx);
        });
        let mut peer_app = app.clone();
        let first = app.add_empty_window();
        let second = peer_app.add_empty_window();
        let register = |window: &mut Window, cx: &mut App, value: &str| {
            UiInputRegistry::ensure("field.text", value, "", window, cx);
            UiInputRegistry::ensure_textarea("field.lines", value, "", window, cx);
            UiInputRegistry::ensure_code_editor("field.code", value, "bash", false, window, cx);
            window.window_handle().window_id()
        };
        let a = first.update(|w, cx| register(w, cx, "A"));
        let b = second.update(|w, cx| register(w, cx, "B"));
        second.update(|_, cx| {
            for key in ["field.text", "field.lines", "field.code"] {
                assert_eq!(UiInputRegistry::value(a, key, cx), "A");
                assert_eq!(UiInputRegistry::value(b, key, cx), "B");
            }
            UiInputRegistry::remove_prefix(a, "field.", cx);
            assert!(WindowState::<UiInputRegistry>::get(a, cx).unwrap().subscriptions.is_empty());
            assert_eq!(WindowState::<UiInputRegistry>::get(b, cx).unwrap().subscriptions.len(), 3);
        });
        first.update(|w, _| w.remove_window());
        second.run_until_parked();
        second.update(|_, cx| {
            assert!(WindowState::<UiInputRegistry>::get(a, cx).is_none());
            assert_eq!(UiInputRegistry::value(b, "field.text", cx), "B");
        });
        peer_app.quit();
    }
}
