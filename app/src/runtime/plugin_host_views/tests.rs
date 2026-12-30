use super::*;

#[test]
fn neutral_shortcuts_only_reach_top_level_workbenches() {
    for depth in [None, Some(0), Some(1), Some(2)] {
        let mut tree = SemanticView::new("gallery".into());
        assert!(!full_bleed_page(&tree));
        let mut children = vec![];
        for level in (0..=2).rev() {
            let mut props = json!({"direction":"col"});
            if depth == Some(level) {
                props["layout"] = json!({"pageChrome":"full-bleed"});
            }
            children = vec![json!({"id":format!("card{level}"),"kind":"Stack",
                "props":props,"children":children})];
        }
        let update = json!({"kind":"host-ui.v2.update","instanceId":"gallery","sequence":1,
            "ops":[{"op":"insert","parentId":"~","index":0,"node":children[0]}]});
        tree.apply(
            &serde_json::to_vec(&update).unwrap(),
            std::time::Instant::now(),
            0,
        )
        .unwrap();
        assert_eq!(full_bleed_page(&tree), matches!(depth, Some(0 | 1)));
    }
}

#[test]
fn plugin_unload_drops_hidden_views_and_queued_render_state() {
    let app = gpui_kit::TestAppContext::single();
    app.update(|cx| cx.set_global(HostViewRegistry::default()));
    let mut page = HostViewContribution {
        location: "vault-page".into(),
        order: 0.,
        plugin_id: "sample".into(),
        view_id: "page".into(),
        version: "1".into(),
        title: "Example".into(),
        icon: "box".into(),
        plugin_name: "Sample".into(),
    };
    for removed in [true, false] {
        let tree = Arc::new(SemanticView::new("page".into()));
        let weak = Arc::downgrade(&tree);
        let (tx, rx) = async_channel::bounded(1);
        app.update(|cx| {
            let registry = cx.global_mut::<HostViewRegistry>();
            let generation = Rc::new(());
            registry.reconcile(std::slice::from_ref(&page));
            registry.views.insert(
                "page".into(),
                ViewState {
                    opened_at: std::time::Instant::now(),
                    activation: Default::default(),
                    terminal: None,
                    focus: None,
                    plugin_id: page.plugin_id.clone(),
                    generation: generation.clone(),
                    eviction: None,
                    assistant: None,
                    updates_task: None,
                    session: None,
                    status: HostDrawnPageStatus::Ready,
                    semantic: Some(tree),
                    images: HashMap::new(),
                    image_bytes: 0,
                    next_event_id: 1,
                },
            );
            listen_for_updates("page", generation, rx, cx);
        });
        app.run_until_parked();
        assert!(!tx.is_closed());
        app.update(|cx| {
            let registry = cx.global_mut::<HostViewRegistry>();
            registry.reconcile(std::slice::from_ref(&page));
            assert!(weak.upgrade().is_some());
            if removed {
                registry.reconcile(&[]);
            } else {
                page.version = "2".into();
                registry.reconcile(std::slice::from_ref(&page));
            }
            assert!(weak.upgrade().is_none());
            assert!(registry.views.is_empty());
        });
        app.run_until_parked();
        assert!(tx.is_closed(), "unloaded view still listening to its worker");
    }
}

#[test]
fn hiding_keeps_view_state_but_releases_decoded_images() {
    use crate::chrome::plugins::semantic_renderer::decode_image;

    let app = gpui_kit::TestAppContext::single();
    app.update(|cx| {
        cx.set_global(HostViewRegistry::default());
        for i in 0..100 {
            let mask = [None, Some(255), Some(0)][i % 3];
            let rotate = i % 2 == 1;
            let (image, bytes) = decode_image(
                br#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="1"><rect width="1" height="1" fill="red" fill-opacity="0.5"/></svg>"#.to_vec(),
                mask,
                rotate,
                true,
            )
            .unwrap();
            assert_eq!(bytes, 8);
            let pixel = image.as_bytes(0).unwrap();
            let start = if rotate { 4 } else { 0 };
            assert_eq!(&pixel[start..start + 3], &mask.map_or([0, 0, 255], |v| [v; 3]));
            assert!((127..=128).contains(&pixel[start + 3]));
            assert_eq!(pixel[7 - start], 0);
            let image = Arc::new(image);
            let weak = Arc::downgrade(&image);
            cx.global_mut::<HostViewRegistry>().views.insert(
                "demo".into(),
                ViewState {
                    opened_at: std::time::Instant::now(),
                    activation: Default::default(),
                    terminal: None,
                    focus: None,
                    assistant: None,
                    plugin_id: "sample".into(),
                    generation: Rc::new(()),
                    eviction: None,
                    updates_task: None,
                    session: None,
                    status: HostDrawnPageStatus::Ready,
                    semantic: Some(Arc::new(SemanticView::new("demo".into()))),
                    images: HashMap::from([("asset:mark.svg".into(), Some(image))]),
                    image_bytes: bytes,
                    next_event_id: 1,
                },
            );
            let owner = mount("demo", cx);
            update_visibility(false, false, cx);
            assert!(weak.upgrade().is_none());
            assert!(semantic_state("demo", cx).is_some());
            assert_eq!(cx.global::<HostViewRegistry>().views["demo"].image_bytes, 0);
            cx.global_mut::<HostViewRegistry>().views.remove("demo");
            assert!(owner.upgrade().is_none());
        }
    });
    app.run_until_parked();
    app.quit();
}

#[test]
fn view_capacity_reclaims_oldest_idle_and_protects_live_mounts() {
    let app = gpui_kit::TestAppContext::single();
    let now = std::time::Instant::now();
    app.update(|cx| {
        let mut registry = HostViewRegistry::default();
        for i in 0..VIEW_CAPACITY {
            registry.views.insert(
                i.to_string(),
                ViewState {
                    opened_at: now + std::time::Duration::from_millis(i as u64),
                    activation: Default::default(),
                    terminal: None,
                    focus: None,
                    assistant: None,
                    plugin_id: "example".into(),
                    generation: Rc::new(()),
                    eviction: None,
                    updates_task: None,
                    session: None,
                    status: HostDrawnPageStatus::Ready,
                    semantic: None,
                    images: HashMap::new(),
                    image_bytes: 0,
                    next_event_id: 1,
                },
            );
        }
        assert!(!registry.make_room());
        cx.set_global(registry);
        let oldest = mount("0", cx);
        let next = mount("1", cx);
        update_visibility(false, false, cx);
        let registry = cx.global_mut::<HostViewRegistry>();
        registry.views.get_mut("0").unwrap().eviction = None;
        assert!(registry.make_room());
        assert_eq!(registry.views.len(), VIEW_CAPACITY - 1);
        assert!(oldest.upgrade().is_some());
        assert!(next.upgrade().is_none());
    });
    app.background_executor
        .advance_clock(std::time::Duration::from_secs(301));
    app.run_until_parked();
    app.update(|cx| {
        let registry = cx.global::<HostViewRegistry>();
        assert_eq!(registry.views.len(), 1);
        assert!(registry.views.contains_key("0"));
    });
    app.quit();
}

#[test]
fn os_window_hidden_parks_visible_views_and_clears_images_until_shown() {
    use crate::chrome::plugins::semantic_renderer::decode_image;

    let app = gpui_kit::TestAppContext::single();
    app.update(|cx| {
        cx.set_global(HostViewRegistry::default());
        cx.set_global(VaultNavSidebarPrefs::default());
        let page = PluginVaultNavDescriptor {
            nav_id: format!("{PLUGIN_VAULT_NAV_PREFIX}demo"),
            label: "Demo".into(),
            plugin_name: "Sample".into(),
            plugin_id: "sample".into(),
            plugin_view_id: "demo".into(),
            icon: crate::chrome::plugins::resolve_plugin_contribution_icon(None),
            badge: None,
        };
        VaultNavSidebarPrefs::sync_plugin_pages(vec![page], &["sample".into()], cx);
        cx.global_mut::<VaultNavSidebarPrefs>()
            .selected_plugin_nav_id = Some(format!("{PLUGIN_VAULT_NAV_PREFIX}demo"));

        let (img, bytes) = decode_image(
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="1"><rect width="1" height="1" fill="blue"/></svg>"#.to_vec(),
            None,
            false,
            true,
        )
        .unwrap();
        let img = Arc::new(img);
        let weak_img = Arc::downgrade(&img);
        cx.global_mut::<HostViewRegistry>().views.insert(
            "demo".into(),
            ViewState {
                opened_at: std::time::Instant::now(),
                activation: Default::default(),
                terminal: None,
                focus: None,
                assistant: None,
                plugin_id: "sample".into(),
                generation: Rc::new(()),
                eviction: None,
                updates_task: None,
                session: None,
                status: HostDrawnPageStatus::Ready,
                semantic: Some(Arc::new(SemanticView::new("demo".into()))),
                images: HashMap::from([("asset:a.svg".into(), Some(img))]),
                image_bytes: bytes,
                next_event_id: 1,
            },
        );

        // Visible while window is visible and in vault.
        update_visibility(true, false, cx);
        assert!(cx.global::<HostViewRegistry>().views["demo"].eviction.is_none());
        assert!(weak_img.upgrade().is_some());

        // OS window hidden/minimized immediately parks the view and releases decoded images.
        set_window_visible(false, true, false, cx);
        assert!(cx.global::<HostViewRegistry>().views["demo"].eviction.is_some());
        assert!(weak_img.upgrade().is_none());
        assert_eq!(cx.global::<HostViewRegistry>().views["demo"].image_bytes, 0);

        // Showing OS window again cancels eviction and restores active status.
        set_window_visible(true, true, false, cx);
        assert!(cx.global::<HostViewRegistry>().views["demo"].eviction.is_none());
    });
    app.run_until_parked();
    app.quit();
}

#[test]
fn stale_generation_late_update_and_input_are_ignored_after_evict_and_reopen() {
    let app = gpui_kit::TestAppContext::single();
    app.update(|cx| {
        cx.set_global(HostViewRegistry::default());
        let old_gen = Rc::new(());
        let old_mount = Rc::downgrade(&old_gen);
        cx.global_mut::<HostViewRegistry>().views.insert(
            "demo".into(),
            ViewState {
                opened_at: std::time::Instant::now(),
                activation: Default::default(),
                terminal: None,
                focus: None,
                assistant: None,
                plugin_id: "sample".into(),
                generation: old_gen.clone(),
                eviction: None,
                updates_task: None,
                session: None,
                status: HostDrawnPageStatus::Ready,
                semantic: Some(Arc::new(SemanticView::new("old".into()))),
                images: HashMap::new(),
                image_bytes: 0,
                next_event_id: 1,
            },
        );
        // Hide and evict after 301s.
        update_visibility(false, false, cx);
        assert!(cx.global::<HostViewRegistry>().views["demo"].eviction.is_some());
        // Late non-cleanup input while parked is rejected.
        assert!(send_semantic("demo", &old_mount, json!({"type":"click"}), cx).is_none());
        // Image requests while parked are rejected immediately.
        assert!(image("demo", "asset:late.svg", None, false, false, cx).is_none());
    });
    app.background_executor
        .advance_clock(std::time::Duration::from_secs(301));
    app.run_until_parked();
    app.update(|cx| {
        assert!(!cx.global::<HostViewRegistry>().views.contains_key("demo"));
        // Reopen with a new generation.
        let stale_gen = Rc::new(());
        let new_gen = Rc::new(());
        let fresh_tree = Arc::new(SemanticView::new("fresh".into()));
        cx.global_mut::<HostViewRegistry>().views.insert(
            "demo".into(),
            ViewState {
                opened_at: std::time::Instant::now(),
                activation: Default::default(),
                terminal: None,
                focus: None,
                assistant: None,
                plugin_id: "sample".into(),
                generation: new_gen,
                eviction: None,
                updates_task: None,
                session: None,
                status: HostDrawnPageStatus::Ready,
                semantic: Some(fresh_tree.clone()),
                images: HashMap::new(),
                image_bytes: 0,
                next_event_id: 1,
            },
        );
        // Late HostViewUpdate with stale generation must be ignored.
        apply_update(
            "demo",
            &stale_gen,
            HostViewUpdate::Failed("stale failure".into()),
            cx,
        );
        assert_eq!(render_state("demo", cx), HostDrawnPageStatus::Ready);
        assert!(Arc::ptr_eq(
            semantic_state("demo", cx).as_ref().unwrap(),
            &fresh_tree
        ));
    });
    app.quit();
}
