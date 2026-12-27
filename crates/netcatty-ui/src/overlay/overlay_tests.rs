use super::*;

#[cfg(test)]
mod tests {
    use super::{
        ASIDE_DEFAULT_WIDTH_PX, ASIDE_MAX_WIDTH_PX, ASIDE_MIN_WIDTH_PX, MENU_COLLISION_PADDING,
        NcAnchorRect, NcAsideLayout, NcAsidePanel, NcPopoverAlign, NcPopoverSide, NcPortalLayer,
        NcToastOptions, NcToastStore, NcToastVariant, TOAST_DURATION_ERROR_MS,
        TOAST_DURATION_INFO_MS, TOAST_DURATION_SUCCESS_MS, TOAST_DURATION_WARNING_MS,
        Z_CONTEXT_MENU, Z_DIALOG, Z_DIALOG_POPOVER, Z_POPOVER, Z_TOAST, clamp_aside_inline_width,
        clamp_context_menu_position, compute_anchored_popover_position,
        invoke_aside_action_menu_item_click, step_dropdown_index,
    };
    use crate::tokens::UiTokens;

    #[test]
    fn overlay_z_priorities_are_strictly_ordered() {
        assert!(Z_POPOVER > 0);
        assert!(Z_POPOVER < Z_DIALOG);
        assert!(Z_DIALOG < Z_DIALOG_POPOVER);
        assert!(Z_DIALOG_POPOVER < Z_CONTEXT_MENU);
        assert!(Z_CONTEXT_MENU < Z_TOAST);
        assert_eq!(NcPortalLayer::Default.priority(), Z_POPOVER);
        assert_eq!(NcPortalLayer::Dialog.priority(), Z_DIALOG_POPOVER);
        assert_eq!(NcPortalLayer::ContextMenu.priority(), Z_CONTEXT_MENU);
        assert_eq!(NcPortalLayer::Toast.priority(), Z_TOAST);
    }

    #[test]
    fn context_menu_position_clamps_to_official_collision_padding() {
        assert_eq!(MENU_COLLISION_PADDING, (36.0, 12.0, 12.0, 12.0));
        assert_eq!(
            clamp_context_menu_position(100.0, 120.0, 180.0, 200.0, 1200.0, 800.0),
            (100.0, 120.0)
        );
        assert_eq!(
            clamp_context_menu_position(0.0, 10.0, 180.0, 200.0, 1200.0, 800.0),
            (12.0, 36.0)
        );
        assert_eq!(
            clamp_context_menu_position(1150.0, 750.0, 180.0, 200.0, 1200.0, 800.0),
            (1200.0 - 180.0 - 12.0, 800.0 - 200.0 - 12.0)
        );
    }

    #[test]
    fn anchored_popover_flips_when_bottom_overflows_and_clamps_horizontally() {
        let anchor = NcAnchorRect {
            x: 1120.0,
            y: 740.0,
            width: 40.0,
            height: 32.0,
        };
        let p = compute_anchored_popover_position(
            anchor,
            240.0,
            200.0,
            1200.0,
            800.0,
            NcPopoverSide::Bottom,
            NcPopoverAlign::End,
            4.0,
            8.0,
        );
        assert_eq!(p.side, NcPopoverSide::Top);
        assert!(p.y + 200.0 <= anchor.y);
        assert!(p.x + 240.0 <= 1200.0 - 8.0);
        assert!(p.x >= 8.0);
    }

    #[test]
    fn aside_action_menu_closes_before_running_action_and_handles_missing_action() {
        // Port of components/aside-panel.test.ts:8-25
        let log = std::cell::RefCell::new(Vec::<&'static str>::new());
        let mut close = || log.borrow_mut().push("close");
        let mut action = || log.borrow_mut().push("action");
        invoke_aside_action_menu_item_click(Some(&mut close), Some(&mut action));
        assert_eq!(*log.borrow(), vec!["close", "action"]);

        log.borrow_mut().clear();
        let mut close_only = || log.borrow_mut().push("close");
        invoke_aside_action_menu_item_click(Some(&mut close_only), None);
        assert_eq!(*log.borrow(), vec!["close"]);
    }

    #[test]
    fn aside_panel_overlay_occludes_native_views_inline_does_not() {
        // Port of components/aside-panel.test.ts:27-34
        let tokens = UiTokens::dark_midnight();
        let overlay = NcAsidePanel::titleless("a", &tokens).layout(NcAsideLayout::Overlay);
        let inline = NcAsidePanel::titleless("b", &tokens).layout(NcAsideLayout::Inline);
        assert!(overlay.occludes_native_view());
        assert!(!inline.occludes_native_view());

        assert_eq!(clamp_aside_inline_width(100.0), ASIDE_MIN_WIDTH_PX);
        assert_eq!(clamp_aside_inline_width(999.0), ASIDE_MAX_WIDTH_PX);
        assert_eq!(clamp_aside_inline_width(450.0), 450.0);
        assert_eq!(clamp_aside_inline_width(f32::NAN), ASIDE_DEFAULT_WIDTH_PX);
    }

    #[test]
    fn toast_store_durations_queue_dismiss_and_persistent_zero_duration() {
        assert_eq!(NcToastVariant::Success.default_duration_ms(), TOAST_DURATION_SUCCESS_MS);
        assert_eq!(NcToastVariant::Error.default_duration_ms(), TOAST_DURATION_ERROR_MS);
        assert_eq!(NcToastVariant::Warning.default_duration_ms(), TOAST_DURATION_WARNING_MS);
        assert_eq!(NcToastVariant::Info.default_duration_ms(), TOAST_DURATION_INFO_MS);
        assert!(NcToastStore::should_auto_dismiss(3000));
        assert!(!NcToastStore::should_auto_dismiss(0));

        let mut store = NcToastStore::new();
        assert!(store.is_empty());
        let a = store.push(NcToastVariant::Success, "Saved", NcToastOptions::default());
        let b = store.push(NcToastVariant::Error, "Failed", NcToastOptions::persistent());
        assert_ne!(a.id, b.id);
        assert_eq!(a.duration_ms, 3000);
        assert_eq!(b.duration_ms, 0);
        assert_eq!(store.toasts().len(), 2);
        assert!(store.dismiss(a.id));
        assert!(!store.dismiss(a.id));
        assert_eq!(store.toasts().len(), 1);
        assert_eq!(store.toasts()[0].id, b.id);
    }

    #[test]
    fn dropdown_keyboard_step_wraps_cleanly() {
        assert_eq!(step_dropdown_index(None, 0, 1), None);
        assert_eq!(step_dropdown_index(None, 3, 1), Some(0));
        assert_eq!(step_dropdown_index(None, 3, -1), Some(2));
        assert_eq!(step_dropdown_index(Some(2), 3, 1), Some(0));
        assert_eq!(step_dropdown_index(Some(0), 3, -1), Some(2));
    }
}


#[cfg(test)]
mod dialog_lifetime {
    use gpui_kit::test::TestWindowExt;
    use super::*;

    struct Stack(usize);

    impl Render for Stack {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().children((0..self.0).map(|index| {
                NcDialog::new(("test-dialog", index), "Dialog", &UiTokens::light_snow())
            }))
        }
    }

    #[::core::prelude::v1::test]
    fn dialog_presence_is_window_local_and_tracks_the_last_mounted_dialog() {
        let mut app = TestAppContext::single();
        app.update(gpui_kit::init);
        let mut second = app.clone();
        let (view, ui) = app.add_window_view(|_, _| Stack(0));
        let (_, other) = second.add_window_view(|_, _| Stack(0));
        let render = |ui: &mut VisualTestContext, count| {
            ui.update(|_, cx| view.update(cx, |stack, cx| {
                stack.0 = count;
                cx.notify();
            }));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            ui.run_until_parked();
            ui.update(|w, cx| assert_eq!(has_window_dialog(w, cx), count > 0));
        };
        for _ in 0..100 {
            render(ui, 2);
            other.update(|w, cx| assert!(!has_window_dialog(w, cx)));
            render(ui, 1);
            render(ui, 0);
        }
    }
}
