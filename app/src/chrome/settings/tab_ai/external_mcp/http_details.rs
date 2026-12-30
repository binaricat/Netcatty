use netcatty_domain::external_mcp_http::snippet;
use super::*;

pub(super) fn http_details(
    prefs: &HttpPreferences,
    view: &SettingsWindowView,
    tab: &mut super::dialog_order::TabOrder,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let mut body = div().w_full().flex().flex_col().gap(px(16.)).line_height(px(16.));
    let Ok(url) = prefs.client_url() else {
        return body
            .child(labels.text("ai.externalMcp.unavailable"))
            .into_any_element();
    };
    let controls = &view.mcp_focus.http_controls;
    let endpoint = shared().http_address();
    let live = prefs.enabled && endpoint.is_some() && endpoint == prefs.address().ok();
    for (id, key) in [
        ("url", "url"),
        ("token", "token"),
        ("toml", "codexSnippet"),
        ("env", "envLine"),
        ("claude", "claudeCommand"),
        ("json", "genericSnippet"),
    ] {
        let addr = url.clone();
        let label = labels
            .lookup(&format!("ai.externalMcp.http.{key}"))
            .unwrap_or(key);
        let public = matches!(id, "url" | "toml");
        let sensitive = live && !public && matches!(view.state.mcp_dialog, Some(Dialog::Http { .. }));
        let revealed = matches!(&view.state.mcp_dialog, Some(Dialog::Http { revealed, .. }) if revealed.contains(id));
        let display = if public {
            snippet(id, &url, "")
        } else if !live {
            String::new()
        } else if revealed {
            snippet(id, &url, &shared().bearer_token())
        } else {
            "••••••••".into()
        };
        let block = super::super::tools_section::copyable_code_block(
            id,
            Some(label),
            display,
            view,
            cx,
            move |_, _| {
                let server = shared();
                if public {
                    return Some(snippet(id, &addr, ""));
                }
                (live && server.http_address() == endpoint)
                    .then(|| snippet(id, &addr, &server.bearer_token()))
            },
        );
        let mut actions = Vec::new();
        if sensitive {
            actions.push(controls.reveal[id].clone());
        }
        if live || public {
            actions.push(controls.copy[id].clone());
        }
        body = body.child(tab.row(
            div()
                .relative()
                .w_full()
                .child(block)
                .when(sensitive, |row| {
                    let text = labels.text(if revealed {
                        "ai.toolSettings.hideSecret"
                    } else {
                        "ai.toolSettings.showSecret"
                    });
                    row.child(
                        div()
                            .absolute()
                            .right(px(40.))
                            .top(px(29.))
                            .debug_selector(move || {
                                format!("http-{id}-{}", if revealed { "hide" } else { "show" })
                            })
                            .child(
                                NcButton::new(SharedString::from(format!("http-eye-{id}")), &ui)
                                    .track_focus(&controls.reveal[id])
                                    .size(NcButtonSize::IconXs)
                                    .variant(NcButtonVariant::Ghost)
                                    .icon(if revealed {
                                        IconName::EyeOff
                                    } else {
                                        IconName::Eye
                                    })
                                    .icon_size(px(14.))
                                    .accessibility_label(text)
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        if let Some(Dialog::Http { revealed, .. }) =
                                            &mut v.state.mcp_dialog
                                        {
                                            if shared().http_address() == endpoint
                                                && !revealed.remove(id)
                                            {
                                                revealed.insert(id);
                                            }
                                        }
                                        cx.notify();
                                    })),
                            ),
                    )
                }),
            &actions,
        ));
        if id == "token" {
            body = body.child(tab.row(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .line_height(px(20.))
                            .text_color(ui.muted_foreground)
                            .child(labels.text("ai.externalMcp.http.regenerateHint")),
                    )
                    .child(
                        NcButton::new("ai-mcp-rotate", &ui)
                            .track_focus(&controls.rotate)
                            .accessibility_label(labels.text("ai.externalMcp.http.regenerate"))
                            .disabled(!live)
                            .size(NcButtonSize::Sm)
                            .variant(NcButtonVariant::Outline)
                            .label(labels.text("ai.externalMcp.http.regenerate"))
                            .on_click(cx.listener(move |v, _, _, cx| {
                                if live && shared().http_address() == endpoint {
                                    if let Some(Dialog::Http { revealed, .. }) =
                                        &mut v.state.mcp_dialog
                                    {
                                        revealed.clear();
                                    }
                                    v.mcp_copy_feedback = None;
                                    shared().rotate_token();
                                }
                                cx.notify();
                            })),
                    ),
                if live { std::slice::from_ref(&controls.rotate) } else { &[] },
            ));
        }
    }
    body.into_any_element()
}
