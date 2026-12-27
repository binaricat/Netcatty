use super::super::ui_test_support::{click, window};
use super::*;
use gpui_kit::test::TestWindowExt;

fn painted_tabs(ui: &mut VisualTestContext, expected: Hsla) {
    ui.update(|w, cx| {
        w.render_frame(cx);
        assert!(
            w.painted_quads()
                .iter()
                .any(|q| q.bounds.size.width.0 / w.scale_factor() > 800.
                    && q.bounds.size.height.0 / w.scale_factor() < 80.
                    && q.bounds.size.height.0 / w.scale_factor() > 24.
                    && q.background.as_solid() == Some(expected)),
            "expected selected view's tab strip to be drawn in {expected:?}"
        );
    });
}
fn painted_document(ui: &mut VisualTestContext, tokens: NetcattyTokens) {
    ui.update(|w,_| w.activate_window());
    ui.run_until_parked();
    click(ui, "editor-code-surface");
    ui.simulate_input("!");
    ui.run_until_parked();
    let body = ui.debug_bounds("editor-code-surface").unwrap();
    ui.update(|w, cx| {
        w.render_frame(cx);
        let scale = w.scale_factor();
        let quads = w.painted_quads();
        let in_document = |q: &gpui_kit::Quad| {
            let middle = q.bounds.center();
            body.contains(&point(px(middle.x.0/scale),px(middle.y.0/scale)))
        };
        assert!(quads.iter().any(|q| in_document(q) && q.bounds.size.width.0/scale>100. && q.background.as_solid()==Some(tokens.foreground.alpha(8./255.))), "document active row must use the active host foreground at Monaco opacity");
        assert!(quads.iter().any(|q| in_document(q) && q.bounds.size.width.0/scale<=2. && q.bounds.size.height.0/scale>8. && q.background.as_solid()==Some(tokens.primary)), "document caret must use the active host accent");
    });
}
fn painted_tree(ui: &mut VisualTestContext, id: &str) {
    // The sidebar is mounted while its opening frame is still fully clipped.
    ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(250));
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    let tree = ui.debug_bounds("terminal-host-tree-sidebar").unwrap();
    let theme = netcatty_terminal::themes::theme_by_id(id).unwrap();
    let expected = crate::theme::netcatty_tokens_from_terminal_theme(
        &crate::theme::renderer_to_domain_theme(&theme),
    )
    .host_tree_bg;
    ui.update(|w, cx| {
        w.render_frame(cx);
        assert!(
            w.painted_quads().iter().any(|q| {
                let scale = w.scale_factor();
                let width = q.bounds.size.width.0 / scale;
                let height = q.bounds.size.height.0 / scale;
                (width - f32::from(tree.size.width)).abs() < 1.1
                    && (height - f32::from(tree.size.height)).abs() < 1.1
                    && q.background.as_solid() == Some(expected)
            }),
            "actual host tree did not paint the selected document theme"
        );
    });
}
fn editor_until(ui: &mut VisualTestContext, predicate: impl Fn(&App) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        ui.run_until_parked();
        if ui.update(|w, cx| {
            w.render_frame(cx);
            predicate(cx)
        }) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "document read or write did not complete"
        );
        std::thread::sleep(std::time::Duration::from_millis(8));
    }
}

pub(in crate::shell) fn open_local_editor(
    ui: &mut VisualTestContext,
    shell: &Entity<NetcattyShell>,
    path: &std::path::Path,
) {
    open_owned_file(ui,shell,path,None);
}

pub(in crate::shell) fn open_owned_file(ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>, path: &std::path::Path, owner: Option<&str>) {
    ui.update(|w, cx| {
        w.activate_window();
        shell.update(cx, |s, cx| {
            s.open_sftp_editor(
                crate::chrome::sftp::state::OpenEditorRequest {
                    title: path.file_name().unwrap().to_string_lossy().into_owned(),
                    path: path.to_string_lossy().into_owned(),
                    host_label: "Local".into(),
                    fs_key: "local".into(),
                    owner_tab_id: owner.map(str::to_owned).unwrap_or_else(||s.sftp_state.left.active_tab().unwrap().id.clone()),
                    host_id: "local".into(),
                    size: path.metadata().unwrap().len(),
                    encoding: "utf-8".into(),
                },
                false,
                cx,
            )
        });
    });
    editor_until(ui, |cx| {
        shell
            .read(cx)
            .editor_state
            .modal
            .as_ref()
            .is_some_and(|m| !m.loading)
    });
}

#[::core::prelude::v1::test]
fn file_search_highlights_every_occurrence_and_replaces_the_selected_text() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("同一行.txt");
    let original = "猫 cat cat\r\ncats cat\r\n";
    std::fs::write(&path, original).unwrap();
    let (_app, shell, mut ui) = window(tmp.path());
    click(&mut ui, "root-tab-sftp");
    open_local_editor(&mut ui, &shell, &path);
    let key = ui.update(|_, cx| {
        format!(
            "modal-{}",
            shell
                .read(cx)
                .editor_state
                .modal
                .as_ref()
                .unwrap()
                .instance_id
        )
    });
    let document_before = ui.debug_bounds("editor-document-container").unwrap();
    click(&mut ui, "editor-code-surface");
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-up shift-right"
    } else {
        "ctrl-home shift-right"
    });
    ui.run_until_parked();
    ui.update(|_, cx| {
        assert_eq!(
            crate::chrome::editor::selected_find_query(&key, cx).as_deref(),
            Some("猫"),
            "the mounted file must receive the actual selection"
        );
    });
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-f"
    } else {
        "ctrl-f"
    });
    ui.run_until_parked();
    ui.update(|w, cx| {
        w.render_frame(cx);
        assert!(
            shell
                .read(cx)
                .editor_state
                .modal
                .as_ref()
                .unwrap()
                .find
                .open(),
            "the mounted file must receive the Find shortcut"
        );
        assert_eq!(
            shell
                .read(cx)
                .editor_state
                .modal
                .as_ref()
                .unwrap()
                .find
                .query(),
            "猫"
        );
    });
    let document_with_find = ui.debug_bounds("editor-document-container").unwrap();
    let widget = ui.debug_bounds("editor-find-bar").unwrap();
    assert_eq!(
        document_with_find, document_before,
        "the overlay must not move the first line"
    );
    assert_eq!(widget.size.width, px(419.0));
    assert_eq!(widget.size.height, px(33.0));
    assert_eq!(widget.origin.y, document_before.origin.y);
    assert!(widget.origin.x > document_before.origin.x);
    ui.simulate_input("cat");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    let ranges = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            w.render_frame(cx);
            crate::chrome::editor::mounted_find_ranges(&key, cx)
        })
    };
    let hits: Vec<_> = original
        .match_indices("cat")
        .map(|(i, _)| i..i + 3)
        .collect();
    let (body, ruler, selection) = ranges(&mut ui);
    assert_eq!(body, hits);
    assert_eq!(ruler, hits);
    assert_eq!(selection, hits[0]);
    ui.simulate_keystrokes("shift-enter");
    ui.run_until_parked();
    assert_eq!(ranges(&mut ui).2, hits[3]);
    ui.simulate_keystrokes("f3");
    ui.run_until_parked();
    assert_eq!(ranges(&mut ui).2, hits[0]);
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-alt-w"
    } else {
        "alt-w"
    });
    ui.run_until_parked();
    assert_eq!(ranges(&mut ui).0.len(), 3);
    click(&mut ui, "editor-find-next");
    let (body, ruler, selection) = ranges(&mut ui);
    assert_eq!(
        body,
        vec![hits[0].clone(), hits[1].clone(), hits[3].clone()]
    );
    assert_eq!(ruler, body);
    assert_eq!(selection, hits[1]);
    click(&mut ui, "editor-find-selection");
    let (body, ruler, selection) = ranges(&mut ui);
    assert_eq!(body, vec![hits[1].clone()]);
    assert_eq!(ruler, body);
    assert_eq!(selection, hits[1]);
    let scope_color: Hsla = rgb(0xe8c547).into();
    let paints_scope = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            w.render_frame(cx);
            w.painted_quads()
                .iter()
                .any(|q| q.background.as_solid() == Some(scope_color.alpha(34.0 / 255.0)))
        })
    };
    assert!(paints_scope(&mut ui));
    click(&mut ui, "editor-find-selection");
    assert!(!paints_scope(&mut ui));
    assert_eq!(ranges(&mut ui).0.len(), 3);
    click(&mut ui, "editor-find-next");
    click(&mut ui, "editor-find-toggle-rep");
    click(&mut ui, "editor.replace");
    ui.simulate_input("dog");
    ui.run_until_parked();
    click(&mut ui, "editor-btn-replace-one");
    let text = |ui: &mut VisualTestContext| {
        ui.update(|_, cx| {
            shell
                .read(cx)
                .editor_state
                .modal
                .as_ref()
                .unwrap()
                .content
                .clone()
        })
    };
    assert_eq!(text(&mut ui), "猫 cat dog\r\ncats cat\r\n");
    click(&mut ui, "editor-find-close");
    assert!(ranges(&mut ui).0.is_empty());
    click(&mut ui, "editor-code-surface");
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-z"
    } else {
        "ctrl-z"
    });
    ui.run_until_parked();
    assert_eq!(text(&mut ui), original);
    assert_eq!(std::fs::read(&path).unwrap(), original.as_bytes());
    click(&mut ui, "editor-btn-find");
    ui.simulate_input("cat");
    ui.run_until_parked();
    click(&mut ui, "editor-find-toggle-rep");
    click(&mut ui, "editor-btn-replace-all");
    let saved = "猫 dog dog\r\ncats dog\r\n";
    assert_eq!(text(&mut ui), saved);
    assert_eq!(&saved[ranges(&mut ui).2], "dog");
    click(&mut ui, "editor-btn-save");
    editor_until(&mut ui, |cx| {
        shell
            .read(cx)
            .editor_state
            .modal
            .as_ref()
            .is_some_and(|m| !m.is_dirty() && !m.is_read_only())
    });
    assert_eq!(std::fs::read(&path).unwrap(), saved.as_bytes());
}

#[::core::prelude::v1::test]
fn file_search_starts_at_the_selected_duplicate_when_the_query_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("anchor.txt");
    std::fs::write(&path, "cat line\ncat line\ncat tail").unwrap();
    let (_app, shell, mut ui) = window(dir.path());
    click(&mut ui, "root-tab-sftp");
    open_local_editor(&mut ui, &shell, &path);
    let key = ui.update(|_, cx| {
        format!(
            "modal-{}",
            shell
                .read(cx)
                .editor_state
                .modal
                .as_ref()
                .unwrap()
                .instance_id
        )
    });
    click(&mut ui, "editor-code-surface");
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-up down shift-right shift-right shift-right cmd-f"
    } else {
        "ctrl-home down shift-right shift-right shift-right ctrl-f"
    });
    let selected = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.render_frame(cx);
            crate::chrome::editor::mounted_find_ranges(&key, cx).2
        })
    };
    assert_eq!(selected(&mut ui), 9..12);
    ui.simulate_input("line");
    assert_eq!(selected(&mut ui), 13..17);
}

#[::core::prelude::v1::test]
fn file_whitespace_only_marks_selected_spaces_and_switches_with_the_open_document() {
    let dir = tempfile::tempdir().unwrap();
    let path=dir.path().join("whitespace.txt");
    let text="A B\tC  D\n E\tF";
    std::fs::write(&path,text).unwrap();
    let (mut app,shell,mut ui)=window(dir.path());
    ui.update(|_,cx|cx.set_reduce_motion(true));
    click(&mut ui,"root-tab-sftp");
    open_local_editor(&mut ui,&shell,&path);
    let theme=|ui:&mut VisualTestContext,mode|{
        ui.update(|_,cx|shell.read(cx).appearance.clone().update(cx,|s,cx|s.set_theme_mode(mode,cx)));
        ui.run_until_parked();
    };
    let dots=|ui:&mut VisualTestContext,color:u32|{
        ui.run_until_parked();
        let body=ui.debug_bounds("editor-code-surface").unwrap();
        ui.update(|w,cx|{
            w.render_frame(cx);
            let scale=w.scale_factor();
            let expected:Hsla=rgba(color).into();
            w.painted_quads().into_iter().filter(|q|q.background.as_solid()==Some(expected))
                .filter(|q|{
                    let center=point(px(q.bounds.center().x.0/scale),px(q.bounds.center().y.0/scale));
                    body.contains(&center) && q.corner_radii.top_left.0>0.
                        && (q.bounds.size.width.0-q.bounds.size.height.0).abs()<=1.1*scale
                }).map(|q|(q.bounds.origin.x.0.round() as i32,q.bounds.origin.y.0.round() as i32))
                .collect::<std::collections::HashSet<_>>().len()
        })
    };
    theme(&mut ui,crate::theme::ThemeModePreference::Dark);
    click(&mut ui,"editor-code-surface");
    let all=if cfg!(target_os="macos"){"cmd-a"}else{"ctrl-a"};
    assert_eq!(dots(&mut ui,0xe3e4e229),0);
    ui.simulate_keystrokes(all);
    assert_eq!(dots(&mut ui,0xe3e4e229),4);
    theme(&mut ui,crate::theme::ThemeModePreference::Light);
    assert_eq!(dots(&mut ui,0xe3e4e229),0);
    assert_eq!(dots(&mut ui,0x33333333),4);
    ui.simulate_keystrokes("left");
    assert_eq!(dots(&mut ui,0x33333333),0);
    for _ in 0..6 {ui.simulate_keystrokes("shift-right");}
    assert_eq!(dots(&mut ui,0x33333333),2);
    assert_eq!(std::fs::read_to_string(path).unwrap(),text);
    app.quit();
}

#[::core::prelude::v1::test]
fn file_brackets_follow_real_syntax_selection_and_document_theme() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("scopes.js");
    let source = "{ outer: [ (1) ] } // [ ignored ]\nconst value = \"{\";\n}";
    std::fs::write(&file, source).unwrap();
    let (_app, shell, mut ui) = window(dir.path());
    ui.update(|_, cx| cx.set_reduce_motion(true));
    click(&mut ui, "root-tab-sftp");
    open_local_editor(&mut ui, &shell, &file);
    let key = ui.update(|_, cx| {
        format!(
            "modal-{}",
            shell
                .read(cx)
                .editor_state
                .modal
                .as_ref()
                .unwrap()
                .instance_id
        )
    });
    let theme = |ui: &mut VisualTestContext, mode| {
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.appearance.update(cx, |a, cx| a.set_theme_mode(mode, cx))
            })
        });
        ui.run_until_parked();
    };
    let check = |ui: &mut VisualTestContext, expect_pair: bool, colors: Option<[u32; 3]>| {
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.render_frame(cx);
            let (pair, inks) = crate::chrome::editor::mounted_brackets(&key, cx);
            let token = shell.read(cx).appearance.read(cx).tokens().primary;
            let scale = w.scale_factor();
            let painted = w
                .painted_quads()
                .iter()
                .filter(|q| {
                    q.background.as_solid() == Some(token.alpha(20. / 255.))
                        && q.border_color == token.alpha(64. / 255.)
                        && (q.border_widths.left.0 / scale - 1.).abs() < 0.1
                })
                .map(|q| (q.bounds.origin.x.0 as i32, q.bounds.origin.y.0 as i32))
                .collect::<std::collections::HashSet<_>>()
                .len();
            assert_eq!(pair.is_some(), expect_pair, "{pair:?}");
            assert_eq!(
                painted,
                if expect_pair { 2 } else { 0 },
                "matching frames for {pair:?} in the document palette {token:?}"
            );
            if let Some(colors) = colors {
                for (at, color) in [0, 9, 11].into_iter().zip(colors) {
                    assert_eq!(
                        inks.get(&at),
                        Some(&rgb(color).into()),
                        "ink at {at}: {inks:?}"
                    );
                }
                assert!(
                    !inks.contains_key(&source.find("[ ignored").unwrap()),
                    "comment"
                );
                assert!(
                    !inks.contains_key(&(source.find(r#""{""#).unwrap() + 1)),
                    "string"
                );
                assert_eq!(
                    inks.get(&(source.len() - 1)),
                    Some(&rgb(0xff1212).alpha(0.8).into())
                );
            }
            pair
        })
    };
    theme(&mut ui, crate::theme::ThemeModePreference::Dark);
    click(&mut ui, "editor-code-surface");
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-up right right right"
    } else {
        "ctrl-home right right right"
    });
    assert_eq!(
        check(&mut ui, true, Some([0xffd700, 0xda70d6, 0x179fff])),
        Some([0..1, 17..18])
    );
    ui.simulate_keystrokes("shift-right");
    check(&mut ui, false, None);
    ui.simulate_keystrokes("left");
    theme(&mut ui, crate::theme::ThemeModePreference::Light);
    check(&mut ui, true, Some([0x0431fa, 0x319331, 0x7b3814]));
    click(&mut ui, "editor-btn-find");
    check(&mut ui, true, None);
    ui.simulate_input("outer");
    check(&mut ui, false, None);

    assert_eq!(std::fs::read_to_string(&file).unwrap(), source);
}

#[::core::prelude::v1::test]
fn file_brackets_use_plain_text_and_custom_nginx_rules_after_edits() {
    for (name, source, caret, wanted, colors) in [
        (
            "notes.txt",
            r#"x "{inside}" (plain)"#,
            6,
            Some([3..4, 10..11]),
            false,
        ),
        (
            "nginx.conf",
            "server { listen [80]; } # { ignored }",
            17,
            Some([7..8, 22..23]),
            true,
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        std::fs::write(&path, source).unwrap();
        let (_app, shell, mut ui) = window(dir.path());
        click(&mut ui, "root-tab-sftp");
        open_local_editor(&mut ui, &shell, &path);
        let key = ui.update(|_, cx| {
            format!(
                "modal-{}",
                shell
                    .read(cx)
                    .editor_state
                    .modal
                    .as_ref()
                    .unwrap()
                    .instance_id
            )
        });
        click(&mut ui, "editor-code-surface");
        ui.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-up"
        } else {
            "ctrl-home"
        });
        for _ in 0..caret {
            ui.simulate_keystrokes("right");
        }
        let read = |ui: &mut VisualTestContext| {
            ui.run_until_parked();
            ui.update(|w, cx| {
                w.render_frame(cx);
                crate::chrome::editor::mounted_brackets(&key, cx)
            })
        };
        let (pair, ink) = read(&mut ui);
        assert_eq!(pair, wanted, "{name}");
        assert_eq!(!ink.is_empty(), colors, "{name}");
        if colors {
            assert!(
                !ink.contains_key(&16),
                "Nginx square brackets are ordinary text"
            );
            assert!(!ink.contains_key(&26), "Nginx comment brace");
        }
        ui.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-a"
        });
        ui.simulate_input("a {text} z");
        ui.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-up right right right right"
        } else {
            "ctrl-home right right right right"
        });
        assert_eq!(read(&mut ui).0, Some([2..3, 7..8]), "{name} edited");
        click(&mut ui, "editor-btn-save");
        editor_until(&mut ui, |_| {
            std::fs::read_to_string(&path).ok().as_deref() == Some("a {text} z")
        });
    }
}

#[::core::prelude::v1::test]
fn file_minimap_paints_real_code_and_scrolls_without_moving_the_edit_selection() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("overview.ini");
    let mut text = String::from("[editor]\n");
    for n in 0..700 {
        if n % 5 == 0 {
            text.push_str("; A comment with 中文\n");
        } else {
            text.push_str(&format!("thing_{n} = 值{n}\n"));
        }
    }
    std::fs::write(&path, &text).unwrap();
    let (_app, shell, mut ui) = window(tmp.path());
    click(&mut ui, "root-tab-sftp");
    open_local_editor(&mut ui, &shell, &path);
    let key = ui.update(|_, cx| {
        format!(
            "modal-{}",
            shell
                .read(cx)
                .editor_state
                .modal
                .as_ref()
                .unwrap()
                .instance_id
        )
    });
    let state = |ui: &mut VisualTestContext| {
        for _ in 0..3 {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
        }
        ui.update(|_, cx| crate::chrome::editor::mounted_minimap(&key, cx))
    };
    let (at_top, sel, first, width, pixels) = state(&mut ui);
    assert_eq!((at_top, first), (0., 0));
    let colors: std::collections::HashSet<_> =
        pixels.chunks_exact(4).map(|c| [c[0], c[1], c[2]]).collect();
    assert!(colors.len() > 6, "glyphs from the actual highlighted file");
    assert!(
        pixels
            .chunks_exact(width * 4)
            .all(|row| row[..4] == pixels[..4]),
        "empty left gutter"
    );
    let bounds = ui.debug_bounds("editor-minimap").unwrap();
    let target = point(bounds.center().x, bounds.top() + bounds.size.height * 0.8);
    ui.simulate_click(target, Modifiers::default());
    let (scroll, selected, start, _, _) = state(&mut ui);
    assert!(
        scroll < -1000. && start > 0,
        "scroll {scroll}, first row {start}"
    );
    assert_eq!(selected, sel);
    let up = point(target.x, bounds.top() + px(5.));
    ui.simulate_click(up, Modifiers::default());
    let (scroll_up, selected, _, _, _) = state(&mut ui);
    assert!(scroll_up > scroll);
    assert_eq!(selected, sel);
    // Drag the initial thumb, then scroll over the overview itself.
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-up"
    } else {
        "ctrl-home"
    });
    let (top, _, _, _, _) = state(&mut ui);
    assert!(top.abs() < 1.);
    let thumb = point(bounds.center().x, bounds.top() + px(3.));
    ui.simulate_event(MouseDownEvent {
        position: thumb,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    let dragged = point(thumb.x, thumb.y + bounds.size.height * 0.45);
    ui.simulate_event(MouseMoveEvent {
        position: dragged,
        pressed_button: Some(MouseButton::Left),
        ..Default::default()
    });
    ui.simulate_event(MouseUpEvent {
        position: dragged,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    let (drag_y, selection, _, _, _) = state(&mut ui);
    assert!(drag_y < -2000., "dragged to {drag_y}");
    assert_eq!(selection, sel);
    ui.simulate_event(ScrollEvent {
        position: dragged,
        delta: ScrollDelta::Pixels(point(px(0.), px(-120.))),
        ..Default::default()
    });
    let (wheel_y, selected, _, _, _) = state(&mut ui);
    assert!(wheel_y < drag_y - 50., "wheel from {drag_y} to {wheel_y}");
    assert_eq!(selected, sel);

    let doc = ui.debug_bounds("editor-document-container").unwrap();
    assert_eq!(bounds.right() + px(14.), doc.right());
    click(&mut ui, "editor-btn-find");
    ui.simulate_input("thing");
    state(&mut ui);
    ui.update(|w, cx| {
        w.render_frame(cx);
        let scale = w.scale_factor();
        assert!(
            w.painted_quads().iter().any(|q| {
                let x = q.bounds.origin.x.0 / scale;
                x >= bounds.left().as_f32()
                    && x < bounds.right().as_f32()
                    && (q.bounds.size.height.0 / scale - 2.).abs() < 0.1
                    && q.background.as_solid() == Some(rgb(0xd18616).into())
            }),
            "real file's search hits drawn in the overview"
        );
    });
    let original_scale=ui.update(|w,_|w.scale_factor());
    let mut widths=vec![];
    for scale in [2.,1.5] {
        ui.simulate_scale_factor_change(scale);
        let (_,_,_,raster_width,_)=state(&mut ui);
        let bounds=ui.debug_bounds("editor-minimap").unwrap();
        assert_eq!(raster_width,(bounds.size.width.as_f32()*scale).floor() as usize);
        widths.push(bounds.size.width);
    }
    assert!(widths[1]<widths[0],"scale-specific column widths {widths:?}");
    ui.simulate_scale_factor_change(original_scale);
    state(&mut ui);
    let last = ui.update(|window, cx| {
        let image = crate::chrome::editor::mounted_minimap_image(&key, cx);
        assert!(window.has_image_atlas_entry(&image));
        image
    });
    click(&mut ui, "editor-btn-modal-close");
    ui.run_until_parked();
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(shell.read(cx).editor_state.modal.is_none());
        assert!(!window.has_image_atlas_entry(&last), "closed file retained its minimap");
    });
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
}

#[::core::prelude::v1::test]
fn file_search_drag_double_click_and_narrow_windows_match_the_document() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("sizes.txt");
    std::fs::write(&file, "first line\nsecond line").unwrap();
    let (_app, shell, mut ui) = window(dir.path());
    click(&mut ui, "root-tab-sftp");
    open_local_editor(&mut ui, &shell, &file);
    click(&mut ui, "editor-btn-find");
    let frame = |ui: &mut VisualTestContext| {
        for _ in 0..3 {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
        }
    };
    frame(&mut ui);
    let bounds = |ui: &mut VisualTestContext| ui.debug_bounds("editor-find-bar").unwrap();
    let edge = |ui: &mut VisualTestContext| ui.debug_bounds("editor-find-resize").unwrap().center();
    let original = bounds(&mut ui);
    let start = edge(&mut ui);
    let end = start - point(px(64.), px(0.));
    ui.simulate_event(MouseMoveEvent {
        position: start,
        ..Default::default()
    });
    ui.simulate_event(MouseDownEvent {
        position: start,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    for x in [8., 40., 64.] {
        ui.simulate_event(MouseMoveEvent {
            position: start - point(px(x), px(0.)),
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
    }
    ui.simulate_event(MouseUpEvent {
        position: end,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    frame(&mut ui);
    let dragged = bounds(&mut ui);
    assert_eq!(dragged.right(), original.right());
    assert!(
        (dragged.size.width - original.size.width - px(64.)).abs() < px(1.1),
        "dragged {dragged:?}, original {original:?}"
    );
    let twice = |ui: &mut VisualTestContext| {
        let position = edge(ui);
        ui.simulate_event(MouseDownEvent {
            position,
            button: MouseButton::Left,
            click_count: 2,
            ..Default::default()
        });
        ui.simulate_event(MouseUpEvent {
            position,
            button: MouseButton::Left,
            click_count: 2,
            ..Default::default()
        });
        frame(ui);
    };
    twice(&mut ui);
    assert_eq!(bounds(&mut ui).size.width, px(419.));
    twice(&mut ui);
    let doc = ui.debug_bounds("editor-document-container").unwrap();
    let map=ui.debug_bounds("editor-minimap").unwrap();
    assert_eq!(bounds(&mut ui).size.width, doc.size.width - px(43.) - map.size.width);
    assert_eq!(map.right()+px(14.),doc.right());
    assert_eq!(bounds(&mut ui).right()+px(14.),map.left());
    twice(&mut ui);
    let parent = ui.update(|w, _| w.viewport_size());
    for (width, expected, nav) in [(417., 257., true), (345., 170., false)] {
        ui.simulate_resize(gpui_kit::size(px(width), parent.height));
        frame(&mut ui);
        let doc = ui.debug_bounds("editor-document-container").unwrap();
        let finder = bounds(&mut ui);
        assert_eq!(finder.size.width, px(expected), "document {doc:?}");
        assert!(finder.left() >= doc.left());
        assert!(ui.debug_bounds("editor-find-count").is_none());
        assert!(ui.debug_bounds("editor-find-next").is_some());
        assert_eq!(ui.debug_bounds("editor-find-regex").is_some(), nav);
    }
    ui.simulate_resize(parent);
    frame(&mut ui);
    assert_eq!(bounds(&mut ui).size.width, px(419.));
    assert!(ui.debug_bounds("editor-find-count").is_some());
    assert!(ui.debug_bounds("editor-find-next").is_some());
    click(&mut ui, "editor.find");
    ui.simulate_input("line");
    frame(&mut ui);
    ui.simulate_keystrokes("alt-enter");
    ui.simulate_input("row");
    frame(&mut ui);
    click(&mut ui, "editor-btn-save");
    editor_until(&mut ui, |cx| {
        shell
            .read(cx)
            .editor_state
            .modal
            .as_ref()
            .is_some_and(|m| !m.is_dirty() && !m.is_read_only())
    });
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "first row\nsecond row"
    );
}

#[::core::prelude::v1::test]
fn file_search_keeps_independent_results_in_the_main_and_detached_windows() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("one.txt");
    let second = dir.path().join("two.txt");
    std::fs::write(&first, "One two ONE two two").unwrap();
    std::fs::write(&second, "two one two").unwrap();
    let (app, shell, mut main) = window(dir.path());
    click(&mut main, "root-tab-sftp");
    open_local_editor(&mut main, &shell, &first);
    click(&mut main, "editor-btn-popout");
    editor_until(&mut main, |cx| shell.read(cx).editor_window.is_some());
    let mut detached = VisualTestContext::from_window(
        main.update(|_, cx| shell.read(cx).editor_window.unwrap()),
        &app,
    );
    detached.update(|w, cx| {
        w.activate_window();
        w.render_frame(cx);
    });
    click(&mut detached, "editor-btn-find");
    detached.simulate_input("one");
    detached.run_until_parked();
    let detached_id = main.update(|_, cx| {
        shell
            .read(cx)
            .editor_state
            .active_detached_tab()
            .unwrap()
            .id
            .clone()
    });
    let marks = |ui: &mut VisualTestContext, key: &str| {
        ui.update(|w, cx| {
            w.render_frame(cx);
            crate::chrome::editor::mounted_find_ranges(key, cx)
        })
    };
    assert_eq!(marks(&mut detached, &detached_id).0, vec![0..3, 8..11]);
    open_local_editor(&mut main, &shell, &second);
    assert!(main.debug_bounds("editor-find-bar").is_none());
    let main_id = main.update(|_, cx| {
        format!(
            "modal-{}",
            shell
                .read(cx)
                .editor_state
                .modal
                .as_ref()
                .unwrap()
                .instance_id
        )
    });
    click(&mut main, "editor-btn-find");
    main.simulate_input("two");
    main.run_until_parked();
    assert_eq!(marks(&mut main, &main_id).0, vec![0..3, 8..11]);
    assert_eq!(marks(&mut detached, &detached_id).0, vec![0..3, 8..11]);
    click(&mut detached, "editor-find-next");
    assert_eq!(marks(&mut detached, &detached_id).2, 8..11);
    assert_eq!(marks(&mut main, &main_id).2, 0..3);
    click(&mut main, "editor-find-next");
    click(&mut main, "editor-find-selection");
    click(&mut main, "editor-find-toggle-rep");
    click(&mut main, "editor.replace");
    main.simulate_input("xx");
    main.run_until_parked();
    click(&mut main, "editor-btn-replace-all");
    click(&mut main, "editor-btn-save");
    editor_until(&mut main, |cx| {
        shell
            .read(cx)
            .editor_state
            .modal
            .as_ref()
            .is_some_and(|m| !m.is_dirty() && !m.is_read_only())
    });
    assert_eq!(std::fs::read_to_string(&second).unwrap(), "two one xx");
    click(&mut main, "editor-find-close");
    assert!(main.debug_bounds("editor-find-bar").is_none());
    assert!(detached.debug_bounds("editor-find-bar").is_some());
    assert_eq!(marks(&mut detached, &detached_id).2, 8..11);
    click(&mut detached, "editor.find");
    detached.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-alt-f"
    } else {
        "ctrl-h"
    });
    detached.run_until_parked();
    detached.update(|w, cx| w.render_frame(cx));
    detached.simulate_input("ram");
    detached.run_until_parked();
    click(&mut detached, "editor-replace-preserve-case");
    click(&mut detached, "editor-btn-replace-all");
    click(&mut detached, "editor-btn-save");
    editor_until(&mut detached, |cx| {
        shell
            .read(cx)
            .editor_state
            .active_detached_tab()
            .is_some_and(|t| !t.is_dirty() && !t.is_saving())
    });
    assert_eq!(
        std::fs::read_to_string(&first).unwrap(),
        "Ram two RAM two two"
    );
}

#[::core::prelude::v1::test]
fn host_tree_tracks_focused_pane_falls_back_in_tree_order_and_excludes_plugin_tabs() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(temp.path().to_owned(), true).unwrap();
    for (id, theme) in [("left", "dracula"), ("right", "netcatty-light")] {
        vault.upsert_host(serde_json::from_value(serde_json::json!({
            "id":id, "label":id, "hostname":"localhost", "protocol":"local",
            "localShell":"/bin/sh", "themeOverride":true, "theme":theme
        })).unwrap()).unwrap();
    }
    SettingsRuntime::open_in_dir(temp.path().to_owned()).unwrap()
        .update_settings(|s| s.follow_app_terminal_theme = false).unwrap();
    let (mut app, shell, mut ui) = window(temp.path());
    let (tab, ws, left) = ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.activate_vault_host("left".into(), w, cx);
        let tab = s.active_tab_id.clone();
        let ws = s.workspace_controller.get_workspace(&tab).unwrap();
        let left = ws.read(cx).focused_session_id.clone();
        let spec = s.workspace_controller.sessions.session_launch_spec(&left).unwrap().clone();
        let host = s.vault_runtime.as_ref().unwrap().find_domain_host("right");
        let config = s.terminal_config_for_host(host, cx);
        s.workspace_controller.split_focused_pane(&tab, "right-pane", "right", "localhost",
            spec, TermSplitDirection::Horizontal, None, config, cx).unwrap();
        let right = s.workspace_controller.sessions.get_session("right-pane").unwrap();
        s.apply_host_appearance(&right, host, cx);
        if !s.sidebar_open { s.toggle_sidebar(w, cx); }
        (tab, ws, left)
    }));
    let check_row = |ui: &mut VisualTestContext, id, theme| {
        painted_tree(ui, theme);
        let row = ui.debug_bounds(id).unwrap();
        ui.update(|w, cx| {
            let active = shell.read(cx).last_visible_tree_tokens.unwrap().host_tree_row_active;
            w.render_frame(cx);
            assert!(w.painted_quads().iter().any(|q| q.bounds == row.scale(w.scale_factor())
                && q.background.as_solid() == Some(active)), "active row {id}");
        });
    };
    ui.read(|cx| assert_eq!(ws.read(cx).focused_session_id, left));
    check_row(&mut ui, "sidebar-host-left", "dracula");
    click(&mut ui, "workspace-terminal-pane-right-pane");
    ui.read(|cx| assert_eq!(ws.read(cx).focused_session_id, "right-pane"));
    check_row(&mut ui, "sidebar-host-right", "netcatty-light");
    ui.update(|_, cx| ws.update(cx, |ws, cx| ws.set_focused("stale-pane".into(), cx)));
    check_row(&mut ui, "sidebar-host-left", "dracula");

    let hidden = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("terminal-host-tree-sidebar").is_none());
        assert!(ui.debug_bounds("top-tabs-host-tree-toggle").is_none());
    };
    click(&mut ui, "root-tab-vault");
    hidden(&mut ui);
    click(&mut ui, "root-tab-sftp");
    hidden(&mut ui);
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        // A plugin key can be present in tab order and must still be excluded.
        let mut plugin = s.tabs.iter().find(|t| t.id == tab).unwrap().clone();
        plugin.id = "plugin-view:sample:dashboard".into();
        s.tabs.push(plugin.clone());
        s.set_active_tab_id(plugin.id);
        cx.notify();
    }));
    hidden(&mut ui);
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.set_active_tab_id(tab);
        cx.notify();
    }));
    check_row(&mut ui, "sidebar-host-left", "dracula");
    app.quit();
}

#[::core::prelude::v1::test]
fn editor_and_multiple_log_tabs_restore_their_host_and_recorded_colors() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().to_owned();
    let file = path.join("example.txt");
    std::fs::write(&file, "Content").unwrap();
    let mut vault = VaultRuntime::open_in_dir(path.clone(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"editor-host","label":"Editor host","hostname":"editor.invalid","theme":"dracula","themeOverride":true})).unwrap()).unwrap();
    for (id, theme, hostname) in [
        ("removed", "no-longer-installed", "removed"),
        ("day", "netcatty-light", "foo"),
        ("night", "solarized-dark", "bar"),
    ] {
        let log=serde_json::from_value(serde_json::json!({"id":id,"hostId":"test","hostLabel":hostname,"hostname":hostname,"username":"user","protocol":"ssh","startTime":1740000000000_i64,"localUsername":"user","localHostname":"local","saved":true,"terminalData":"row 1\r\nrow 2\r\n","themeId":theme})).unwrap();
        vault.record_connection_log(log).unwrap();
    }
    SettingsRuntime::open_in_dir(path.clone())
        .unwrap()
        .update_settings(|s| s.follow_app_terminal_theme = false)
        .unwrap();
    let (_app, shell, mut ui) = window(&path);
    let base = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::Logs), w, cx)
        });
        w.render_frame(cx);
        shell.read(cx).appearance.read(cx).tokens()
    });
    let expected = |id: &str| {
        crate::theme::netcatty_tokens_from_terminal_theme(
            &crate::theme::renderer_to_domain_theme(
                &netcatty_terminal::themes::theme_by_id(id).unwrap(),
            ),
        )
        .top_tabs_bg
    };
    click(&mut ui, "log-row-removed");
    let fallback = ui.read(|cx| GlobalTerminalAppearance::current(cx).global.theme);
    painted_tabs(&mut ui, crate::theme::netcatty_tokens_from_terminal_theme(
        &crate::theme::renderer_to_domain_theme(&fallback)).top_tabs_bg);
    click(&mut ui, "work-tab-close-log-removed");
    click(&mut ui, "log-row-day");
    assert!(ui.debug_bounds("work-tab-log-day").is_some());
    assert_eq!(
        ui.update(|_, cx| shell.read(cx).active_tab_id.clone()),
        "log-day"
    );
    painted_tabs(&mut ui, expected("netcatty-light"));
    click(&mut ui, "root-tab-vault");
    painted_tabs(&mut ui, base.top_tabs_bg);
    click(&mut ui, "log-row-night");
    painted_tabs(&mut ui, expected("solarized-dark"));
    click(&mut ui, "work-tab-log-day");
    painted_tabs(&mut ui, expected("netcatty-light"));
    click(&mut ui, "root-tab-vault");
    click(&mut ui, "log-row-day");
    assert_eq!(
        ui.update(|_, cx| shell
            .read(cx)
            .tabs
            .iter()
            .filter(|t| t.kind == WorkTabKind::Log)
            .count()),
        2
    );
    click(&mut ui, "work-tab-close-log-night");
    assert_eq!(
        ui.update(|_, cx| shell.read(cx).active_tab_id.clone()),
        "log-day"
    );
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.open_sftp_editor(
                crate::chrome::sftp::state::OpenEditorRequest {
                    title: "example.txt".into(),
                    path: file.to_string_lossy().into_owned(),
                    host_label: "Editor host".into(),
                    fs_key: "local".into(),
                    owner_tab_id: "local".into(),
                    host_id: "editor-host".into(),
                    size: 7,
                    encoding: "utf-8".into(),
                },
                false,
                cx,
            )
        })
    });
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !ui.update(|_, cx| {
        shell
            .read(cx)
            .editor_state
            .modal
            .as_ref()
            .is_some_and(|m| !m.loading)
    }) {
        ui.run_until_parked();
        assert!(std::time::Instant::now() < end);
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_editor_action(EditorAction::PromoteModalToTab, cx)
        });
        w.render_frame(cx);
    });
    painted_tabs(&mut ui, expected("dracula"));
    let editor_tokens=|ui: &mut VisualTestContext| ui.update(|_,cx| shell.update(cx,|s,cx|s.active_chrome_tokens(cx).unwrap()));
    let dark=editor_tokens(&mut ui);
    painted_document(&mut ui, dark);
    ui.update(|_,cx| shell.update(cx, |s,cx| {
        s.appearance.update(cx, |store,cx| store.set_theme_mode(crate::theme::ThemeModePreference::Light,cx));
        s.apply_terminal_appearance_action(&SidePanelAction::ThemeToggleFollowApp,cx);
    }));
    let light=editor_tokens(&mut ui);
    assert_ne!(light.background, dark.background);
    painted_document(&mut ui, light);
    ui.update(|_,cx| shell.update(cx,|s,cx| s.apply_terminal_appearance_action(&SidePanelAction::ThemeToggleFollowApp,cx)));
    painted_document(&mut ui, dark);
    if ui.debug_bounds("terminal-host-tree-sidebar").is_none() {
        click(&mut ui, "top-tabs-host-tree-toggle");
    }
    assert!(ui.debug_bounds("terminal-host-tree-sidebar").is_some());
    painted_tree(&mut ui, "dracula");
    let last_bg = ui.read(|cx| shell.read(cx).last_visible_tree_tokens.unwrap().host_tree_bg);
    click(&mut ui, "top-tabs-host-tree-toggle");
    click(&mut ui, "work-tab-log-day");
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(ui.read(|cx| shell.read(cx).last_visible_tree_tokens.unwrap().host_tree_bg), last_bg);
    click(&mut ui, "top-tabs-host-tree-toggle");
    assert!(ui.debug_bounds("terminal-host-tree-sidebar").is_some());
    painted_tree(&mut ui, "netcatty-light");
    painted_tabs(&mut ui, expected("netcatty-light"));
    click(&mut ui, "root-tab-vault");
    click(&mut ui, "log-row-night");
    click(&mut ui, "work-tab-log-day");
    click(&mut ui, "log-close");
    painted_tabs(&mut ui, expected("solarized-dark"));
    click(&mut ui, "work-tab-close-log-night");
    assert_eq!(
        ui.update(|_, cx| shell.read(cx).active_tab_id.clone()),
        VAULT_TAB_ID
    );
    painted_tabs(&mut ui, base.top_tabs_bg);
}

#[::core::prelude::v1::test]
fn closing_window_releases_its_editors_and_ai_panels() {
    use crate::chrome::{editor, side_panel::ai_chat};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("closing.txt");
    std::fs::write(&path, "document contents").unwrap();
    let (app, shell, mut ui) = window(dir.path());
    click(&mut ui, "root-tab-sftp");
    open_local_editor(&mut ui, &shell, &path);
    let owner = shell.entity_id();
    let id = ui.update(|w, cx| {
        w.render_frame(cx);
        let id = w.window_handle().window_id();
        let state = shell.read(cx).side_panel_state.ai.clone();
        ai_chat::attach_terminal_selection(id, &state, "terminal selection", cx);
        assert!(ai_chat::panel_count_for_shell(owner, cx) > 0);
        assert!(editor::surface_count_for_window(id, cx) > 0);
        id
    });
    drop(shell);
    ui.update(|w, _| w.remove_window());
    ui.run_until_parked();
    app.update(|cx| {
        let panels = ai_chat::panel_count_for_shell(owner, cx);
        let editors = editor::surface_count_for_window(id, cx);
        assert_eq!((panels, editors), (0, 0));
    });
}
