use super::*;
use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
use crate::shell::ui_test_support::click;
use base64::Engine;

#[::core::prelude::v1::test]
fn preview_keyboard_zoom_wheel_pan_reset_and_dismiss() {
    let dir = tempfile::tempdir().unwrap();
    let mut bytes = std::io::Cursor::new(Vec::new());
    let picture = image::RgbaImage::from_pixel(80, 56, image::Rgba([31, 110, 80, 255]));
    image::DynamicImage::ImageRgba8(picture)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    ChatSessionStore::new(dir.path().into()).save(json!({
        "id":"preview", "agentId":"catty", "title":"Images", "createdAt":1,"updatedAt":2,
        "scope":{"type":"terminal","targetId":"a"},"messages":[{"id":"u","role":"user","timestamp":2,"content":"See this","attachments":[{
            "filename":"example.png","mediaType":"image/png","base64Data":base64::engine::general_purpose::STANDARD.encode(bytes.into_inner())
        }]}]
    }), None).unwrap();
    let (shell, mut ui) = open_preview_history(dir.path());
    composer_layout::focus_and_press(&mut ui, "ai-message-file-0", "enter");
    let area = await_window(&mut ui, |ui| ui.debug_bounds("ai-image-area"));
    let initial = ui.debug_bounds("ai-preview-picture").unwrap();
    assert_eq!(initial.size, size(px(80.), px(56.)));
    // Initial focus skips the disabled Reset. Tab reaches zoom in.
    let focused = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            let state = shell.read(cx).side_panel_state.ai.clone();
            crate::chrome::side_panel::ai_chat::preview_focused_control(&state, w, cx)
        })
    };
    await_window(&mut ui, |ui| (focused(ui) == Some(1)).then_some(()));
    ui.update(|w, cx| w.press("shift-tab", cx));
    assert_eq!(
        focused(&mut ui),
        Some(3),
        "Shift-Tab stays within the dialog"
    );
    ui.update(|w, cx| w.press("tab", cx));
    assert_eq!(
        focused(&mut ui),
        Some(1),
        "Tab skips the disabled reset control"
    );
    ui.update(|w, cx| w.press("tab", cx));
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(focused(&mut ui), Some(2), "Tab from zoom out");
    ui.update(|w, cx| w.press("enter", cx));
    await_window(&mut ui, |ui| ui.debug_bounds("ai-image-zoom-125"));
    ui.cx
        .background_executor
        .advance_clock(Duration::from_millis(125));
    ui.update(|w, cx| w.render_frame(cx));
    let middle = ui.debug_bounds("ai-preview-picture").unwrap().size.width;
    assert!(middle > px(80.) && middle < px(100.), "{middle:?}");
    ui.cx
        .background_executor
        .advance_clock(Duration::from_millis(125));
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(
        ui.debug_bounds("ai-preview-picture").unwrap().size.width,
        px(100.)
    );
    ui.simulate_event(ScrollEvent {
        position: area.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-30.))),
        modifiers: Default::default(),
        touch_phase: Default::default(),
        source: ScrollSource::Pointer,
    });
    assert!(ui.debug_bounds("ai-image-zoom-115").is_some());
    for _ in 0..4 {
        click(&mut ui, "ai-image-out");
    }
    assert!(ui.debug_bounds("ai-image-zoom-25").is_some());
    click(&mut ui, "ai-image-out");
    assert!(ui.debug_bounds("ai-image-zoom-25").is_some());
    for _ in 0..8 {
        click(&mut ui, "ai-image-in");
    }
    assert!(ui.debug_bounds("ai-image-zoom-200").is_some());
    click(&mut ui, "ai-image-reset");
    ui.cx
        .background_executor
        .advance_clock(Duration::from_millis(250));
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(ui.debug_bounds("ai-preview-picture").unwrap(), initial);
    let from = area.center();
    let to = point(area.right() + px(50.), from.y + px(20.));
    ui.simulate_mouse_down(from, MouseButton::Left, Default::default());
    assert!(ui.update(|w, _| w.captured_hitbox().is_some()));
    let beyond_window = ui.update(|w, _| point(w.viewport_size().width + px(40.), from.y));
    ui.simulate_mouse_move(beyond_window, Some(MouseButton::Left), Default::default());
    assert!(ui.update(|w, _| w.captured_hitbox().is_some()));
    ui.simulate_mouse_move(to, Some(MouseButton::Left), Default::default());
    ui.simulate_mouse_up(to, MouseButton::Left, Default::default());
    assert!(ui.update(|w, _| w.captured_hitbox().is_none()));
    let moved = ui.debug_bounds("ai-preview-picture").unwrap();
    assert_eq!(moved.origin - initial.origin, to - from);
    click(&mut ui, "ai-image-reset");
    ui.cx
        .background_executor
        .advance_clock(Duration::from_millis(250));
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(ui.debug_bounds("ai-preview-picture").unwrap(), initial);
    assert_eq!(
        focused(&mut ui),
        Some(1),
        "reset retains focus in the preview"
    );
    ui.update(|w, cx| w.press("escape", cx));
    await_window(&mut ui, |ui| {
        ui.debug_bounds("ai-image-preview").is_none().then_some(())
    });
    ui.update(|w, cx| w.press("space", cx));
    await_window(&mut ui, |ui| ui.debug_bounds("ai-image-area"));
    let outside = point(area.left() - px(20.), area.center().y);
    ui.simulate_mouse_down(outside, MouseButton::Left, Default::default());
    ui.simulate_mouse_up(outside, MouseButton::Left, Default::default());
    assert!(ui.debug_bounds("ai-image-preview").is_none());
}

fn open_preview_history(root: &std::path::Path) -> (Entity<NetcattyShell>, VisualTestContext) {
    let (_, shell, mut ui) = super::super::ui_test_support::window(root);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "a".into(),
                title: "A".into(),
                kind: WorkTabKind::Ssh,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Connected,
            });
            s.set_active_tab_id("a".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        cx.set_reduce_motion(false);
        w.render_frame(cx);
    });
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-row-0");
    (shell, ui)
}

#[::core::prelude::v1::test]
fn history_attachment_labels_icons_widths_and_missing_content_match_original() {
    let dir = tempfile::tempdir().unwrap();
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(18, 14)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    const LONG: &str = "1234567890123456789012345678901234567890";
    ChatSessionStore::new(dir.path().into()).save(json!({
        "id":"files","agentId":"catty","title":"Imported attachments","createdAt":1,"updatedAt":2,
        "scope":{"type":"terminal","targetId":"a"},"messages":[{"id":"m","role":"user","timestamp":2,"content":"附件","attachments":[
            {"vaultNoteId":"n","vaultNoteTitle":LONG,"filename":"other.md","mediaType":"text/markdown"},
            {"terminalSelection":true,"filename":LONG,"base64Data":"eA==","mediaType":"text/plain"},
            {"filename":LONG,"base64Data":"eA==","mediaType":"text/plain"},
            {"filename":LONG,"contentUnavailable":true,"mediaType":"image/png"},
            {"vaultNoteId":"n2","vaultNoteTitle":"","mediaType":"text/markdown"},
            {"terminalSelection":true,"mediaType":"text/plain"},
            {"vaultNoteId":"","vaultNoteTitle":"ignored","base64Data":"eA==","mediaType":"text/plain"},
            {"mediaType":"image/png","base64Data":base64::engine::general_purpose::STANDARD.encode(png.into_inner())}
        ]}]
    }),None).unwrap();
    let (_, mut ui) = open_preview_history(dir.path());
    for (id, width) in [
        (
            "ai-sent-file-label-0-1234567890123456789012345678901234567890",
            150.,
        ),
        (
            "ai-sent-file-label-1-1234567890123456789012345678901234567890",
            150.,
        ),
        (
            "ai-sent-file-label-2-1234567890123456789012345678901234567890",
            120.,
        ),
        (
            "ai-sent-file-label-3-1234567890123456789012345678901234567890",
            150.,
        ),
    ] {
        let bounds = await_window(&mut ui, |ui| ui.debug_bounds(id));
        assert_eq!(bounds.size.width, px(width), "{id} {bounds:?}");
    }
    for id in [
        "ai-sent-file-icon-BookOpen-0",
        "ai-sent-file-icon-SquareTerminal-1",
        "ai-sent-file-icon-FileText-2",
        "ai-sent-file-icon-FileText-3",
        "ai-sent-file-icon-SquareTerminal-5",
    ] {
        assert_eq!(
            ui.debug_bounds(id).unwrap().size,
            size(px(12.), px(12.)),
            "{id}"
        );
    }
    for id in [
        "ai-sent-file-label-4-note",
        "ai-sent-file-label-5-terminal selection",
        "ai-sent-file-label-6-file",
    ] {
        assert!(ui.debug_bounds(id).is_some(), "{id}");
    }
    for id in [
        "ai-message-file-0",
        "ai-message-file-1",
        "ai-message-file-2",
        "ai-message-file-4",
        "ai-message-file-6",
    ] {
        assert_eq!(ui.debug_bounds(id).unwrap().size.height, px(28.), "{id}");
    }
    assert!(ui.debug_bounds("ai-message-file-3").unwrap().size.height >= px(28.));
    click(&mut ui, "ai-message-file-3");
    assert!(ui.debug_bounds("ai-image-preview").is_none());
    composer_layout::focus_and_press(&mut ui, "ai-message-file-7", "enter");
    await_window(&mut ui, |ui| ui.debug_bounds("ai-image-area"));
    assert_eq!(
        ui.debug_bounds("ai-preview-picture").unwrap().size,
        size(px(18.), px(14.))
    );
    ui.update(|w, cx| w.press("escape", cx));
    await_window(&mut ui, |ui| {
        ui.debug_bounds("ai-image-area").is_none().then_some(())
    });
}

#[::core::prelude::v1::test]
fn vector_attachments_match_original_window_thumbnail_and_preview_at_eleven_aspect_ratios() {
    // Original ChatMessageList, original CSS, 1100×900 Electron window.
    for (attrs, dimensions) in [
        (
            "width='82' height='31'",
            [84.0, 33.0, 82.0, 31.0, 280.0, 700.0],
        ),
        (
            "viewBox='0 0 10 100'",
            [13.796875, 119.96875, 66.0, 660.0, 280.0, 700.0],
        ),
        (
            "viewBox='0 0 600 10'",
            [200.0, 5.296875, 278.0, 4.6328125, 280.0, 700.0],
        ),
        (
            "width='44' viewBox='0 0 5 2'",
            [45.984375, 19.59375, 43.984375, 17.59375, 280.0, 700.0],
        ),
        (
            "height='47' viewBox='0 0 2 5'",
            [20.796875, 48.9921875, 18.796875, 46.9921875, 280.0, 700.0],
        ),
        (
            "width='2in' height='1in'",
            [194.0, 98.0, 192.0, 96.0, 280.0, 700.0],
        ),
        ("width='55'", [57.0, 120.0, 55.0, 150.0, 280.0, 700.0]),
        ("height='61'", [200.0, 63.0, 300.0, 61.0, 302.0, 700.0]),
        ("", [200.0, 120.0, 300.0, 150.0, 302.0, 700.0]),
        (
            "width='50%' height='100%' viewBox='0 0 40 10'",
            [200.0, 51.5, 278.0, 69.5, 280.0, 700.0],
        ),
        (
            "style='width:57px;height:22px'",
            [200.0, 120.0, 300.0, 150.0, 302.0, 700.0],
        ),
    ] {
        let svg = format!(
            r#"<svg xmlns='http://www.w3.org/2000/svg' {attrs}><rect width='100%' height='100%' fill='blue'/></svg>"#
        );
        check_image_geometry(
            attrs,
            "svg0.svg",
            "image/svg+xml",
            svg.as_bytes(),
            dimensions,
        );
    }
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn reopened_avif_keeps_original_format_and_opens_at_original_pixel_size() {
    let dir = tempfile::tempdir().unwrap();
    // Generated solid 32x17 color swatch, decoded by the original Electron window.
    let encoded =
        base64::engine::general_purpose::STANDARD.encode(include_bytes!("fixtures/blue32x17.avif"));
    let store = ChatSessionStore::new(dir.path().into());
    store.save(json!({"id":"avif","agentId":"catty","title":"Image","createdAt":1,"updatedAt":2,
       "scope":{"type":"terminal","targetId":"a"},"messages":[{"id":"picture","role":"user","timestamp":2,"content":"Image",
       "attachments":[{"filename":"blue.avif","mediaType":"image/avif","base64Data":encoded}]}]}),None).unwrap();
    let (_, mut ui) = open_preview_history(dir.path());
    composer_layout::focus_and_press(&mut ui, "ai-message-file-0", "enter");
    await_window(&mut ui, |u| u.debug_bounds("ai-image-preview"));
    assert_eq!(
        ui.debug_bounds("ai-preview-picture").unwrap().size,
        size(px(32.), px(17.))
    );
    let saved = store.read().unwrap();
    let file = &saved[0]["messages"][0]["attachments"][0];
    assert_eq!(file["mediaType"], "image/avif");
    assert_eq!(file["base64Data"], encoded);
}

#[::core::prelude::v1::test]
fn unsupported_images_open_with_their_filename_unavailable_images_stay_inert() {
    let dir = tempfile::tempdir().unwrap();
    let title = "very-long-unreadable-source-image-name-中文中文中文-12345678.heic";
    ChatSessionStore::new(dir.path().into()).save(json!({
        "id":"formats", "agentId":"catty","title":"Imported pictures","createdAt":1,"updatedAt":2,
        "scope":{"type":"terminal","targetId":"a"},"messages":[{"id":"images","role":"user","timestamp":2,"content":"Pictures","attachments":[
            {"mediaType":"image/heic","filename":title,"base64Data":"aG9zdA=="},
            {"mediaType":"image/png","filename":"truncated.png","base64Data":"AAE="},
            {"mediaType":"image/png","filename":"unavailable.png","contentUnavailable":true,"base64Data":""}
        ]}]
    }),None).unwrap();
    let (_, mut ui) = open_preview_history(dir.path());
    await_window(&mut ui, |u| u.debug_bounds("ai-message-broken-image-0"));
    assert!(ui.debug_bounds("ai-message-broken-image-1").is_some());
    assert!(ui.debug_bounds("ai-message-broken-image-2").is_none());
    composer_layout::focus_and_press(&mut ui, "ai-message-file-0", "enter");
    let sheet = await_window(&mut ui, |u| u.debug_bounds("ai-image-preview"));
    let text = ui.debug_bounds("ai-preview-broken-image").unwrap();
    assert_eq!(text.size.height, px(24.));
    assert!(
        sheet.size.width > px(300.),
        "long title must expand the preview: {sheet:?}"
    );
    assert!(text.size.width <= sheet.size.width);
    ui.update(|w, cx| w.press("escape", cx));
    await_window(&mut ui, |u| {
        u.debug_bounds("ai-image-preview").is_none().then_some(())
    });
    click(&mut ui, "ai-message-file-2");
    assert!(ui.debug_bounds("ai-image-preview").is_none());
}

#[::core::prelude::v1::test]
fn wide_and_tall_raster_images_use_original_thumbnail_and_dialog_limits() {
    for (width, height, expected) in [
        (80, 56, [82.0, 58.0, 80.0, 56.0, 280.0, 700.0]),
        (1200, 12, [200.0, 3.9765625, 548.0, 5.4765625, 550.0, 700.0]),
        (
            12,
            1200,
            [3.1796875, 119.96875, 6.59375, 659.375, 280.0, 700.0],
        ),
        (
            200,
            120,
            [198.6640625, 119.9921875, 200.0, 120.0, 280.0, 700.0],
        ),
        (
            201,
            121,
            [198.015625, 119.9921875, 201.0, 121.0, 280.0, 700.0],
        ),
        (450, 150, [200.0, 68.0, 450.0, 150.0, 452.0, 700.0]),
        (64, 32, [66.0, 34.0, 64.0, 32.0, 280.0, 700.0]),
    ] {
        let mut data = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(width, height)
            .write_to(&mut data, image::ImageFormat::Png)
            .unwrap();
        check_image_geometry(
            &format!("{width}x{height}"),
            "png0.png",
            "image/png",
            data.get_ref(),
            expected,
        );
    }
}

fn check_image_geometry(
    description: &str,
    name: &str,
    mime: &str,
    bytes: &[u8],
    expected: [f32; 6],
) {
    let dir = tempfile::tempdir().unwrap();
    ChatSessionStore::new(dir.path().into()).save(json!({
        "id":"geometry","agentId":"catty","title":"Attachment","createdAt":1,"updatedAt":2,
        "scope":{"type":"terminal","targetId":"a"},"messages":[{"id":"sample","role":"user","timestamp":2,
        "content":"An example attachment in a normal width native chat message","attachments":[
            {"filename":name,"mediaType":mime,"base64Data":base64::engine::general_purpose::STANDARD.encode(bytes)}]}]
    }),None).unwrap();
    let (_, mut ui) = open_preview_history(dir.path());
    let thumbnail = await_window(&mut ui, |ui| ui.debug_bounds("ai-message-file-0"));
    composer_layout::focus_and_press(&mut ui, "ai-message-file-0", "enter");
    let picture = await_window(&mut ui, |ui| ui.debug_bounds("ai-preview-picture"));
    let sheet = ui.debug_bounds("ai-image-preview").unwrap();
    let sizes = [
        thumbnail.size.width,
        thumbnail.size.height,
        picture.size.width,
        picture.size.height,
        sheet.size.width,
        sheet.size.height,
    ];
    for (measured, original) in sizes.into_iter().zip(expected) {
        assert!(
            (measured.as_f32() - original).abs() <= 1.,
            "{description}: {sizes:?} vs {expected:?}"
        );
    }
}
