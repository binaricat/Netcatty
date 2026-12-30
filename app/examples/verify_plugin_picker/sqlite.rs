//! Two AppKit processes share only a temporary profile. The first updates a
//! demo row, then saves a read-only draft. Only the draft survives reconnect.
use super::*;
use gpui_kit::component::input::TextareaState;
use netcatty_domain::plugin_semantic::{Node, SemanticView};
use serde_json::Value;
use std::{cell::RefCell, rc::Rc};

const SELECTED: &str = "SELECT '仅选中🐈' AS marker";
const BUFFER: &str =
    "-- 不应执行整段 🐈\ninvalid prefix SELECT '仅选中🐈' AS marker invalid suffix";
const EDIT: &str = "UPDATE customers SET name='原生窗口🐈' WHERE id=2 RETURNING name";
const READ: &str = "-- 回读草稿 🐈\nSELECT name || '-checked' AS marker FROM customers WHERE id=2";

fn contains(view: &SemanticView, test: impl Fn(&Node) -> bool) -> bool {
    fn visit(view: &SemanticView, id: &str, test: &impl Fn(&Node) -> bool) -> bool {
        let node = view.node(id).unwrap();
        test(node) || node.children.iter().any(|c| visit(view, c, test))
    }
    view.roots().iter().any(|id| visit(view, id, &test))
}

async fn press(cx: &mut AsyncApp, window: AnyWindowHandle, labels: &[&str]) {
    wait(cx, window, labels[0], |w, cx| {
        let mut buttons = w.elements().into_iter().filter(|e| {
            e.visible()
                && e.role() == Some(Role::Button)
                && e.label().is_some_and(|text| labels.contains(&text))
        });
        let button = buttons.next()?;
        assert!(buttons.next().is_none(), "ambiguous button {labels:?}");
        if button.disabled() == Some(true) {
            return None;
        }
        eprintln!("click {:?}", button.label());
        w.click(button.path().last()?.clone(), cx);
        Some(())
    })
    .await;
}

async fn query(
    cx: &mut AsyncApp,
    window: AnyWindowHandle,
    view: &str,
    editor: &Entity<TextareaState>,
    sql: &str,
    expected: &str,
    restore: bool,
) {
    if !restore {
        cx.update_window(window, |_, w, cx| {
            let bounds = editor.read(cx).input_bounds();
            assert!(
                bounds.size.width >= px(200.) && bounds.size.height >= px(100.),
                "editor {bounds:?}"
            );
            w.focus(&editor.read(cx).focus_handle(cx), cx);
            editor.update(cx, |state, cx| {
                let end = state.value().encode_utf16().count();
                state.replace_text_in_range(Some(0..end), sql, w, cx);
            });
        })
        .unwrap();
    }
    wait(
        cx,
        window,
        "draft reaches React and native input",
        |_, cx| {
            let tree = views::semantic_state(view, cx)?;
            (editor.read(cx).value().as_ref() == sql
                && contains(&tree, |n| {
                    n.kind == "Textarea"
                        && n.props["value"] == sql
                        && n.props["retainedKeys"].is_array()
                }))
            .then_some(())
        },
    )
    .await;
    if sql == BUFFER {
        // The text around the selection is intentionally invalid. Running the
        // whole statement would fail, even if the editor showed the right range.
        cx.update(|cx| {
            editor.update(cx, |s, cx| {
                let start = BUFFER.find(SELECTED).unwrap();
                s.set_selected_range(start..start + SELECTED.len(), cx);
            })
        });
        wait(cx, window, "selection action", |w, _| {
            w.try_find_by_label("Run Selection")
                .or_else(|| w.try_find_by_label("运行选中"))
        })
        .await;
        cx.update_window(window, |_, w, cx| {
            assert!(editor.read(cx).focus_handle(cx).is_focused(w));
            // The hidden window must not take keyboard shortcuts from the
            // user's active app. Exercise the toolbar here and test Cmd+Enter
            // separately in the active GPUI test window.
            assert!(!w.is_window_active());
        })
        .unwrap();
        press(cx, window, &["Run Selection", "运行选中"]).await;
    } else {
        press(cx, window, &["Run", "运行"]).await;
    }
    wait(cx, window, expected, |_, cx| {
        let tree = views::semantic_state(view, cx)?;
        contains(&tree, |n| n.text == expected).then_some(())
    })
    .await;
    println!("PASS SQLite result {expected}");
}

pub(super) async fn exercise(
    cx: &mut AsyncApp,
    window: AnyWindowHandle,
    shell: Entity<NetcattyShell>,
    path: PathBuf,
    restore: bool,
) {
    let inputs = Rc::new(RefCell::new(Vec::new()));
    let seen = inputs.clone();
    let _watch = cx.update(|cx| {
        cx.observe_new::<TextareaState>(move |_, _, cx| seen.borrow_mut().push(cx.weak_entity()))
    });
    let view = wait(cx, window, "Database page", |w, cx| {
        let page = cx
            .global::<VaultNavSidebarPrefs>()
            .plugin_pages
            .iter()
            .find(|p| p.plugin_id == DATABASE)?
            .clone();
        shell.update(cx, |s, cx| s.open_plugin_vault(w, cx));
        cx.global_mut::<VaultNavSidebarPrefs>()
            .selected_plugin_nav_id = Some(page.nav_id);
        cx.refresh_windows();
        Some(page.plugin_view_id)
    })
    .await;
    if restore {
        press(cx, window, &["Sample SQLite"]).await;
    } else {
        press(
            cx,
            window,
            &[
                "Launch Sample SQLite Explore pre-seeded customers, products, and orders",
                "启动示例 SQLite 体验内置的客户、商品与订单示例库",
            ],
        )
        .await;
    }
    let editor = wait(cx, window, "SQLite editor", |_, cx| {
        inputs
            .borrow()
            .iter()
            .filter_map(|e| e.upgrade())
            .find(|e| {
                let state = e.read(cx);
                let value = state.value();
                state.input_bounds().size.height >= px(100.)
                    && if restore {
                        value.as_ref() == READ
                    } else {
                        value.starts_with("-- Connected to Sample SQLite")
                    }
            })
    })
    .await;
    if !restore {
        query(cx, window, &view, &editor, BUFFER, "仅选中🐈", false).await;
        query(cx, window, &view, &editor, EDIT, "原生窗口🐈", false).await;
    }
    query(
        cx,
        window,
        &view,
        &editor,
        READ,
        if restore {
            "林徽因-checked"
        } else {
            "原生窗口🐈-checked"
        },
        restore,
    )
    .await;
    wait(cx, window, "saved SQL", |_, _| {
        let data: Value = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
        let conns: Vec<Value> =
            serde_json::from_str(data["netcatty.database.connections.v1"].as_str()?).unwrap();
        assert_eq!(conns.len(), 1);
        assert_eq!(conns[0]["sqliteMode"], "demo");
        let id = conns[0]["id"].as_str()?;
        let tabs: Vec<Value> =
            serde_json::from_str(data[format!("netcatty.database.tabs.v1.{id}")].as_str()?)
                .unwrap();
        (tabs.len() == 1 && tabs[0]["kind"] == "sql" && tabs[0]["sql"] == READ).then_some(())
    })
    .await;
    println!(
        "PASS SQLite draft {}",
        if restore { "restored" } else { "saved" }
    );
}
