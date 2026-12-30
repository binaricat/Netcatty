//! Continue the original V1 SQLite regression in the same mounted workbench.
use super::*;
use gpui_kit::{test::TestQueryExt, MouseButton, Role};

pub(super) fn replay(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    locale: &str,
    tokens: UiTokens,
    snapshot: &impl Fn(&mut HeadlessAppContext, &str),
) {
    let (from, to, language, tools, unpin) = if locale == "en" {
        ("BI Dashboard", "BI 看板", "zh-CN", "工具", "从看板取消固定")
    } else {
        (
            "BI 看板",
            "BI Dashboard",
            "en",
            "Tools",
            "Unpin from Dashboard",
        )
    };
    let (generation, before) = app.update(|cx| {
        let tree = semantic_state(view, cx).unwrap();
        assert!(find(&tree, tree.roots(), "text", from).is_some());
        cx.set_global(netcatty_ui::i18n::Messages::for_locale(language));
        update_environment(tokens, ".SystemUIFont".into(), cx);
        (mount(view, cx), Arc::downgrade(&tree))
    });
    settle_together(
        app,
        window,
        view,
        "text",
        to,
        &[("text", tools), ("text", "enterprise"), ("tooltip", unpin)],
    );
    app.update(|cx| assert!(generation.ptr_eq(&mount(view, cx))));
    assert!(before.upgrade().is_none(), "old dashboard retained");
    eprintln!("dashboard {locale} -> {language}, chart preserved");
    snapshot(app, "live-locale");
    context_menu::press(app, window, MouseButton::Left, 125., 243.);
    settle(app, window, view, "text", "Ada Lovelace");
    for (arrow, expected) in [
        (
            "↑",
            ["ada@example.com", "grace@example.com", "lin@example.com"],
        ),
        (
            "↓",
            ["lin@example.com", "grace@example.com", "ada@example.com"],
        ),
    ] {
        // The V1 toolbar suppresses repeated clicks for 500 ms.
        if arrow == "↓" {
            std::thread::sleep(Duration::from_millis(530));
            app.run_until_parked();
        }
        let header = app
            .update_window(window, |_, w, _| {
                let buttons = w.find_all_by_role(Role::Button);
                buttons
                    .iter()
                    .find(|b| b.label().is_some_and(|l| l.starts_with("email (")))
                    .unwrap_or_else(|| {
                        panic!(
                            "no email button: {:?}",
                            buttons.iter().filter_map(|b| b.label()).collect::<Vec<_>>()
                        )
                    })
                    .bounds()
            })
            .unwrap();
        let at = header.center();
        eprintln!("email click {at:?}");
        context_menu::press(app, window, MouseButton::Left, at.x.into(), at.y.into());
        settle_together(
            app,
            window,
            view,
            "text",
            arrow,
            &[
                ("text", expected[0]),
                ("text", expected[1]),
                ("text", expected[2]),
            ],
        );
        app.update(|cx| {
            let tree = semantic_state(view, cx).unwrap();
            let mut stack = tree.roots().to_vec();
            let mut emails = vec![];
            while let Some(id) = stack.pop() {
                let n = tree.node(&id).unwrap();
                if n.text.ends_with("@example.com") {
                    emails.push(n.text.as_str());
                }
                stack.extend_from_slice(&n.children);
            }
            emails.reverse();
            eprintln!("email {arrow} {emails:?}");
            assert_eq!(emails, expected);
        });
    }
    snapshot(app, "live-desc");
    app.update(|cx| assert!(generation.ptr_eq(&mount(view, cx))));
}
