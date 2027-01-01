//! The prompt is meant to be pasted into another AI client. It must never
//! include a bearer token.
use super::*;
use netcatty_transport::external_mcp_loopback::skills::SkillFiles;

pub(in crate::chrome::settings) struct Prompt {
    setup: crate::runtime::mcp_clients::Setup,
    failed: bool,
}

impl Prompt {
    pub(in crate::chrome::settings) fn new(view: &SettingsWindowView) -> Self {
        Self {
            setup: clients::setup(view),
            failed: false,
        }
    }

    fn text(&self) -> (String, bool) {
        if shared().is_running() {
            if self.setup.valid() {
                return (
                    format!(
                        "Register netcatty-external as a local stdio MCP server in this client's user configuration. Adapt this JSON to the client's format. Preserve other servers and stop if the name conflicts. Do not request or print credentials.\n\n{}\n\nKeep Netcatty running. List the server's tools and call get_environment to verify the connection.",
                        clients::snippet(&self.setup, crate::runtime::mcp_clients::Client::Other),
                    ),
                    true,
                );
            }
            return ("Please help me configure Netcatty via local stdio MCP. Guide me through applying the client configuration from Settings → AI → External MCP locally. Do not request or print credentials. Then list the tools and call get_environment to verify the connection.".into(), false);
        }
        ("Ask me to turn on External MCP in Netcatty Settings → AI → Tools and copy the setup prompt under Local connection (stdio). Use that prompt to register netcatty-external, then call get_environment to verify the connection.".into(), false)
    }
}

pub(in crate::chrome::settings) fn skills(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> Dialog {
    let Some(root) = view
        .settings_runtime
        .as_ref()
        .map(|r| r.root_dir().to_owned())
    else {
        window.focus(&view.mcp_focus.close, cx);
        return Dialog::Skills(None);
    };
    window.focus(&view.mcp_focus.loading_guide, cx);
    let ticket = uuid::Uuid::new_v4();
    let job = TokioRuntime::handle(cx).spawn_blocking(move || SkillFiles::guide_path(&root).ok());
    cx.spawn_in(window, async move |weak, cx| {
        let path = job.await.ok().flatten();
        let _ = weak.update_in(cx, |view, w, cx| {
            if matches!(view.state.mcp_dialog, Some(Dialog::LoadingSkills(id)) if id == ticket) {
                // Do not steal focus after Tab or a click during filesystem work.
                let f = &view.mcp_focus;
                if f.loading_guide.is_focused(w) {
                    w.focus(if path.is_some() { &f.copy_guide } else { &f.close }, cx);
                }
                view.state.mcp_dialog = Some(Dialog::Skills(path));
                cx.notify();
            }
        });
    })
    .detach();
    Dialog::LoadingSkills(ticket)
}

// Reveal only after a focus or copy action. Tracking focus on every frame
// would undo wheel scrolling while a long prompt is being read.
#[derive(Clone, Default)]
pub(in crate::chrome::settings::tab_ai) struct GuideReveal(
    std::rc::Rc<std::cell::Cell<Option<bool>>>,
);

impl GuideReveal {
    pub(in crate::chrome::settings::tab_ai) fn request(&self, error: bool) {
        self.0.set(Some(error));
    }

    pub(in crate::chrome::settings::tab_ai) fn track(
        &self, row: Div, scroll: &ScrollHandle, error: bool,
    ) -> Div {
        let pending = self.0.clone();
        let scroll = scroll.clone();
        row.on_children_prepainted(move |bounds, w, _| {
            if pending.get() != Some(error) { return; }
            let Some(item) = bounds.first() else { return };
            pending.set(None);
            let pane = scroll.bounds();
            if item.top() < pane.top() || item.bottom() > pane.bottom() {
                let y = scroll.offset().y + pane.center().y - item.center().y;
                scroll.set_offset(point(px(0.), y.clamp(-scroll.max_offset().y, px(0.))));
                w.refresh();
            }
        })
    }
}

/// Match the ToolSettingsDialog DOM order. The asynchronous skill path
/// participates only after it becomes available. Leave activation to GPUI.
pub(super) fn handle_key(
    view: &mut SettingsWindowView,
    event: &KeyDownEvent,
    w: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    let key = &event.keystroke;
    if key.key != "tab" || key.modifiers.control || key.modifiers.platform || key.modifiers.alt {
        return;
    }
    let f = &view.mcp_focus;
    let order = [&f.copy_guide, &f.close, &f.dismiss_guide];
    let available = matches!(&view.state.mcp_dialog, Some(Dialog::Guidance(_) | Dialog::Skills(Some(_))));
    let order = &order[usize::from(!available)..];
    let len = order.len();
    let next = match (order.iter().position(|h| h.is_focused(w)), key.modifiers.shift) {
        (Some(i), true) => (i + len - 1) % len,
        (Some(i), false) => (i + 1) % len,
        (None, true) => len - 1,
        (None, false) => 0,
    };
    w.focus(order[next], cx);
    if order[next] == &f.copy_guide {
        f.guide_reveal.request(false);
    }
    cx.notify();
    w.prevent_default();
    cx.stop_propagation();
}

pub(super) fn render(
    prompt: &Prompt,
    view: &SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let tokens = view.tokens(cx);
    let (text, register) = prompt.text();
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .text_size(px(12.))
        .line_height(px(20.))
        .text_color(tokens.muted_foreground)
        .child(labels.text("ai.toolAccess.mcpPrompt.description"))
        .child(super::super::tools_section::copyable_code_block(
            "tool-access-mcp-prompt",
            None,
            text.clone(),
            view,
            cx,
            move |view, cx| {
                let Some(Dialog::Guidance(current)) = view.state.mcp_dialog.as_mut() else {
                    return None;
                };
                if current.text().0 != text {
                    cx.notify();
                    return None;
                }
                if register {
                    current.failed = !current.setup.profile.parse().ok().is_some_and(|id| {
                        view.settings_runtime.as_mut().is_some_and(|r| {
                            r.enable_client_profile(id, &TokioRuntime::handle(cx))
                                .is_ok()
                        })
                    });
                    if current.failed {
                        cx.notify();
                        return None;
                    }
                }
                Some(text.clone())
            },
        ))
        .when(!shared().is_running(), |body| {
            body.child(
                div()
                    .text_color(rgb(0xf59e0b))
                    .child(labels.text("ai.toolAccess.mcpPrompt.enableHint")),
            )
        })
        .when(prompt.failed, |body| {
            body.child(
                div()
                    .text_color(to_ui_tokens(&tokens).destructive)
                    .child(labels.text("ai.externalMcp.copyFailed")),
            )
        })
        .into_any_element()
}
