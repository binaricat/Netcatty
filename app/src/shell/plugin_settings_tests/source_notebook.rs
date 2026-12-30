//! Independent V1 source fixture. No database or monitor bindings.
use super::*;
use crate::chrome::plugins::remote_surface::HostDrawnPageStatus;
use crate::chrome::vault::sidebar::VaultNavSidebarPrefs;
use crate::runtime::plugin_host_views as views;
use netcatty_domain::plugin_semantic::SemanticView;
use netcatty_transport::traits::PluginHostService;
use std::sync::Arc;

mod composition;
mod fieldbook;

#[derive(Default)]
struct Page {
    labels: Vec<String>,
    field: Option<(String, String)>,
    can_save: Option<bool>,
}

impl Page {
    fn has(&self, label: &str) -> bool {
        self.labels.iter().any(|s| s == label)
    }
    fn visit(&mut self, tree: &SemanticView, id: &str) {
        let node = tree.node(id).unwrap();
        match node.kind.as_str() {
            "Input" | "Textarea" => {
                assert!(
                    self.field.is_none(),
                    "editor and list must not share a page"
                );
                self.field = Some((
                    id.to_owned(),
                    node.props["value"].as_str().unwrap().to_owned(),
                ));
            }
            "Button" if node.props["title"] == "Save" => {
                self.can_save = Some(node.props["disabled"] != true)
            }
            "Button" | "ScrollArea" | "Stack" | "Grid" | "Box" | "Text" | "text" => (),
            other => panic!("unexpected control in notebook: {other}"),
        }
        if !node.text.is_empty() {
            self.labels.push(node.text.clone());
        }
        for c in &node.children {
            self.visit(tree, c);
        }
    }
    fn read(tree: &SemanticView) -> Self {
        let mut result = Self::default();
        for root in tree.roots() {
            result.visit(tree, root);
        }
        result
    }
}

struct Notebook<'a> {
    ui: &'a mut VisualTestContext,
    view: String,
}
impl Notebook<'_> {
    fn key(&mut self, name: &'static str) {
        // A button is activated on release. simulate_keystrokes only presses.
        let keystroke = gpui_kit::Keystroke::parse(name).unwrap();
        self.ui.update(|w, cx| w.render_frame(cx));
        self.ui.simulate_event(gpui_kit::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        self.ui.simulate_event(gpui_kit::KeyUpEvent { keystroke });
        self.ui.run_until_parked();
    }

    #[track_caller]
    fn expect(&mut self, check: impl Fn(&Page) -> bool) {
        wait_for(self.ui, |ui| {
            ui.read(|cx| {
                if let HostDrawnPageStatus::Error(error) = views::render_state(&self.view, cx) {
                    panic!("{error}");
                }
                views::semantic_state(&self.view, cx).is_some_and(|tree| check(&Page::read(&tree)))
            })
        });
    }

    #[track_caller]
    fn press(&mut self, button: &'static str, check: impl Fn(&Page) -> bool) {
        let old = self
            .ui
            .read(|cx| Arc::downgrade(&views::semantic_state(&self.view, cx).unwrap()));
        click(self.ui, button);
        self.expect(check);
        assert!(old.upgrade().is_none(), "old tree retained after {button}");
    }

    // Send the value through the same event path as the native input control.
    #[track_caller]
    fn enter(&mut self, value: &str, check: impl Fn(&Page) -> bool) {
        let old = self.ui.update(|_, cx| {
            let tree = views::semantic_state(&self.view, cx).unwrap();
            let (id, previous) = Page::read(&tree).field.unwrap();
            assert_ne!(previous, value);
            let mount = views::mount(&self.view, cx);
            views::send_semantic(
                &self.view,
                &mount,
                serde_json::json!({
                    "type":"input","nodeId":id,"value":value
                }),
                cx,
            )
            .unwrap();
            Arc::downgrade(&tree)
        });
        self.expect(|page| {
            page.field.as_ref().is_some_and(|(_, text)| text == value) && check(page)
        });
        assert!(old.upgrade().is_none(), "old input tree retained");
    }
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/notebook.ncpkg"]
fn notebook_edits_and_releases_views() {
    exercise("notebook", edit);
}

#[::core::prelude::v1::test]
#[ignore = "requires NETCATTY_SOURCE_PACKAGES/measurement.ncpkg"]
fn measure_resize_and_wheel() {
    exercise("measurement", |book| {
        book.expect(|page| page.has("Ready"));
        let mut previous = None;
        for (width, delta) in [(1120., 40.), (930., -25.), (1120., 32.)] {
            book.ui.simulate_resize(gpui_kit::size(px(width), px(760.)));
            wait_for(book.ui, |ui| {
                let Some(b) = ui.debug_bounds("plugin-measured") else {
                    return false;
                };
                let Some(viewport) = ui.debug_bounds("plugin-vault-page") else {
                    return false;
                };
                let ready = ui.read(|cx| {
                    views::semantic_state(&book.view, cx).is_some_and(|tree| {
                        tree.acknowledged() > 0
                            && tree.roots().iter().any(|id| listens_to_wheel(&tree, id))
                    })
                });
                ready
                    && b.size.height == px(160.)
                    && b.size.width == viewport.size.width - px(48.)
                    && Some(b.size.width) != previous
            });
            let stage = book.ui.debug_bounds("plugin-measured").unwrap();
            previous = Some(stage.size.width);
            let position = stage.origin + point(px(70.), px(81.));
            book.ui.simulate_event(ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
                ..Default::default()
            });
            let expected = format!("{},160,70,81,{}", stage.size.width.as_f32().round(), -delta);
            book.expect(|page| page.has(&expected));
        }
    });
}

fn listens_to_wheel(tree: &SemanticView, id: &str) -> bool {
    tree.node(id).is_some_and(|node| {
        node.events.iter().any(|e| e == "wheel")
            || node
                .children
                .iter()
                .any(|child| listens_to_wheel(tree, child))
    })
}

fn exercise(package_name: &str, check: impl FnOnce(&mut Notebook<'_>)) {
    exercise_with_release(package_name, |book| {
        check(book);
        || true
    });
}

fn exercise_with_release<F: Fn() -> bool>(
    package_name: &str,
    check: impl FnOnce(&mut Notebook<'_>) -> F,
) {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    let (host, runtime) = ui.read(|cx| {
        let profile = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
        (
            views::controller(Some(profile), cx)
                .unwrap()
                .plugin_host_service(),
            TokioRuntime::handle(cx),
        )
    });
    let package = std::path::PathBuf::from(std::env::var_os("NETCATTY_SOURCE_PACKAGES").unwrap())
        .join(format!("{package_name}.ncpkg"));
    let id = runtime.block_on(async {
        let entry = host.install_ncpkg(&package).await.unwrap();
        host.set_enabled(&entry.id, true).await.unwrap();
        entry.id
    });
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait_for(&mut ui, |ui| {
        ui.read(|cx| !cx.global::<VaultNavSidebarPrefs>().plugin_pages.is_empty())
    });
    let view = ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx));
        let prefs = cx.global_mut::<VaultNavSidebarPrefs>();
        let page = prefs.plugin_pages[0].clone();
        prefs.selected_plugin_nav_id = Some(page.nav_id);
        cx.refresh_windows();
        page.plugin_view_id
    });
    let mut book = Notebook { ui: &mut ui, view };
    let released = check(&mut book);
    let (mount, tree) = book.ui.read(|cx| {
        (
            views::mount(&book.view, cx),
            Arc::downgrade(&views::semantic_state(&book.view, cx).unwrap()),
        )
    });
    runtime.block_on(host.set_enabled(&id, false)).unwrap();
    book.ui.update(|_, cx| views::sync_vault_pages(cx));
    wait_for(book.ui, |_| {
        mount.upgrade().is_none() && tree.upgrade().is_none() && released()
    });
    app.quit();
}

fn edit(book: &mut Notebook<'_>) {
    const SEED: &str = "Pack a sketchbook";
    book.expect(|p| p.has(SEED));
    // Observe weakly so the test also catches retention after leaving the editor.
    let inputs = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let observation = book.ui.update(|_, cx| {
        let inputs = inputs.clone();
        cx.observe_new::<gpui_kit::component::input::InputState>(move |_, _, cx| {
            inputs.borrow_mut().push(cx.weak_entity());
        })
    });
    book.press("plugin-button-Add note", |p| {
        p.has("New note") && !p.has(SEED)
    });
    let input = inputs
        .borrow()
        .iter()
        .rev()
        .find_map(|i| i.upgrade())
        .expect("mounted text input");
    let field = input.downgrade();
    book.ui.update(|w, cx| {
        use gpui_kit::EntityInputHandler;
        input.update(cx, |state, cx| {
            state.focus(w, cx);
            state.replace_and_mark_text_in_range(None, "zhong", Some(5..5), w, cx);
            assert!(state.is_composing());
        });
    });
    book.ui.run_until_parked();
    book.ui.update(|w, cx| {
        use gpui_kit::EntityInputHandler;
        w.render_frame(cx);
        assert_eq!(input.read(cx).value().as_ref(), "zhong");
        let tree = views::semantic_state(&book.view, cx).unwrap();
        assert_eq!(
            Page::read(&tree).field.unwrap().1,
            "",
            "sent unfinished composition"
        );
        input.update(cx, |state, cx| {
            state.replace_and_mark_text_in_range(None, "中文", Some(2..2), w, cx);
            state.unmark_text(w, cx);
        });
    });
    book.expect(|p| p.can_save == Some(true) && p.field.as_ref().is_some_and(|(_, v)| v == "中文"));
    let focused = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| gpui_kit::Focusable::focus_handle(input.read(cx), cx).is_focused(w))
    };
    assert!(focused(book.ui));
    book.key("tab");
    assert!(!focused(book.ui));
    book.key("shift-tab");
    assert!(focused(book.ui));
    book.enter("  ", |p| p.can_save == Some(false));
    drop(input);
    // Skip the disabled Save button and activate Cancel from the keyboard.
    book.key("tab");
    book.ui.update(|w, cx| w.render_frame(cx));
    book.key("enter");
    book.expect(|p| p.has(SEED));
    wait_for(book.ui, |_| field.upgrade().is_none());
    book.press("plugin-button-Add note", |p| p.has("New note"));
    book.enter("  ", |p| p.can_save == Some(false));
    book.press("plugin-button-Cancel", |p| p.has(SEED));
    // Route a modified key from an input to its parent. An ordinary Enter
    // must not be interpreted as Ctrl+Enter or used to submit the editor.
    let focus_editor = |ui: &mut VisualTestContext| {
        let field = inputs
            .borrow()
            .iter()
            .rev()
            .find_map(|i| i.upgrade())
            .unwrap();
        ui.update(|w, cx| field.update(cx, |s, cx| s.focus(w, cx)));
        ui.update(|w, cx| w.render_frame(cx));
    };
    book.press("plugin-button-Add note", |p| p.has("New note"));
    book.enter("First draft", |p| p.can_save == Some(true));
    focus_editor(book.ui);
    book.key("enter");
    book.enter("Keyboard note", |p| p.can_save == Some(true));
    book.key("ctrl-enter");
    book.expect(|p| p.has("Keyboard note") && p.has(SEED));
    book.press("plugin-button-Edit Keyboard note", |p| p.has("Edit note"));
    book.enter("Do not keep", |p| p.can_save == Some(true));
    focus_editor(book.ui);
    book.key("escape");
    book.expect(|p| p.has("Keyboard note") && !p.has("Do not keep"));
    book.press("plugin-button-Delete Keyboard note", |p| {
        p.has(SEED) && !p.has("Keyboard note")
    });
    drop(observation);
    for round in 1..=100 {
        book.press("plugin-button-Add note", |p| {
            p.has("New note") && p.can_save == Some(false)
        });
        book.enter("  City map  ", |p| p.can_save == Some(true));
        book.press("plugin-button-Save", |p| p.has("City map") && p.has(SEED));
        book.press("plugin-button-Edit City map", |p| {
            p.has("Edit note") && p.field.as_ref().is_some_and(|(_, s)| s == "City map")
        });
        book.enter("Discard me", |p| p.can_save == Some(true));
        book.press("plugin-button-Cancel", |p| {
            p.has("City map") && !p.has("Discard me")
        });
        book.press("plugin-button-Edit City map", |p| p.has("Edit note"));
        book.enter("City guide", |p| p.can_save == Some(true));
        book.press("plugin-button-Save", |p| {
            p.has("City guide") && !p.has("City map")
        });
        book.enter("GUIDE", |p| p.has("City guide") && !p.has(SEED));
        book.enter("absent", |p| p.has("No matching notes"));
        book.enter("", |p| p.has(SEED) && p.has("City guide"));
        book.press("plugin-button-Delete City guide", |p| {
            p.has(SEED) && !p.has("City guide")
        });
        finish_input_cycle(book.ui, round);
        if round % 10 == 0 {
            eprintln!("notebook completed {round} cycles");
        }
    }
    book.press("plugin-button-Delete Pack a sketchbook", |p| {
        p.has("No notes yet")
    });
}
