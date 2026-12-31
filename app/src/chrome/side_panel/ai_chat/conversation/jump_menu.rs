use super::*;

pub(super) fn jump_menu(
    messages: &[LiveChatMessage],
    rt: Arc<Mutex<LiveAiPanelRuntime>>,
    open: bool,
    selected: Option<&str>,
    window: &Window,
    t: &UiTokens,
    labels: netcatty_ui::i18n::Messages,
) -> Option<AnyElement> {
    let users = messages.iter().filter(|m| m.role == AiMessageRole::User);
    if users.clone().take(3).count() < 3 {
        return None;
    }
    let t = *t;
    let toggle = rt.clone();
    let outside = rt.clone();
    let mut root = div()
        .id("ai-jump-nav")
        .absolute()
        .top(px(12.))
        .right(px(NAV_INSET))
        .flex()
        .flex_col()
        .items_end()
        .gap(px(6.))
        .when(open, |el| {
            el.on_mouse_down_out(move |_, w, _| {
                outside.lock().transcript.menu_open = false;
                w.refresh();
            })
        })
        .child(
            div()
                .id("ai-jump-toggle")
                .focusable()
                .tab_index(0)
                .role(Role::Button)
                .aria_expanded(open)
                .aria_label(labels.text("ai.chat.jumpNav"))
                .debug_selector(|| "ai-jump-toggle".into())
                .size(px(NAV_SIZE))
                .rounded(px(RADIUS_FULL))
                .border_1()
                .border_color(t.border.alpha(0.4))
                .bg(t.background.alpha(0.9))
                .text_color(t.muted_foreground)
                .shadow(t.card_shadow())
                .when(open, |el| el.text_color(t.foreground).bg(t.muted))
                .when(!open, |el| {
                    el.tooltip(move |w, cx| {
                        netcatty_ui::controls::text_tooltip(labels.text("ai.chat.jumpNav"))
                            .build(w, cx)
                    })
                })
                .cursor_pointer()
                .hover(move |s| s.bg(t.muted).text_color(t.foreground))
                .flex()
                .items_center()
                .justify_center()
                .on_click(move |_, w, _| {
                    let mut g = toggle.lock();
                    g.transcript.menu_open = !g.transcript.menu_open;
                    w.refresh();
                })
                .child(
                    Icon::new(if open {
                        IconName::X
                    } else {
                        IconName::ListTree
                    })
                    .size(px(14.)),
                ),
        );
    if open {
        let menu = div()
            .id("ai-jump-list")
            .role(Role::ListBox)
            .aria_label(labels.text("ai.chat.jumpNav"))
            .debug_selector(|| "ai-jump-list".into())
            .occlude()
            .w(window.viewport_size().width.min(px(252.)) - px(32.))
            .max_h((window.viewport_size().height * 0.5).min(px(320.)))
            .overflow_y_scroll()
            .rounded(px(6.))
            .border_1()
            .border_color(t.border.alpha(0.5))
            .bg(t.background.alpha(0.95))
            .shadow(t.shadow_md())
            .py(px(4.))
            .children(users.enumerate().map(|(i, msg)| {
                let text: String = msg
                    .content
                    .split_whitespace()
                    .enumerate()
                    .flat_map(|(i, word)| {
                        (i > 0).then_some(' ').into_iter().chain(word.chars())
                    })
                    .take(37)
                    .collect();
                let label = if text.is_empty() {
                    labels.text("ai.chat.jumpUntitled").to_owned()
                } else if text.encode_utf16().count() > 36 {
                    let mut n = 0;
                    let slice: String = text
                        .chars()
                        .take_while(|c| {
                            n += c.len_utf16();
                            n <= 33
                        })
                        .collect();
                    format!("{}...", slice.trim_end())
                } else {
                    text
                };
                let id = msg.id.clone();
                let pane = rt.clone();
                div()
                    .id(("ai-jump-option", i))
                    .focusable()
                    .tab_index(0)
                    .role(Role::ListBoxOption)
                    .aria_selected(selected == Some(&id))
                    .aria_label(format!("{} {label}", i + 1))
                    .debug_selector(move || format!("ai-jump-option-{i}"))
                    .line_height(px(16.5))
                    .w_full()
                    .px(px(10.))
                    .py(px(6.))
                    .text_size(px(12.))
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .text_color(t.foreground.alpha(0.8))
                    .cursor_pointer()
                    .when(selected == Some(&id), |el| {
                        el.bg(t.muted).text_color(t.foreground)
                    })
                    .hover(move |s| s.bg(t.muted.alpha(0.7)))
                    .on_click(move |_, w, _| {
                        let mut g = pane.lock();
                        g.transcript.bottom.pause();
                        g.transcript.pinned = Some(id.clone());
                        g.transcript.left_bottom = false;
                        g.transcript.release_at = None;
                        g.transcript.pending_jump = true;
                        g.transcript.menu_open = false;
                        w.refresh();
                    })
                    .child(
                        div()
                            .w(px(16.))
                            .font_features(netcatty_ui::tokens::tabular_numbers())
                            .text_right()
                            .flex_shrink_0()
                            .text_color(t.muted_foreground.alpha(0.7))
                            .child((i + 1).to_string()),
                    )
                    .child(div().min_w_0().flex_1().truncate().child(label))
            }));
        root = root.child(menu);
    }
    Some(root.into_any_element())
}
