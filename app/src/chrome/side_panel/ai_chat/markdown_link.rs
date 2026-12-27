//! Link confirmation from Streamdown's default MessageResponse renderer.
use super::*;
use std::time::Duration;

#[derive(Clone)]
pub(super) struct Prompt {
    url: SharedString,
    focus: FocusHandle,
    previous: Option<FocusHandle>,
    copied_until: Option<Instant>,
}

pub(super) fn handler(key: PanelKey, session: String) -> netcatty_chat_ui::ai::MarkdownLinkHandler {
    Arc::new(move |url, window, cx| {
        let Some(panel) = cx
            .try_global::<AiPanelRuntimeGlobal>()
            .and_then(|global| global.by_terminal.get(&key))
            .cloned()
        else {
            return;
        };
        let active = panel
            .lock()
            .active_session_id
            .as_deref()
            .unwrap_or_default()
            == session;
        if active {
            show(&panel, url, window, cx);
        }
    })
}

fn show(rt: &Mutex<LiveAiPanelRuntime>, url: &SharedString, w: &mut Window, cx: &mut App) {
    if url.is_empty() || url.as_str() == "streamdown:incomplete-link" {
        return;
    }
    let focus = cx.focus_handle();
    let previous = w.focused(cx);
    focus.focus(w, cx);
    rt.lock().link_prompt = Some(Prompt {
        url: url.clone(),
        focus,
        previous,
        copied_until: None,
    });
    cx.refresh_windows();
}

#[derive(Clone, Copy)]
enum Action {
    Close,
    Copy,
    Open,
}

fn activate(rt: &Mutex<LiveAiPanelRuntime>, action: Action, w: &mut Window, cx: &mut App) {
    let mut panel = rt.lock();
    let Some(prompt) = panel.link_prompt.as_mut() else {
        return;
    };
    if matches!(action, Action::Copy) {
        cx.write_to_clipboard(ClipboardItem::new_string(prompt.url.to_string()));
        let delay = Duration::from_secs(2);
        prompt.copied_until = Some(cx.background_executor().now() + delay);
        let timeout = cx.background_executor().timer(delay);
        cx.spawn(async move |cx: &mut AsyncApp| {
            timeout.await;
            let _ = cx.update(|cx| cx.refresh_windows());
        })
        .detach();
    } else {
        let prompt = panel.link_prompt.take().unwrap();
        drop(panel);
        if matches!(action, Action::Open)
            && url::Url::parse(prompt.url.as_str())
                .is_ok_and(|url| matches!(url.scheme(), "https" | "http") && url.has_host())
        {
            cx.open_url(prompt.url.as_str());
        }
        if let Some(focus) = prompt.previous {
            focus.focus(w, cx);
        }
    }
    cx.refresh_windows();
}

pub(super) fn render(
    rt: Arc<Mutex<LiveAiPanelRuntime>>,
    w: &Window,
    t: &UiTokens,
    cx: &App,
) -> Option<AnyElement> {
    let prompt = rt.lock().link_prompt.clone()?;
    let t = t.security_surface();
    let url = prompt.url;
    let size = w.viewport_size();
    let copied = prompt
        .copied_until
        .is_some_and(|deadline| cx.background_executor().now() < deadline);
    let control = |action: Action, id: &'static str, icon: IconName, label: &'static str| {
        let click = rt.clone();
        let key = rt.clone();
        let primary = matches!(action, Action::Open);
        let close = matches!(action, Action::Close);
        div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .role(Role::Button)
            .aria_label(label)
            .focusable()
            .tab_index(0)
            .cursor_pointer()
            .rounded(px(6.))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .text_size(px(14.))
            .line_height(px(20.))
            .font_weight(FontWeight::MEDIUM)
            .when(close, |e| {
                e.absolute()
                    .top(px(16.))
                    .right(px(16.))
                    .size(px(24.))
                    .text_color(t.muted_foreground)
            })
            .when(!close, |e| e.flex_1().min_w_0().px(px(16.)).py(px(8.)))
            .when(matches!(action, Action::Copy), |e| {
                e.border_1().border_color(t.border)
            })
            .when(primary, |e| {
                e.bg(t.primary).text_color(t.primary_foreground)
            })
            .hover(move |e| {
                e.bg(if primary {
                    t.primary.alpha(0.9)
                } else {
                    t.muted
                })
            })
            .focus_visible(move |e| e.border_1().border_color(t.ring))
            .on_click(move |_, w, cx| {
                cx.stop_propagation();
                activate(&click, action, w, cx);
            })
            .on_key_down(move |ev, w, cx| {
                if matches!(ev.keystroke.key.as_str(), "space" | "enter") {
                    cx.stop_propagation();
                    activate(&key, action, w, cx);
                }
            })
            .child(Icon::new(icon).size(px(if close { 16. } else { 14. })))
            .when(!close, |e| {
                e.child(
                    div()
                        .when(matches!(action, Action::Copy) && copied, |v| {
                            v.debug_selector(|| "ai-markdown-copied".into())
                        })
                        .child(label),
                )
            })
    };
    let copy = control(
        Action::Copy,
        "ai-markdown-copy-link",
        if copied {
            IconName::Check
        } else {
            IconName::Copy
        },
        if copied { "Copied" } else { "Copy link" },
    );
    let open = control(
        Action::Open,
        "ai-markdown-open-link",
        IconName::ExternalLink,
        "Open link",
    );
    let x = control(
        Action::Close,
        "ai-markdown-close-link",
        IconName::X,
        "Close",
    );
    let outside = rt.clone();
    let sheet = div()
        .id("ai-markdown-link-confirmation")
        .debug_selector(|| "ai-markdown-link-confirmation".into())
        .track_focus(&prompt.focus)
        .role(Role::Dialog)
        .aria_label("Open external link?")
        .relative()
        .w((size.width - px(32.)).clamp(px(1.), px(448.)))
        .max_h(size.height)
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(px(16.))
        .p(px(24.))
        .rounded(px(12.))
        .border_1()
        .border_color(t.border)
        .bg(t.background)
        .text_color(t.foreground)
        .shadow_lg()
        .on_mouse_down_out(move |ev, w, cx| {
            if ev.button == MouseButton::Left {
                activate(&outside, Action::Close, w, cx);
            }
        })
        .on_key_down(move |ev, w, cx| {
            if ev.keystroke.key == "escape" {
                cx.stop_propagation();
                activate(&rt, Action::Close, w, cx);
            }
        })
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(18.))
                        .line_height(px(28.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(Icon::new(IconName::ExternalLink).size(px(20.)))
                        .child("Open external link?"),
                )
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .text_color(t.muted_foreground)
                        .child("You're about to visit an external website."),
                ),
        )
        .child(
            div()
                .id("ai-markdown-link-address")
                .debug_selector(|| "ai-markdown-link-address".into())
                .rounded(px(6.))
                .bg(t.muted)
                .p(px(12.))
                .font_family(netcatty_ui::tokens::MONO_FONT_FAMILY)
                .text_size(px(14.))
                .line_height(px(20.))
                .min_w_0()
                .whitespace_normal()
                .when(url.encode_utf16().count() > 100, |e| {
                    e.max_h(px(128.)).overflow_y_scroll()
                })
                .child(url),
        )
        .child(div().w_full().flex().gap(px(8.)).child(copy).child(open))
        .child(x);
    Some(
        deferred(
            anchored().position(point(px(0.), px(0.))).child(
                div()
                    .id("ai-markdown-link-backdrop")
                    .occlude()
                    .w(size.width)
                    .h(size.height)
                    .bg(t.background.alpha(0.5))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(sheet),
            ),
        )
        .with_priority(netcatty_ui::overlay::Z_DIALOG)
        .into_any_element(),
    )
}
