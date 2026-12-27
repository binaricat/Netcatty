use super::*;
use crate::{RecordingByteSink, TerminalConfig, workspace::SplitWorkspaceView};
use gpui_kit::TestAppContext;

#[::core::prelude::v1::test]
fn inline_images_do_not_evict_a_warm_tab_until_cache_is_released() {
    let test = TestAppContext::single();
    test.update(|cx| {
        gpui_kit::init(cx);
        HiddenTabs::publish(
            &netcatty_domain::models::TerminalSettings {
                hibernate_hidden_tabs: true,
                hibernate_keep_renderer_count: 1,
                ..Default::default()
            },
            cx,
        );
        let mut make = |id: &'static str| {
            let mut config = TerminalConfig::default();
            config.inline_images.enabled = true;
            let session = cx.new(|cx| {
                TerminalSessionEntity::new(
                    id,
                    id,
                    "fixture",
                    "ssh",
                    RecordingByteSink::new(),
                    None,
                    None,
                    config,
                    cx,
                )
            });
            session.update(cx, |s, cx| s.set_status(SessionStatus::Connected, cx));
            let view = cx.new(|cx| TerminalView::new(session.clone(), Default::default(), cx));
            let owner = cx.new(|_| SplitWorkspaceView::new(id, id, view.clone()));
            (session, view, owner)
        };
        let (_, plain, first) = make("plain");
        let (session, image, second) = make("image");
        // Both qualified at scheduling time. An image arrives before deferred trim.
        assert!(image.read(cx).can_release_window(cx));
        cx.global_mut::<WarmViews>().entries = vec![
            (image.downgrade(), second.downgrade()),
            (plain.downgrade(), first.downgrade()),
        ];
        session
            .read(cx)
            .engine
            .feed_bytes(b"\x1b_Ga=t,i=7,f=24,s=1,v=1;/wAA\x1b\\");
        assert!(
            session
                .read(cx)
                .engine
                .snapshot(false)
                .image_spans
                .is_empty()
        );
        // Transmit-only Kitty data is not part of xterm storageUsage.
        assert!(image.read(cx).can_release_window(cx));
        session.read(cx).engine.feed_bytes(b"\x1b_Ga=p,i=7;\x1b\\");
        assert!(!image.read(cx).can_release_window(cx));
        WarmViews::trim(cx);
        assert!(first.read(cx).panes.contains_key("plain"));
        assert!(second.read(cx).panes.contains_key("image"));
        let warm = &cx.global::<WarmViews>().entries;
        assert_eq!(warm.len(), 1);
        assert!(warm[0].0 == plain.downgrade());
        assert!(
            !session
                .read(cx)
                .engine
                .snapshot(false)
                .image_spans
                .is_empty()
        );
        session
            .read(cx)
            .engine
            .feed_bytes(b"\x1b_Ga=d,d=i,i=7;\x1b\\");
        assert!(image.read(cx).can_release_window(cx));
        cx.global_mut::<WarmViews>()
            .entries
            .insert(0, (image.downgrade(), second.downgrade()));
        WarmViews::trim(cx);
        assert!(first.read(cx).panes.is_empty());
        assert!(second.read(cx).panes.contains_key("image"));

        // Only the renderer is parked. Staged data must still be placeable
        // through the replacement view after waking.
        session
            .read(cx)
            .engine
            .feed_bytes(b"\x1b_Ga=t,i=8,f=24,s=1,v=1;/wAA\x1b\\");
        cx.global_mut::<WarmViews>().keep = 0;
        WarmViews::trim(cx);
        assert!(second.read(cx).panes.is_empty());
        second.update(cx, |workspace, cx| workspace.wake(cx));
        let restored = second.read(cx).panes["image"].clone();
        assert_ne!(image.entity_id(), restored.entity_id());
        let engine = &restored.read(cx).session.read(cx).engine;
        engine.feed_bytes(b"\x1b_Ga=p,i=8;\x1b\\");
        assert_eq!(engine.snapshot(false).image_spans.len(), 1);
        assert!(!restored.read(cx).can_release_window(cx));
    });
}
