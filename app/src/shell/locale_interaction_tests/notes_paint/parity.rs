//! Reproduce the isolated Electron Notes workspace on an offscreen Metal window.
use crate::chrome::vault::notes::{
    DropAt::{After, Inside},
    TreeItem::{Folder, Note},
};
use crate::chrome::vault::notes::{NoteEditorMode as M, NotesAction as A};
use crate::shell::*;
use gpui_kit::{HeadlessAppContext, test::TestWindowExt};
use netcatty_domain::models::Host;

#[::core::prelude::v1::test]
#[ignore = "set NETCATTY_NOTES_CAPTURE to a temporary directory on macOS"]
fn notes_parity_capture() {
    for width in [1250., 840.] {
        capture_notes(width);
    }
}

fn capture_notes(width: f32) {
    let output = "NETCATTY_NOTES_CAPTURE";
    let out = std::path::PathBuf::from(std::env::var_os(output).unwrap());
    std::fs::create_dir_all(&out).unwrap();
    let isolated = tempfile::tempdir().unwrap();
    let root = isolated.path();
    let mut app = HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(crate::assets::AppAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    app.allow_parking();
    let (handle, shell) = app.update(|cx| {
        cx.set_global(ui_test_support::OfflineHome(root.to_owned()));
        cx.set_global(
            crate::chrome::side_panel::ai_chat::codex_model::FixtureHome(root.join("codex")),
        );
        cx.set_global(
            crate::chrome::side_panel::ai_chat::agent_discovery::FixtureDirectory(
                root.join("agents"),
            ),
        );
        gpui_kit::init(cx);
        crate::assets::register_startup_fonts(cx);
        netcatty_ui::init_markdown_editor(cx);
        UiInputRegistry::init(cx);
        ResizeLayoutGlobal::init(cx);
        TokioRuntime::init(cx);
        cx.set_reduce_motion(true);
        let appearance = crate::theme::init_appearance(cx);
        let mut settings = SettingsRuntime::open_in_dir(root.to_owned()).unwrap();
        settings
            .update_settings(|s| s.ui_language = "en".into())
            .unwrap();
        let mut vault = VaultRuntime::open_in_dir(root.to_owned(), true).unwrap();

let mut data=vault.payload().clone();
data.notes=serde_json::from_str(r####"[{"id": "n1", "title": "Release checklist", "tags": ["release", "ops"], "isPinned": true, "linkedHostIds": ["a"], "content": "# Release checklist\n\nRun **staging** checks before deploying.\n\n## Preflight\n\n- [x] Verify package\n- [ ] Confirm rollback\n\n## Metrics\n\nInline $a^2 + b^2 = c^2$ and a fraction.\n\n$$\n\\frac{1}{1+\\frac{1}{x}}\n$$\n\n```sh\necho \"ready\"\n```\n", "order": 0, "createdAt": 1700000000000, "updatedAt": 1700000000000}, {"id": "n2", "title": "Server inventory", "content": "One spare", "group": "Systems", "order": 1, "createdAt": 1700000000000, "updatedAt": 1699999999999}, {"id": "n3", "title": "Weekend notes", "content": "Backup", "order": 2, "createdAt": 1700000000000, "updatedAt": 1699999999998}]"####).unwrap();
data.hosts=vec![Host{id:"a".into(), label:"Atlas".into(),hostname:"atlas.invalid".into(),username:"root".into(),port:Some(22),..Default::default()}];
vault.replace_payload(data).unwrap();
        let (main, shell) = gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(width), px(900.)),
                ))),
                ..Default::default()
            },
            cx,
            |w, cx| {
                cx.new(|cx| {
                    NetcattyShell::with_storage(appearance, Some(vault), Some(settings), w, cx)
                })
            },
        )
        .unwrap();

        shell.update(cx, |s, cx| {
            s.appearance
                .update(cx, |store, cx| store.set_ui_language("en", cx));

s.set_active_tab_id(VAULT_TAB_ID.into());
s.vault_nav_section=VaultNavSection::Notes;
assert_eq!(s.vault_subpages.notes.notes.len(),3);
s.vault_subpages.notes.apply(A::SelectNote("n1".into()));
s.vault_subpages.notes.apply(A::CollapseAllGroups);
cx.notify();
});
(main.into(),shell)
});
    let mut original = String::new();
    for (label, actions) in [
        ("live", vec![]),
        ("overflow", vec![]),
        ("image", vec![]),
        ("link", vec![A::ClosePopovers]),
        ("mode", vec![A::ClosePopovers, A::ToggleModeMenu]),
        ("source", vec![A::SetEditorMode(M::Source)]),
        ("reading", vec![A::SetEditorMode(M::Reading)]),
        ("outline", vec![A::ToggleOutline]),
        ("export", vec![A::ToggleOutline, A::ToggleExportMenu]),
        (
            "search",
            vec![
                A::ClosePopovers,
                A::ToggleSearchPanel,
                A::SetSearchQuery("server".into()),
            ],
        ),
        ("sized-live", vec![A::ClearSearch, A::ToggleSearchPanel, A::SetEditorMode(M::LivePreview)]),
        ("image-selected", vec![]),
        ("image-hover", vec![]),
        ("image-edit", vec![]),
        ("sized-reading", vec![A::ClosePopovers, A::SetEditorMode(M::Reading)]),
        ("tasks-live", vec![A::SetEditorMode(M::LivePreview)]),
        ("tasks-reading", vec![A::SetEditorMode(M::Reading)]),
        ("tasks-long", vec![A::SetEditorMode(M::LivePreview)]),
        (
            "reorder",
            vec![
                A::ToggleSearchPanel,
                A::SetEditorMode(M::LivePreview),
                A::MoveTreeItem(Note("n1".into()), Note("n3".into()), After),
            ],
        ),
        (
            "move",
            vec![A::MoveTreeItem(
                Note("n3".into()),
                Folder("Systems".into()),
                Inside,
            )],
        ),
        (
            "hostname",
            vec![
                A::ToggleSearchPanel,
                A::SetSearchQuery("ATLAS.INVALID".into()),
            ],
        ),
    ] {
        if (width == 840.) != (label == "overflow") {
            continue;
        }
        app.update_window(handle, |_, w, cx| {
            w.activate_window();
            if label == "sized-live" {
                use gpui_kit::InputEvent as _;
                w.dispatch_event(MouseMoveEvent {
                    position: point(px(501.), px(860.)),
                    ..Default::default()
                }.to_platform_input(), cx);
            }
            shell.update(cx, |s, cx| {
                if label == "sized-live" {
                    // Local 8 × 4 PNG. Both tags must scale the image, and the
                    // example inside a fenced code block must stay literal.
                    let state = &mut s.vault_subpages.notes;
                    state.editor_rev = state.editor_rev.wrapping_add(1);
                    let note = state.notes.iter_mut().find(|n| n.id == "n1").unwrap();
                    original = note.markdown.clone();
                    note.markdown =
                        r###"# Release checklist

<img height="40" width="80" alt="Standalone" title="Sample" src="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAgAAAAECAIAAAA8r+mnAAAAEUlEQVR4nGN4y7scK2KgngQAN/o0IVbMUcUAAAAASUVORK5CYII=" />

Before <img height="48" width="96" alt="Icon" title="Sample" src="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAgAAAAECAIAAAA8r+mnAAAAEUlEQVR4nGN4y7scK2KgngQAN/o0IVbMUcUAAAAASUVORK5CYII=" /> after

```html
<img width="80" src="example.png" />
```

```latex
\frac{1}{1+x^2}
```
"###.into();
                }
                if label == "tasks-live" {
                    let state = &mut s.vault_subpages.notes;
                    state.editor_rev = state.editor_rev.wrapping_add(1);
                    let note = state.notes.iter_mut().find(|n| n.id == "n1").unwrap();
                    note.markdown.truncate(note.markdown.find("```html").unwrap());
                    note.markdown.push_str("- [x] Verify package\n- [ ] Confirm rollback\n\n```text\n- [ ] fenced task\n```\n");
                }
                if label == "tasks-long" {
                    let state = &mut s.vault_subpages.notes;
                    state.editor_rev = state.editor_rev.wrapping_add(1);
                    let note = state.notes.iter_mut().find(|n| n.id == "n1").unwrap();
                    note.markdown.push_str(&"\n\nAdditional paragraph for a long document.".repeat(1700));
                    assert!(note.markdown.len() > 65536);
                }
                if label == "reorder" {
                    let state = &mut s.vault_subpages.notes;
                    state.editor_rev = state.editor_rev.wrapping_add(1);
                    state.notes.iter_mut().find(|n| n.id == "n1").unwrap().markdown = original.clone();
                    state.apply(A::ToggleSearchPanel);
                    state.apply(A::SetSearchQuery("server".into()));
                }
                for action in actions {
                    if matches!(action, A::MoveTreeItem(..)) {
                        s.handle_vault_action(
                            VaultAction::Subpage(VaultSubpageAction::Notes(action)),
                            w,
                            cx,
                        );
                    } else {
                        s.vault_subpages.notes.apply(action);
                    }
                }
                cx.notify();
            });
        })
        .unwrap();
        for _ in 0..4 {
            app.run_until_parked();
            app.update_window(handle, |_, w, cx| {
                w.simulate_next_frame(cx);
                w.render_frame(cx);
            })
            .unwrap();
        }
        if label == "image-selected" {
            app.update_window(handle, |_, w, cx| {
                use gpui_kit::InputEvent as _;
                let position = point(px(560.), px(268.));
                let button = MouseButton::Left;
                let modifiers = Modifiers::default();
                w.dispatch_event(MouseDownEvent { button, position, modifiers, click_count: 1, first_mouse: false }.to_platform_input(), cx);
                w.render_frame(cx);
                w.dispatch_event(MouseUpEvent { button, position, modifiers, click_count: 1 }.to_platform_input(), cx);
                w.dispatch_event(MouseMoveEvent { position: point(px(790.),px(278.)), ..Default::default() }.to_platform_input(), cx);
                w.render_frame(cx);
            }).unwrap();
            app.run_until_parked();
            app.update_window(handle, |_, w, cx| {
                w.simulate_next_frame(cx);
                w.render_frame(cx);
            }).unwrap();
        }
        if label == "image-hover" {
            app.update_window(handle, |_, w, cx| {
                use gpui_kit::InputEvent as _;
                w.dispatch_event(MouseMoveEvent {
                    position: point(px(603.), px(264.)),
                    ..Default::default()
                }.to_platform_input(), cx);
                w.render_frame(cx);
            }).unwrap();
            app.run_until_parked();
            app.update_window(handle, |_, w, cx| {
                w.simulate_next_frame(cx);
                w.render_frame(cx);
            }).unwrap();
        }
        if matches!(label, "image" | "link" | "image-edit") {
            let positions = if label == "image-edit" {
                vec![point(px(616.), px(257.))]
            } else {
                vec![point(px(595.), px(243.)),
                    point(px(if label == "image" { 1071. } else { 1043. }), px(144.))]
            };
            for position in positions {
                app.update_window(handle, |_, w, cx| {
                    use gpui_kit::InputEvent as _;
                    let button = MouseButton::Left;
                    let modifiers = Modifiers::default();
                    w.dispatch_event(
                        MouseDownEvent {
                            button,
                            position,
                            modifiers,
                            click_count: 1,
                            first_mouse: false,
                        }
                        .to_platform_input(),
                        cx,
                    );
                    w.render_frame(cx);
                    w.dispatch_event(
                        MouseUpEvent {
                            button,
                            position,
                            modifiers,
                            click_count: 1,
                        }
                        .to_platform_input(),
                        cx,
                    );
                    w.render_frame(cx);
                })
                .unwrap();
                for _ in 0..3 {
                    app.run_until_parked();
                    app.update_window(handle, |_, w, cx| {
                        w.simulate_next_frame(cx);
                        w.render_frame(cx);
                    })
                    .unwrap();
                }
            }
            app.update_window(handle, |_, w, cx| {
                assert!(shell.read(cx).vault_subpages.notes.insert_dialog.is_some(), "{label}");
                if label == "image-edit" {
                    let owner = w.window_handle().window_id();
                    for (field, value) in [("width", "80"), ("height", "40"), ("title", "Sample"), ("text", "Standalone")] {
                        assert_eq!(UiInputRegistry::value(owner, &format!("vault.notes.insert.{field}"), cx), value);
                    }
                }
            })
            .unwrap();
        }
        if label == "overflow" {
            app.update_window(handle, |_, w, cx| {
                shell.update(cx, |s, cx| {
                    s.vault_subpages.notes.apply(A::ToggleFormatMenu);
                    cx.notify();
                });
                w.render_frame(cx);
            })
            .unwrap();
            app.run_until_parked();
            app.update_window(handle, |_, w, cx| {
                w.simulate_next_frame(cx);
                w.render_frame(cx);
                assert!(shell.read(cx).vault_subpages.notes.format_menu_open);
            })
            .unwrap();
        }
        if matches!(label, "reorder" | "move") {
            let notes = VaultRuntime::open_in_dir(root.to_owned(), true)
                .unwrap()
                .to_ui_subpages()
                .notes
                .notes;
            let rows = notes
                .into_iter()
                .map(|n| (n.id, n.group))
                .collect::<Vec<_>>();
            std::fs::write(
                out.join(format!("g-notes-{label}.json")),
                serde_json::to_vec(&rows).unwrap(),
            )
            .unwrap();
        }
        let image = app.capture_screenshot(handle).unwrap();
        image
            .save(out.join(format!("g-notes-{label}.png")))
            .unwrap();
        if label.starts_with("tasks-") {
            let y = if label == "tasks-reading" { 376. } else { 415. };
            let scale = image.width() / width as u32;
            // The mounted marker is a 16px filled square for the first task.
            // Native fallback checkboxes have a smaller, offset outline.
            let top = (y as u32 - 33) * scale;
            let checked = image.get_pixel(545*scale, top).0;
            let empty = image.get_pixel(545*scale, top + 28*scale).0;
            assert_ne!(checked, empty, "{label} missing painted marker");
            eprintln!("{label} checkbox ink {checked:?} empty {empty:?}");
            for checked in [true, false] {
                app.update_window(handle, |_, w, cx| {
                    use gpui_kit::InputEvent as _;
                    let position = point(px(551.), px(y));
                    let button = MouseButton::Left;
                    let modifiers = Modifiers::default();
                    w.dispatch_event(MouseDownEvent { button, position, modifiers, click_count: 1, first_mouse: false }.to_platform_input(), cx);
                    w.render_frame(cx);
                    w.dispatch_event(MouseUpEvent { button, position, modifiers, click_count: 1 }.to_platform_input(), cx);
                    w.render_frame(cx);
                }).unwrap();
                for _ in 0..3 {
                    app.run_until_parked();
                    app.update_window(handle, |_, w, cx| {w.simulate_next_frame(cx); w.render_frame(cx);}).unwrap();
                }
                app.update_window(handle, |_, _, cx| {
                    let notes=&shell.read(cx).vault_subpages.notes.notes;
                    let text=&notes.iter().find(|n|n.id=="n1").unwrap().markdown;
                    let marker=if checked { "[x]" } else { "[ ]" };
                    assert!(text.contains(&format!("{marker} Confirm rollback")), "{label} expected {marker}");
                    assert!(text.contains("[x] Verify package") && text.contains("[ ] fenced task"));
                    assert_eq!(text.matches("data:image/png;base64,").count(), 2);
                    eprintln!("{label} marker {marker} at (551, {y})");
                }).unwrap();
            }
        }
        if label == "image-selected" {
            // Selection uses an outline only. Tinting the image changes the center sample.
            let ratio = image.width() / width as u32;
            let sample = image.get_pixel(590 * ratio, 260 * ratio).0;
            eprintln!("selected image center {sample:?}");
            let live = image::open(out.join("g-notes-sized-live.png")).unwrap().to_rgba8();
            assert_eq!(sample, live.get_pixel(590 * ratio, 260 * ratio).0);
        }
        if label.starts_with("sized-") {
            let ratio = image.width() / width as u32;
            // Measure each rectangle separately. Texture filtering lightens
            // the outer pixels of this deliberately tiny test image.
            let mut shapes = Vec::new();
            // CSS rounds the corners. Even an 8px source magnified to 80px
            // should retain its center color just inside a straight edge.
            let y = if label == "sized-live" { 260 } else { 221 };
            let center = image.get_pixel(590*ratio,y*ratio).0;
            let edge = image.get_pixel(551*ratio,y*ratio).0;
            assert_eq!(edge, center, "atlas gutter visible at {label}");
            let top = if label == "sized-live" { 242 } else { 203 };
            assert_ne!(image.get_pixel(550*ratio,top*ratio).0, center);
            let mut height = 0;
            let mut width = 0;
            for row in image.rows() {
                let count = row.filter(|p| {
                    let [r, g, b, _] = p.0;
                    r > b && b.saturating_sub(g) > 35 && r.saturating_sub(g) > 45
                }).count() as u32;
                if count > 0 {
                    width = width.max(count);
                    height += 1;
                } else if height > 0 {
                    shapes.push((width, height));
                    (width, height) = (0, 0);
                }
            }
            eprintln!("{label} measured {shapes:?} at {ratio}x");
            assert_eq!(shapes, [(80 * ratio, 40 * ratio), (96 * ratio, 48 * ratio)]);
        }

    }
}
