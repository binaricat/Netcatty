//! The test clipboard belongs to GPUI's headless window.
use super::*;
use gpui_kit::ClipboardItem;

fn press(ui: &mut VisualTestContext, id: &'static str) {
    eprintln!("press {id}");
    wait_for(ui, |u| u.debug_bounds(id).is_some());
    click(ui, id);
}

fn page(ui: &VisualTestContext, view: &str) -> Page {
    ui.read(|cx| {
        if let HostDrawnPageStatus::Error(e) = views::render_state(view, cx) {
            panic!("{e}");
        }
        let tree = views::semantic_state(view, cx).unwrap();
        let mut state = Page::default();
        for id in tree.roots() {
            state.collect(&tree, id);
        }
        state
    })
}

fn clipboard(ui: &mut VisualTestContext) -> String {
    ui.update(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap())
}

pub(super) fn exercise(ui: &mut VisualTestContext, view: &str, shell: &Entity<NetcattyShell>) {
    press(ui, "plugin-button-Workbench Tools");
    press(ui, "plugin-button-Data Dictionary & Models");
    wait_for(ui, |u| {
        page(u, view).labels.iter().any(|s| s.ends_with("3 tables"))
    });
    ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("before".into())));
    let original = std::env::var("NETCATTY_DICTIONARY_CONTROL").as_deref() == Ok("1");
    for (tab, marker, approve) in [
        ("Markdown", "# Data Dictionary:", false),
        ("Markdown", "# Data Dictionary:", true),
        ("HTML", "<!doctype html>", true),
        ("DBML", "Table ", true),
        ("Model Code", "export interface ", true),
    ] {
        if tab != "Markdown" {
            press(
                ui,
                match tab {
                    "HTML" => "plugin-button-HTML",
                    "DBML" => "plugin-button-DBML",
                    _ => model_tab(original),
                },
            );
        }
        press(ui, "plugin-button-Copy");
        wait_for(ui, |u| u.debug_bounds("plugin-clipboard-preview").is_some());
        let value = ui.read(|cx| {
            let preview = shell
                .read(cx)
                .plugin_prompts
                .front()
                .unwrap()
                .preview_field()
                .upgrade()
                .unwrap();
            let value = preview.read(cx).value().to_string();
            assert!(
                value.contains(marker),
                "{tab}: {:?}",
                value.chars().take(90).collect::<String>()
            );
            if tab != "Model Code" {
                for table in ["customers", "orders", "products"] {
                    assert!(value.contains(table));
                }
            }
            value
        });
        press(
            ui,
            if approve {
                "plugin-approve"
            } else {
                "plugin-cancel"
            },
        );
        wait_for(ui, |u| u.debug_bounds("plugin-clipboard-preview").is_none());
        if original && !approve {
            wait_for(ui, |u| {
                page(u, view).has("Clipboard write unavailable in this context.")
            });
            assert_eq!(clipboard(ui), "before");
            eprintln!("Original dictionary reports clipboard unavailable after cancellation");
        } else if approve {
            assert_eq!(clipboard(ui), value);
        } else {
            wait_for(ui, |u| {
                page(u, view).has("Copy cancelled. No clipboard change was confirmed.")
            });
            assert!(!page(ui, view)
                .labels
                .iter()
                .any(|s| s.starts_with("Copied:")));
            assert_eq!(clipboard(ui), "before");
        }
        eprintln!("verified {tab} approve={approve} bytes={}", value.len());
    }
}

pub(super) fn table_name(ui: &mut VisualTestContext, view: &str, shell: &Entity<NetcattyShell>) {
    ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("before".into())));
    let original = std::env::var("NETCATTY_DICTIONARY_CONTROL").as_deref() == Ok("1");
    for approve in [false, true] {
        let row = ui.debug_bounds("plugin-button-customers").unwrap();
        let at = point(row.left() + px(50.), row.center().y);
        ui.simulate_mouse_move(at, None, Modifiers::default());
        ui.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        ui.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        press(ui, "plugin-button-Copy Name");
        wait_for(ui, |u| u.debug_bounds("plugin-clipboard-preview").is_some());
        ui.read(|cx| {
            let field = shell
                .read(cx)
                .plugin_prompts
                .front()
                .unwrap()
                .preview_field()
                .upgrade()
                .unwrap();
            assert_eq!(field.read(cx).value().as_ref(), "customers");
        });
        press(
            ui,
            if approve {
                "plugin-approve"
            } else {
                "plugin-cancel"
            },
        );
        wait_for(ui, |u| u.debug_bounds("plugin-clipboard-preview").is_none());
        if approve || original {
            wait_for(ui, |u| page(u, view).has("Copied: customers"));
        } else {
            wait_for(ui, |u| {
                page(u, view).has("Copy cancelled. No clipboard change was confirmed.")
            });
            assert!(!page(ui, view).has("Copied: customers"));
        }
        assert_eq!(clipboard(ui), if approve { "customers" } else { "before" });
        eprintln!(
            "Copy Name approve={approve} original={original} reported success={}",
            approve || original
        );
    }
}

fn model_tab(original: bool) -> &'static str {
    if original {
        "plugin-button-Model Code (7 Langs)"
    } else {
        "plugin-button-Model Code (8 formats)"
    }
}

fn editor_code(ui: &VisualTestContext, view: &str, marker: &str) -> Option<String> {
    ui.read(|cx| {
        let tree = views::semantic_state(view, cx)?;
        let mut ids = tree.roots().to_vec();
        while let Some(id) = ids.pop() {
            let node = tree.node(&id)?;
            if node.kind == "Textarea" && node.props["readOnly"] == true {
                if let Some(code) = node.props["value"].as_str().filter(|s| s.contains(marker)) {
                    return Some(code.to_owned());
                }
            }
            ids.extend_from_slice(&node.children);
        }
        None
    })
}

pub(super) fn models(
    ui: &mut VisualTestContext,
    view: &str,
    shell: &Entity<NetcattyShell>,
    app: &TestAppContext,
) {
    let original = std::env::var("NETCATTY_DICTIONARY_CONTROL").as_deref() == Ok("1");
    let root = tempfile::tempdir().unwrap();
    press(ui, "plugin-button-Workbench Tools");
    press(ui, "plugin-button-Data Dictionary & Models");
    wait_for(ui, |u| {
        page(u, view).labels.iter().any(|s| s.ends_with("3 tables"))
    });
    press(ui, model_tab(original));
    let mut files = Vec::new();
    for (i, (marker, selector)) in [
        (
            "export interface Customers",
            "plugin-button-Save Customers.ts",
        ),
        (
            "CustomersSchema = z.object",
            if original {
                "plugin-button-Save Customers.ts"
            } else {
                "plugin-button-Save Customers.zod.ts"
            },
        ),
        ("model Customers {", "plugin-button-Save Customers.prisma"),
        ("type Customers struct", "plugin-button-Save Customers.go"),
        ("pub struct Customers", "plugin-button-Save customers.rs"),
        ("@dataclass", "plugin-button-Save customers.py"),
        (
            "class Customers(Base)",
            if original {
                "plugin-button-Save customers.py"
            } else {
                "plugin-button-Save customers_sqlalchemy.py"
            },
        ),
        (
            "public class Customers",
            "plugin-button-Save Customers.java",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        if i > 0 {
            press(ui, "plugin-select-8");
            for key in ["down", "enter"] {
                ui.run_until_parked();
                ui.update(|w, cx| w.render_frame(cx));
                ui.simulate_keystrokes(key);
            }
        }
        let name = selector.strip_prefix("plugin-button-Save ").unwrap();
        eprintln!("waiting for {name} with {marker}");
        wait_for(ui, |u| editor_code(u, view, marker).is_some());
        let expected = editor_code(ui, view, marker).unwrap();
        let save = format!("Save {name}");
        wait_for(ui, |u| page(u, view).has(&save));
        press(ui, "plugin-button-Copy");
        wait_for(ui, |u| u.debug_bounds("plugin-clipboard-preview").is_some());
        ui.read(|cx| {
            let field = shell
                .read(cx)
                .plugin_prompts
                .front()
                .unwrap()
                .preview_field()
                .upgrade()
                .unwrap();
            assert_eq!(field.read(cx).value().as_ref(), expected);
        });
        press(ui, "plugin-approve");
        wait_for(ui, |u| u.debug_bounds("plugin-clipboard-preview").is_none());
        assert_eq!(clipboard(ui), expected);
        let path = root.path().join(name);
        let collision = path.exists();
        assert_eq!(collision, original && matches!(i, 1 | 6));
        press(ui, selector);
        wait_for(ui, |_| app.did_prompt_for_new_path());
        app.simulate_new_path_selection(|_| None);
        if !collision {
            assert!(!path.exists());
        }
        let target = if collision {
            root.path().join(format!("{i}-{name}"))
        } else {
            path
        };
        press(ui, selector);
        wait_for(ui, |_| app.did_prompt_for_new_path());
        app.simulate_new_path_selection(|_| Some(target.clone()));
        wait_for(ui, |_| {
            std::fs::read_to_string(&target).ok().as_ref() == Some(&expected)
        });
        eprintln!(
            "verified {name} collision={collision} bytes={}",
            expected.len()
        );
        files.push((target, expected));
    }
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 8);
    for (file, code) in files {
        assert_eq!(std::fs::read_to_string(file).unwrap(), code);
    }
}
