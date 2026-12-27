//! Linux GPUI windows use an in-window prompt when the platform has no native prompt backend.
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

pub fn init(cx: &mut App) {
    cx.set_prompt_builder(|_, message, detail, actions, handle, window, cx| {
        let view = cx.new(|cx| LinuxPrompt {
            width: px(400.),
            title: message.to_owned().into(),
            detail: detail.map(|s| s.to_owned().into()),
            actions: actions.to_vec(),
            // Each choice owns real keyboard focus. GPUI restores the caller's focus on response.
            choices: actions
                .iter()
                .map(|_| cx.focus_handle().tab_stop(true))
                .collect(),
            fallback_focus: cx.focus_handle(),
        });
        handle.with_view(view, window, cx)
    });
}

// Startup precedes loading the profile language, so show both startup languages.
pub const UPGRADE_FAILED_MESSAGE: &str = "Close both apps and retry. If import still fails, keep the entire netcatty-gpui folder including hidden files. Do not delete the receipt. Open the previous version with the original profile. If you added data in this version, recover it separately before retrying in a fresh folder.\n请关闭两个版本后重试。若仍失败，请完整保留 netcatty-gpui 目录（含隐藏文件），不要删除恢复标记。可用原版本打开原资料；如当前版本有新增数据，请先单独恢复，再用空目录重试。";

#[cfg(not(feature = "ui-tests"))]
pub const UNSUPPORTED_TOTP: &str = "This version does not support the TOTP prompt rule. Edit it in the previous version and retry. Your original profile is unchanged.\n此版本不支持该 TOTP 提示规则，请在原版本中修改后重试。原资料未更改。";

pub fn forward_confirmation_message(count: usize) -> String {
    format!(
        "Start {count} imported port forwarding rules now and on future launches? They can open SSH connections and listen on network interfaces. Choose No to save the rules with auto-start off.\n是否立即启动并在以后启动时自动运行导入的 {count} 条端口转发规则？这些规则可能连接 SSH 服务器并监听网络端口。选择“否”会保留规则并关闭自动启动。"
    )
}

pub fn forward_choice_allows_autostart(choice_index: usize) -> bool {
    choice_index == 0
}

// Before the shell exists, use our own window: rfd silently cancels without Zenity.
#[cfg(not(feature = "ui-tests"))]
pub fn import_failed(message: &'static str, cx: &mut App) {
    let dimensions = size(px(580.), px(560.));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None, dimensions, cx,
        ))),
        window_min_size: Some(dimensions),
        titlebar: Some(TitlebarOptions {
            title: Some("Netcatty".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    if gpui_kit::open_window(options, cx, |window, cx| {
        window.on_window_should_close(cx, |_, _| std::process::exit(1));
        let choice = cx.focus_handle().tab_stop(true);
        window.focus(&choice, cx);
        let view = cx.new(|cx| LinuxPrompt {
            width: px(540.),
            title: "Import stopped · 导入已停止".into(),
            detail: Some(message.into()),
            actions: vec![PromptButton::cancel("Close · 关闭")],
            choices: vec![choice],
            fallback_focus: cx.focus_handle(),
        });
        cx.subscribe(&view, |_, _: &PromptResponse, _| std::process::exit(1))
            .detach();
        view
    })
    .is_err()
    {
        eprintln!("{message}");
        std::process::exit(1);
    }
}

/// Dedicated GPUI Yes/No dialog for imported auto-start port forwards so Linux
/// never depends on Zenity/rfd. Default focus stays on "No" (safe choice).
#[cfg(not(feature = "ui-tests"))]
pub fn confirm_forwards(count: usize, cx: &mut App) {
    let message = forward_confirmation_message(count);
    let dimensions = size(px(580.), px(360.));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None, dimensions, cx,
        ))),
        window_min_size: Some(dimensions),
        titlebar: Some(TitlebarOptions {
            title: Some("Netcatty".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    if gpui_kit::open_window(options, cx, |window, cx| {
        window.on_window_should_close(cx, |_, _| std::process::exit(2));
        let yes = cx.focus_handle().tab_stop(true);
        let no = cx.focus_handle().tab_stop(true);
        // Focus "No" by default so an accidental Enter never enables auto-start.
        window.focus(&no, cx);
        let view = cx.new(|cx| LinuxPrompt {
            width: px(540.),
            title: "Port Forwarding · 端口转发".into(),
            detail: Some(message.clone().into()),
            actions: vec![
                PromptButton::ok("Yes · 是"),
                PromptButton::cancel("No · 否"),
            ],
            choices: vec![yes, no],
            fallback_focus: cx.focus_handle(),
        });
        cx.subscribe(&view, |_, response: &PromptResponse, _| {
            std::process::exit(if forward_choice_allows_autostart(response.0) {
                0
            } else {
                2
            });
        })
        .detach();
        view
    })
    .is_err()
    {
        eprintln!("{message}");
        std::process::exit(2);
    }
}

struct LinuxPrompt {
    width: Pixels,
    title: SharedString,
    detail: Option<SharedString>,
    actions: Vec<PromptButton>,
    choices: Vec<FocusHandle>,
    fallback_focus: FocusHandle,
}

impl EventEmitter<PromptResponse> for LinuxPrompt {}

impl Focusable for LinuxPrompt {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.choices.first().unwrap_or(&self.fallback_focus).clone()
    }
}

impl Render for LinuxPrompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = &gpui_kit::component::Theme::global(cx).colors;
        let focus_color = colors.primary;
        let hover_color = colors.accent;
        let mut buttons = div().flex().justify_end().gap(px(8.));
        for (index, (action, focus)) in self.actions.iter().zip(&self.choices).enumerate() {
            buttons = buttons.child(
                div()
                    .id(("prompt-choice", index))
                    .role(Role::Button)
                    .aria_label(action.label().clone())
                    .track_focus(focus)
                    .h(px(36.))
                    .px(px(16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .border_1()
                    .border_color(colors.border)
                    .cursor_pointer()
                    .focus(move |s| s.border_color(focus_color))
                    .hover(move |s| s.bg(hover_color))
                    .child(action.label().clone())
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(PromptResponse(index));
                    })),
            );
        }
        let card = div()
            .id("linux-prompt")
            .role(Role::AlertDialog)
            .aria_label(self.title.clone())
            .when_some(self.detail.clone(), |d, detail| d.aria_description(detail))
            .w(self.width)
            .max_w_full()
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .rounded_lg()
            .border_1()
            .border_color(colors.border)
            .bg(colors.background)
            .text_color(colors.foreground)
            .shadow_lg()
            .occlude()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.title.clone()),
            )
            .children(
                self.detail
                    .clone()
                    .map(|detail| div().text_sm().child(detail)),
            )
            .child(buttons)
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.actions.is_empty() {
                    return;
                }
                let index = this
                    .choices
                    .iter()
                    .position(|choice| choice.is_focused(window))
                    .unwrap_or(0);
                match event.keystroke.key.as_str() {
                    "escape" => {
                        let cancel = this
                            .actions
                            .iter()
                            .position(PromptButton::is_cancel)
                            .or_else(|| (this.actions.len() == 1).then_some(0));
                        if let Some(cancel) = cancel {
                            cx.emit(PromptResponse(cancel));
                        }
                    }
                    "enter" | "space" => cx.emit(PromptResponse(index)),
                    "tab" => {
                        let len = this.choices.len();
                        let next = if event.keystroke.modifiers.shift {
                            (index + len - 1) % len
                        } else {
                            (index + 1) % len
                        };
                        window.focus(&this.choices[next], cx);
                    }
                    _ => return,
                }
                window.prevent_default();
                cx.stop_propagation();
            }));
        div()
            .size_full()
            .p(px(16.))
            .occlude()
            .bg(black().opacity(0.4))
            .flex()
            .items_center()
            .justify_center()
            .child(card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn forward_confirmation_only_accepts_explicit_yes_and_includes_count() {
        assert!(forward_choice_allows_autostart(0));
        assert!(!forward_choice_allows_autostart(1));
        assert!(!forward_choice_allows_autostart(2));
        let msg = forward_confirmation_message(3);
        assert!(msg.contains("3 imported port forwarding rules"));
        assert!(msg.contains("3 条端口转发规则"));
        assert!(UPGRADE_FAILED_MESSAGE.contains("netcatty-gpui"));
        assert!(UPGRADE_FAILED_MESSAGE.contains("不要删除恢复标记"));
    }
}
