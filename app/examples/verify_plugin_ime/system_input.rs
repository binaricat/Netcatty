//! Send virtual key events only to the dedicated NSWindow. The user's selected
//! input method must already be Simplified Chinese Pinyin. Never switch it.
use super::*;
use objc2_app_kit::NSEvent;
use objc2_core_graphics::CGEvent;

pub(super) fn enabled() -> bool {
    std::env::var("NETCATTY_SYSTEM_PINYIN").as_deref() == Ok("1")
}

pub(super) fn send(client: &Client, key: char) {
    let window = client.0.window().unwrap();
    assert!(window.isKeyWindow(), "test window lost focus");
    let context = client.0.inputContext().expect("text input context");
    let source = context
        .selectedKeyboardInputSource()
        .expect("current input method");
    assert_eq!(
        source.to_string(),
        "com.apple.inputmethod.SCIM.ITABC",
        "requires Pinyin"
    );
    let code = match key {
        'l' => 37,
        'i' => 34,
        '\r' => 36,
        'z' => 6,
        'h' => 4,
        'o' => 31,
        'n' => 45,
        'g' => 5,
        'w' => 13,
        'e' => 14,
        ' ' => 49,
        '\u{1b}' => 53,
        _ => unreachable!(),
    };
    // Building NSEvent from a literal string bypasses Pinyin. Wrap a virtual
    // key event instead, without posting anything to the global event queue.
    for down in [true, false] {
        let press = CGEvent::new_keyboard_event(None, code, down).unwrap();
        let event = NSEvent::eventWithCGEvent(&press).unwrap();
        window.sendEvent(&event);
    }
}

pub(super) async fn open(
    cx: &mut AsyncApp,
    window: AnyWindowHandle,
    client: &Client,
    input: &Entity<InputState>,
    seed: &str,
    syllables: &str,
) -> (String, isize) {
    // macOS may recycle the same candidate panel across fields. Its
    // content is never read. Match the new marked range and caret.
    let before = visible_panels(client);
    // Do not queue another key while the IME is still processing the
    // previous one. Only the test window may receive these events.
    let mut prefix = String::new();
    for key in syllables.chars() {
        prefix.push(key);
        send(client, key);
        wait(cx, "Pinyin key", |cx| {
            assert!(client.0.window().unwrap().isKeyWindow(), "test lost focus");
            let state = input.read(cx);
            let value = state.value();
            if prefix.len() == 1 && seed.ends_with("lin") && state.is_composing() && value != seed {
                assert_eq!(
                    value.as_ref(),
                    format!("{seed}{prefix}"),
                    "old preedit reused after blur"
                );
            }
            (state.is_composing()
                && value
                    .strip_prefix(seed)?
                    .split_whitespace()
                    .collect::<String>()
                    == prefix)
                .then_some(())
        })
        .await;
    }
    paint(cx, window).await;
    let pending = cx.update(|cx| input.read(cx).value().to_string());
    let pending = pending.strip_prefix(seed).expect("lost prefix");
    println!("system Pinyin pending={pending:?}");
    assert!(!pending.is_empty());
    assert_eq!(pending.split_whitespace().collect::<String>(), syllables);

    let cursor = client.check(seed, pending);

    let panel = wait(cx, "candidate panel", |_| {
        visible_panels(client).into_iter().find(|(id, rect)| {
            (before.iter().all(|(old, _)| old != id) || BLURRED.with(|p| p.get() == Some(*id)))
                && near_cursor(*rect, cursor)
        })
    })
    .await;
    println!("candidate panel visible near cursor {:?}", panel.1);

    if seed == "🌱中文"
        && syllables == "zhong"
        && std::env::var("NETCATTY_IME_PLUGIN").as_deref() == Ok("database")
    {
        cx.update_window(window, |_, w, cx| {
            w.dispatch_event(
                ScrollEvent {
                    position: input.read(cx).input_bounds().center(),
                    delta: ScrollDelta::Pixels(point(px(0.), px(-64.))),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
        })
        .unwrap();
        paint(cx, window).await;
        let after = client.check(seed, pending);
        assert!(
            after.origin.y - cursor.origin.y > 10.,
            "form did not scroll"
        );
        // In the original renderer macOS leaves the visible candidate at
        // its old location until composition restarts. Verify continuity
        // here. The next open must find the panel at the new caret.
        let visible = visible_panels(client);
        let (_, rect) = visible
            .iter()
            .find(|(id, _)| *id == panel.0)
            .expect("lost candidate on scroll");
        assert!(near_cursor(*rect, cursor) || near_cursor(*rect, after));
        assert!(cx.update(|cx| input.read(cx).is_composing()));
        println!(
            "scroll: caret delta={} panel delta={}",
            after.origin.y - cursor.origin.y,
            rect.origin.y - panel.1.origin.y
        );
    }
    (pending.to_owned(), panel.0)
}

thread_local! {
    static BLURRED: std::cell::Cell<Option<isize>> = const { std::cell::Cell::new(None) };
}

pub(super) fn note_blur(client: &Client, panel: isize) {
    let retained = visible_panels(client).iter().any(|(id, _)| *id == panel);
    println!("candidate at blur retained={retained}");
    BLURRED.with(|p| p.set(retained.then_some(panel)));
}

pub(super) async fn dismissed(cx: &AsyncApp, panel: isize) {
    let previous = BLURRED.with(|p| p.take());
    wait(cx, "candidate dismissed", |_| {
        app_windows()
            .iter()
            .all(|w| {
                !w.isVisible() || (w.windowNumber() != panel && previous != Some(w.windowNumber()))
            })
            .then_some(())
    })
    .await;
}

pub(super) async fn choose(
    cx: &mut AsyncApp,
    window: AnyWindowHandle,
    client: &Client,
    input: &Entity<InputState>,
    seed: &str,
    inspect: impl Fn(&mut AsyncApp, &str),
) {
    for (syllables, action) in [("zhong", '\u{1b}'), ("zhongwen", ' ')] {
        let (pending, panel) = open(cx, window, client, input, seed, syllables).await;
        inspect(cx, &pending);
        send(client, action);
        paint(cx, window).await;
        dismissed(cx, panel).await;
        if action == '\u{1b}' {
            inspect(cx, "");
            client.check(seed, "");
        }
        println!(
            "system Pinyin after {action:?}: {:?}",
            cx.update(|cx| input.read(cx).value().to_string())
        );
    }
}

// Look only at this test process's windows. The candidate UI is a system
// panel above the document. Do not read any candidate text or window titles.
fn app_windows() -> Retained<objc2_foundation::NSArray<objc2_app_kit::NSWindow>> {
    use objc2_app_kit::NSApplication;
    use objc2_foundation::MainThreadMarker;
    NSApplication::sharedApplication(MainThreadMarker::new().unwrap()).windows()
}

fn visible_panels(client: &Client) -> Vec<(isize, NSRect)> {
    let windows = app_windows();
    let main = client.0.window().unwrap();
    windows
        .iter()
        .filter(|w| w.isVisible() && w.level() > main.level())
        .map(|w| (w.windowNumber(), w.frame()))
        .collect()
}

fn near_cursor(rect: NSRect, cursor: NSRect) -> bool {
    let x = cursor.origin.x;
    let dy = (cursor.origin.y - (rect.origin.y + rect.size.height))
        .abs()
        .min((rect.origin.y - (cursor.origin.y + cursor.size.height)).abs());
    rect.size.width >= 60.
        && rect.size.height >= 12.
        && x >= rect.origin.x - 20.
        && x <= rect.origin.x + rect.size.width + 20.
        && dy < 36.
}
