//! Drive the app's own AppKit text client, not InputState setters or global keystrokes.
use crate::chrome::{plugins::semantic_renderer, vault::sidebar::VaultNavSidebarPrefs};
use crate::runtime::{plugin_host_views as host, sidepanel_runtime::LiveSidePanelController};
use crate::tokio_bridge::TokioRuntime;
use gpui_kit::component::input::{InputEvent as Change, InputState, TextareaState};
use gpui_kit::{prelude::*, test::TestWindowExt, *};
use netcatty_domain::plugin_semantic::SemanticView;
use netcatty_transport::traits::PluginHostService;
use netcatty_ui::prelude::UiTokens;
use objc2::{msg_send, rc::Retained};
use objc2_app_kit::NSView;
use objc2_foundation::{NSRange, NSRect, NSString};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde_json::json;
use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

#[path = "system_input.rs"]
mod system_input;

struct Page(String);
impl Render for Page {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = UiTokens::light_snow();
        let content = host::semantic_state(&self.0, cx)
            .map(|tree| semantic_renderer::render(&self.0, &tree, &tokens, w, cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(tokens.background)
            .text_color(tokens.foreground)
            .text_size(px(13.))
            .font_family(".SystemUIFont")
            .children(content)
    }
}

// The platform callbacks borrow the application. Run them on the main
// executor between GPUI updates, and drop the retained view before close.
struct Client(Retained<NSView>);
impl Client {
    fn for_window(w: &Window) -> Self {
        let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(w).unwrap().as_raw()
        else {
            panic!("expected an AppKit window");
        };
        // SAFETY: GPUI owns this live NSView. The current window update
        // keeps it alive until retain completes on the main thread.
        Self(unsafe { Retained::retain(handle.ns_view.as_ptr().cast()).unwrap() })
    }
    fn mark(&self, text: &str) {
        let end = NSRange::new(text.encode_utf16().count(), 0);
        // SAFETY: GPUIView implements NSTextInputClient. These selectors use
        // NSString and UTF-16 ranges. NSNotFound targets the current selection.
        unsafe {
            let _: () = msg_send![&*self.0, setMarkedText: &*NSString::from_str(text),
                selectedRange: end, replacementRange: NSRange::new(isize::MAX as usize, 0)];
        }
    }
    fn insert(&self, text: &str, replace: NSRange) {
        // SAFETY: same client and range convention as mark.
        unsafe {
            let _: () = msg_send![&*self.0, insertText: &*NSString::from_str(text),
                replacementRange: replace];
        }
    }
    fn unmark(&self) {
        // SAFETY: same live GPUIView on the main thread.
        unsafe {
            let _: () = msg_send![&*self.0, unmarkText];
        }
    }
    fn check(&self, text: &str, pending: &str) -> NSRect {
        let start = text.encode_utf16().count();
        let len = pending.encode_utf16().count();
        let selection = NSRange::new(start + len, 0);
        // SAFETY: GPUIView's NSTextInputClient methods return NSRange/NSRect.
        unsafe {
            let marked: NSRange = msg_send![&*self.0, markedRange];
            assert_eq!(
                marked,
                if len == 0 {
                    NSRange::new(isize::MAX as usize, 0)
                } else {
                    NSRange::new(start, len)
                }
            );
            let selected: NSRange = msg_send![&*self.0, selectedRange];
            assert_eq!(selected, selection);
            let rect: NSRect = msg_send![&*self.0, firstRectForCharacterRange: selection,
                actualRange: std::ptr::null_mut::<NSRange>()];
            let frame = self.0.window().expect("attached native client").frame();
            assert!(
                rect.size.height > 0.
                    && rect.size.width >= 0.
                    && rect.origin.x >= frame.origin.x
                    && rect.origin.y >= frame.origin.y
                    && rect.origin.x + rect.size.width <= frame.origin.x + frame.size.width
                    && rect.origin.y + rect.size.height <= frame.origin.y + frame.size.height,
                "IME anchor {rect:?} outside {frame:?}"
            );
            println!("client marked={marked:?} selected={selected:?} anchor={rect:?}");
            rect
        }
    }
}

fn find(tree: &SemanticView, ids: &[Arc<str>], key: &str, value: &str) -> Option<String> {
    ids.iter().find_map(|id| {
        let node = tree.node(id)?;
        if node.props[key] == value {
            Some(id.to_string())
        } else {
            find(tree, &node.children, key, value)
        }
    })
}

async fn wait<T>(cx: &AsyncApp, stage: &str, condition: impl Fn(&mut App) -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.background_executor()
            .timer(Duration::from_millis(25))
            .await;
        if let Some(found) = cx.update(&condition) {
            println!("ready {stage}");
            return found;
        }
        assert!(Instant::now() < deadline, "timeout at {stage}");
    }
}

// Synthetic GPUI events go only to this test window, never the system.
// Before the input method sends its result, dialog shortcuts must not
// react to the same Enter or Escape key used to select/cancel a candidate.
fn key(cx: &mut AsyncApp, window: AnyWindowHandle, name: &'static str) {
    cx.update_window(window, |_, w, cx| {
        let keystroke = Keystroke::parse(name).unwrap();
        w.dispatch_event(
            KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            }
            .to_platform_input(),
            cx,
        );
        w.dispatch_event(KeyUpEvent { keystroke }.to_platform_input(), cx);
    })
    .unwrap();
    println!("window key={name} while composing");
}

async fn paint(cx: &mut AsyncApp, window: AnyWindowHandle) {
    cx.background_executor()
        .timer(Duration::from_millis(100))
        .await;
    cx.update_window(window, |_, w, cx| w.render_frame(cx))
        .unwrap();
}

struct Field<'a> {
    input: &'a Entity<InputState>,
    next: &'a FocusHandle,
    seed: &'static str,
}

async fn compose(
    cx: &mut AsyncApp,
    window: AnyWindowHandle,
    view: &str,
    client: &Client,
    Field { input, next, seed }: Field<'_>,
) -> String {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let (initial, focus, sub) = cx
        .update_window(window, |_, w, cx| {
            let fh = Focusable::focus_handle(input.read(cx), cx);
            fh.focus(w, cx);
            let log = changes.clone();
            let sub = cx.subscribe(input, move |i, event: &Change, cx| {
                if matches!(event, Change::Change) {
                    log.borrow_mut().push(i.read(cx).value().to_string());
                }
            });
            (input.read(cx).value().encode_utf16().count(), fh, sub)
        })
        .unwrap();
    paint(cx, window).await;
    client.insert(seed, NSRange::new(0, initial));
    let id = wait(cx, "seed", |cx| {
        let tree = host::semantic_state(view, cx)?;
        find(&tree, tree.roots(), "value", seed)
    })
    .await;

    let inspect = |cx: &mut AsyncApp, committed: &str, pending: &str, focused: bool| {
        cx.update_window(window, |_, w, cx| {
            let state = input.read(cx);
            let tree = host::semantic_state(view, cx).unwrap();
            assert_eq!(
                tree.node(&id).expect("form still open").props["value"],
                committed
            );
            assert_eq!(state.value().as_ref(), format!("{committed}{pending}"));
            assert_eq!(state.is_composing(), !pending.is_empty());
            assert_eq!(focus.is_focused(w), focused);
            if !focused {
                assert!(next.is_focused(w), "lost next field after blur");
            }
            println!("committed={committed} pending={pending}");
        })
        .unwrap();
    };
    if system_input::enabled() {
        system_input::choose(cx, window, client, input, seed, |cx, pending| {
            inspect(cx, seed, pending, true);
        })
        .await;
    } else {
        for (text, stage, shortcut) in [
            ("zhong", "preedit", Some("escape")),
            ("", "cancel", None),
            ("zhongwen", "second preedit", Some("enter")),
            ("中文", "candidate", None),
        ] {
            client.mark(text);
            paint(cx, window).await;
            println!("{stage}");
            client.check(seed, text);
            inspect(cx, seed, text, true);
            if let Some(shortcut) = shortcut {
                key(cx, window, shortcut);
                paint(cx, window).await;
                client.check(seed, text);
                inspect(cx, seed, text, true);
            }
        }
        client.insert("中文", NSRange::new(isize::MAX as usize, 0));
        client.unmark();
    }
    let confirmed = format!("{seed}中文");

    wait(cx, "commit", |cx| {
        let tree = host::semantic_state(view, cx)?;
        find(&tree, tree.roots(), "value", &confirmed)
    })
    .await;
    inspect(cx, &confirmed, "", true);
    client.check(&confirmed, "");
    let mut draft = confirmed.clone();
    let mut commits = vec![seed.to_string(), confirmed];
    let panel = if system_input::enabled() {
        let (pending, panel) = system_input::open(cx, window, client, input, &draft, "zhong").await;
        inspect(cx, &draft, &pending, true);
        system_input::send(client, '\r');
        paint(cx, window).await;
        system_input::dismissed(cx, panel).await;
        println!(
            "after Return: {:?}",
            cx.update(|cx| input.read(cx).value().to_string())
        );
        draft.push_str("zhong");
        wait(cx, "Return commit", |cx| {
            let tree = host::semantic_state(view, cx)?;
            (tree.node(&id)?.props["value"] == draft).then_some(())
        })
        .await;
        inspect(cx, &draft, "", true);
        commits.push(draft.clone());
        let (pending, panel) = system_input::open(cx, window, client, input, &draft, "lin").await;
        inspect(cx, &draft, &pending, true);
        Some(panel)
    } else {
        client.mark("lin");
        paint(cx, window).await;
        inspect(cx, &draft, "lin", true);
        None
    };
    let blurred = format!("{draft}lin");
    cx.update_window(window, |_, w, cx| {
        assert!(
            w.is_window_active(),
            "window must be key to receive real blur"
        );
        next.focus(w, cx);
        w.render_frame(cx);
    })
    .unwrap();
    wait(cx, "blur", |cx| {
        let tree = host::semantic_state(view, cx)?;
        find(&tree, tree.roots(), "value", &blurred)
    })
    .await;
    if let Some(panel) = panel {
        paint(cx, window).await;
        assert!(client.0.window().unwrap().isKeyWindow(), "lost key window");
        system_input::note_blur(client, panel);
    } else {
        client.unmark();
    }
    paint(cx, window).await;
    inspect(cx, &blurred, "", false);
    commits.push(blurred);
    assert_eq!(changes.borrow().as_slice(), commits);
    println!("commits={:?}", changes.borrow());
    drop(sub);
    id
}

async fn exercise(
    cx: &mut AsyncApp,
    window: AnyWindowHandle,
    view: String,
    plugin: String,
    database: bool,
) {
    let title = if database {
        "New Connection"
    } else {
        "New Panel"
    };
    let mut launch = wait(cx, title, |cx| {
        host::ensure_view(&plugin, &view, cx);
        let tree = host::semantic_state(&view, cx)?;
        find(&tree, tree.roots(), "title", title)
    })
    .await;
    wait(cx, "key window", |cx| {
        cx.update_window(window, |_, w, _| w.is_window_active().then_some(()))
            .unwrap()
    })
    .await;
    if database {
        for title in ["Graph & AI", "Neo4j"] {
            cx.update(|cx| {
                host::send_semantic(
                    &view,
                    &host::mount(&view, cx),
                    json!({"type":"click", "nodeId":launch}),
                    cx,
                )
                .unwrap()
            });
            launch = wait(cx, title, |cx| {
                let tree = host::semantic_state(&view, cx)?;
                find(&tree, tree.roots(), "title", title)
            })
            .await;
        }
    }
    let created = Rc::new(RefCell::new(Vec::new()));
    let areas = Rc::new(RefCell::new(Vec::new()));
    let watch = cx.update(|cx| {
        let list = created.clone();
        let sub =
            cx.observe_new::<InputState>(move |_, _, cx| list.borrow_mut().push(cx.weak_entity()));
        let descriptions = areas.clone();
        let area_watch = cx.observe_new::<TextareaState>(move |_, _, cx| {
            descriptions.borrow_mut().push(cx.weak_entity())
        });
        host::send_semantic(
            &view,
            &host::mount(&view, cx),
            json!({"type":"click", "nodeId":launch}),
            cx,
        )
        .unwrap();
        (sub, area_watch)
    });
    let initial = if database { "Neo4j Local" } else { "" };
    wait(cx, "open dialog", |cx| {
        let tree = host::semantic_state(&view, cx)?;
        if database {
            find(&tree, tree.roots(), "value", initial)?;
        }
        find(
            &tree,
            tree.roots(),
            "title",
            if database { "Close" } else { "Cancel" },
        )
    })
    .await;
    let input = wait(cx, "name", |cx| {
        cx.update_window(window, |_, w, cx| w.render_frame(cx))
            .unwrap();
        created
            .borrow()
            .iter()
            .filter_map(|i| i.upgrade())
            .find(|i| {
                let state = i.read(cx);
                state.input_bounds().size.width > px(50.) && state.value().as_ref() == initial
            })
    })
    .await;
    let client = cx
        .update_window(window, |_, w, _| Client::for_window(w))
        .unwrap();
    let group = if database {
        Some(
            wait(cx, "Folder / Group", |cx| {
                created
                    .borrow()
                    .iter()
                    .filter_map(|i| i.upgrade())
                    .find(|i| {
                        let state = i.read(cx);
                        state.input_bounds().size.width > px(50.)
                            && state.presentation().placeholder().as_ref() == "Production / Local"
                    })
            })
            .await,
        )
    } else {
        None
    };
    let (name_focus, next_focus) = cx.update(|cx| {
        let next = if let Some(group) = &group {
            Focusable::focus_handle(group.read(cx), cx)
        } else {
            let area = areas
                .borrow()
                .iter()
                .find_map(|weak| weak.upgrade())
                .expect("description");
            Focusable::focus_handle(area.read(cx), cx)
        };
        (Focusable::focus_handle(input.read(cx), cx), next)
    });
    println!("field=name initial={initial:?}");
    let id = compose(
        cx,
        window,
        &view,
        &client,
        Field {
            input: &input,
            next: &next_focus,
            seed: "🌱",
        },
    )
    .await;
    let group_id = if let Some(group) = &group {
        println!("field=group");
        Some(
            compose(
                cx,
                window,
                &view,
                &client,
                Field {
                    input: group,
                    next: &name_focus,
                    seed: "🚀",
                },
            )
            .await,
        )
    } else {
        None
    };
    cx.update_window(window, |_, w, cx| name_focus.focus(w, cx))
        .unwrap();
    paint(cx, window).await;
    let suffix = if system_input::enabled() {
        "中文zhonglin"
    } else {
        "中文lin"
    };
    let name = format!("🌱{suffix}");
    let (pending, panel) = if system_input::enabled() {
        let (text, panel) = system_input::open(cx, window, &client, &input, &name, "zhong").await;
        (text, Some(panel))
    } else {
        client.mark("未提交");
        paint(cx, window).await;
        client.check("🌱中文lin", "未提交");
        ("未提交".to_string(), None)
    };
    cx.update(|cx| {
        let state = input.read(cx);
        let tree = host::semantic_state(&view, cx).unwrap();
        assert_eq!(tree.node(&id).unwrap().props["value"], name);
        if let Some(group_id) = &group_id {
            assert_eq!(
                tree.node(group_id).unwrap().props["value"],
                format!("🚀{suffix}")
            );
        }
        assert!(state.is_composing());
        assert_eq!(state.value().as_ref(), format!("{name}{pending}"));
        println!("committed={name} pending={pending}");
    });
    let focus = name_focus.downgrade();
    let secondary = next_focus.downgrade();
    let (owner, tree) = cx.update(|cx| {
        (
            host::mount(&view, cx),
            Arc::downgrade(&host::semantic_state(&view, cx).unwrap()),
        )
    });
    drop((client, watch, input, group, name_focus, next_focus));
    cx.update_window(window, |_, w, _| w.remove_window())
        .unwrap();
    wait(cx, "window release", |cx| {
        (cx.windows().is_empty()
            && focus.upgrade().is_none()
            && secondary.upgrade().is_none()
            && created.borrow().iter().all(|weak| weak.upgrade().is_none())
            && areas.borrow().iter().all(|weak| weak.upgrade().is_none())
            && tree.upgrade().is_none()
            && owner.upgrade().is_none())
        .then_some(())
    })
    .await;
    if let Some(panel) = panel {
        system_input::dismissed(cx, panel).await;
        println!("PASS: system Pinyin candidates closed with window");
    }
    println!(
        "PASS: closed while composing, released {} input(s), focus, window, tree and mount",
        created.borrow().len() + areas.borrow().len()
    );
}

pub fn run() {
    std::panic::set_hook(Box::new(|error| {
        eprintln!("{error}");
        std::process::exit(1);
    }));
    let package = PathBuf::from(std::env::var_os("NETCATTY_IME_PACKAGE").expect("use check.sh"));
    let name = std::env::var("NETCATTY_IME_PLUGIN").expect("use check.sh");
    let database = match name.as_str() {
        "database" => true,
        "monitor" => false,
        _ => panic!("unknown test plugin"),
    };
    let profile = tempfile::tempdir().unwrap();
    gpui_kit::application()
        .with_assets(crate::assets::AppAssets)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            gpui_kit::init(cx);
            TokioRuntime::init(cx);
            cx.set_global(netcatty_ui::i18n::Messages::for_locale("en"));
            crate::assets::register_startup_fonts(cx);
            VaultNavSidebarPrefs::bind_storage_path(profile.path().join("sidebar.json"), cx);
            let controller = Arc::new(
                LiveSidePanelController::for_settings_profile(Some(profile.path())).unwrap(),
            );
            let service = controller.plugin_host_service();
            let rt = TokioRuntime::handle(cx);
            service.set_tokio_handle(rt.clone());
            let plugin = rt.block_on(async {
                let entry = service.install_ncpkg(&package).await.unwrap();
                assert_eq!(entry.id, format!("com.binaricat.netcatty-{name}"));
                assert_eq!(entry.version, if database { "0.3.6" } else { "0.2.6" });
                println!("plugin={} version={}", entry.id, entry.version);
                service.set_enabled(&entry.id, true).await.unwrap();
                entry.id
            });
            let view = service
                .vault_page_views()
                .unwrap()
                .into_iter()
                .find(|v| v.plugin_id == plugin)
                .unwrap()
                .view_id;
            let window = cx
                .open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                            None,
                            size(px(760.), px(680.)),
                            cx,
                        ))),
                        titlebar: Some(TitlebarOptions {
                            title: Some("Plugin input test".into()),
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                    |_, cx| cx.new(|_| Page(view.clone())),
                )
                .unwrap();
            cx.activate(true);
            host::install(window.window_id(), controller, None, cx);
            host::update_environment(UiTokens::light_snow(), ".SystemUIFont".into(), cx);
            cx.spawn(async move |cx| {
                exercise(cx, window.into(), view, plugin.clone(), database).await;
                rt.block_on(service.set_enabled(&plugin, false)).unwrap();
                drop(service);
                drop(profile);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}
