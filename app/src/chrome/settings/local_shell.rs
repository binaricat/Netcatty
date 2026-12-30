use super::sidebar_search::SearchTarget as _;
use super::*;
use crate::chrome::i18n::Messages;
use gpui_kit::component::input::{InputEvent, InputState};
use netcatty_domain::shell_args;

const PATHS: [&str; 7] = [
    "/bin/bash",
    "/bin/zsh",
    "/usr/bin/fish",
    "/bin/sh",
    "powershell.exe",
    "pwsh.exe",
    "cmd.exe",
];
#[derive(Default)]
pub(super) struct ShellUi {
    pub(super) editor: Option<Editor>,
    custom: bool,
    checked: [String; 2],
    errors: [Option<&'static str>; 2],
    valid: bool,
    validation: Option<Task<()>>,
    #[cfg(test)]
    without_probe: bool,
}
pub(super) struct Editor {
    path: Entity<InputState>,
    args: Entity<InputState>,
    buttons: [FocusHandle; 10],
    _watch: Subscription,
}

impl SettingsWindowView {
    pub(super) fn validate_shell(&mut self, cx: &mut Context<Self>) {
        if self.active_tab != SettingsTab::Terminal {
            return;
        }
        let path = self
            .shell_ui
            .editor
            .as_ref()
            .map(|e| e.path.read(cx).value().to_string())
            .unwrap_or_default();
        let dir = UiInputRegistry::input(self.input_owner, "settings.terminal.local_start_dir", cx)
            .map(|input| input.read(cx).value().to_string())
            .unwrap_or_else(|| self.state.terminal_local_start_dir.clone());
        let check = [path.trim().to_string(), dir.trim().to_string()];
        if self.shell_ui.checked == check {
            return;
        }
        self.shell_ui.checked = check.clone();
        self.shell_ui.errors = [None, None];
        self.shell_ui.valid = false;
        let [path, dir] = check;
        self.shell_ui.validation = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(300))
                .await;
            let (valid, errors) = cx
                .background_executor()
                .spawn(async move {
                    let mut errors = [None, None];
                    let absolute = std::path::Path::new(&path).is_absolute();
                    if absolute {
                        errors[0] = match std::fs::metadata(&path) {
                            Ok(m) if !m.is_file() => {
                                Some("settings.terminal.localShell.shell.isDirectory")
                            }
                            Err(_) => Some("settings.terminal.localShell.shell.notFound"),
                            _ => None,
                        };
                    }
                    if let Some(dir) = (!dir.is_empty())
                        .then(|| crate::runtime::local_shell::expanded_dir(&dir))
                        .flatten()
                    {
                        errors[1] = match std::fs::metadata(dir) {
                            Ok(m) if !m.is_dir() => {
                                Some("settings.terminal.localShell.startDir.isFile")
                            }
                            Err(_) => Some("settings.terminal.localShell.startDir.notFound"),
                            _ => None,
                        };
                    }
                    (absolute && errors[0].is_none(), errors)
                })
                .await;
            let _ = weak.update(cx, |v, cx| {
                v.shell_ui.valid = valid;
                v.shell_ui.errors = errors;
                cx.notify()
            });
        }));
    }
    fn open_shell(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.highlighted_anchor_id = None;
        let m = Messages::current(cx);
        let mut field = |key: &'static str, value: String| {
            cx.new(|cx| {
                let mut f = InputState::new(w, cx).placeholder(m.text(key));
                f.set_value(value, w, cx);
                f
            })
        };
        let path = field(
            "settings.terminal.localShell.shell.placeholder",
            self.state.terminal_local_shell.clone(),
        );
        let args = field(
            "settings.terminal.localShell.shell.customArgs.placeholder",
            self.state.terminal_local_shell_args.clone(),
        );
        let watch = cx.subscribe(&path, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify()
            }
        });
        path.focus_handle(cx).focus(w, cx);
        self.shell_ui.editor = Some(Editor {
            path,
            args,
            buttons: std::array::from_fn(|_| cx.focus_handle()),
            _watch: watch,
        });
        cx.notify();
    }
    fn finish_shell(&mut self, save: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = &self.shell_ui.editor else {
            return;
        };
        if save {
            let path = e.path.read(cx).value().trim().to_string();
            if path.is_empty() {
                return;
            }
            self.state.terminal_local_shell = path;
            self.state.terminal_local_shell_args =
                shell_args::format(&shell_args::parse(&e.args.read(cx).value()));
            self.shell_ui.custom = true;
            self.persist_settings(cx);
        }
        self.shell_ui.editor = None;
        self.select_trigger("term-local-shell", cx).focus(w, cx);
        cx.notify();
    }
    fn use_path(&self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(e) = &self.shell_ui.editor {
            e.path.update(cx, |f, cx| f.set_value(PATHS[i], w, cx));
            e.path.focus_handle(cx).focus(w, cx);
            cx.notify();
        }
    }
    #[cfg(test)]
    pub(crate) fn capture_without_shell_probe(&mut self) {
        self.shell_ui.without_probe = true;
    }
    #[cfg(test)]
    pub(crate) fn capture_shell(&mut self, name: &str, w: &mut Window, cx: &mut Context<Self>) {
        if name != "local-shell" {
            self.open_shell(w, cx);
            if name != "local-shell-dialog" {
                let e = self.shell_ui.editor.as_ref().unwrap();
                e.path.update(cx, |f, cx| f.set_value("/bin/bash", w, cx));
                e.args
                    .update(cx, |f, cx| f.set_value(r#"--norc "two words""#, w, cx));
                e.args.focus_handle(cx).focus(w, cx);
                if name == "local-shell-saved" {
                    self.finish_shell(true, w, cx);
                    self.capture_search_target("terminal-local-shell", w, cx);
                }
            }
        }
        cx.notify()
    }
}

pub(super) fn rows(
    v: &SettingsWindowView,
    t: &NetcattyTokens,
    dir: &Entity<InputState>,
    cx: &mut Context<SettingsWindowView>,
) -> Vec<AnyElement> {
    let m = Messages::current(cx);
    let ui = to_ui_tokens(t);
    let shells = netcatty_transport::local_pty::cached_local_shells().unwrap_or_default();
    #[cfg(test)]
    let shells = if v.shell_ui.without_probe {
        Default::default()
    } else {
        shells
    };
    let default = shells.iter().find(|s| s.is_default);
    let path = &v.state.terminal_local_shell;
    let args = &v.state.terminal_local_shell_args;
    let custom = !path.is_empty()
        && (v.shell_ui.custom || !args.is_empty() || !shells.iter().any(|s| &s.id == path));
    let mut label = m
        .text("settings.terminal.localShell.shell.default")
        .to_string();
    if let Some(s) = default {
        label.push_str(&format!(
            " ({})",
            s.path.rsplit(['/', '\\']).next().unwrap_or_default()
        ))
    }
    let mut options = vec![("__default__".to_string(), label)];
    options.extend(shells.iter().map(|s| (s.id.clone(), s.name.clone())));
    options.push((
        "__custom__".into(),
        m.text("settings.terminal.localShell.shell.custom")
            .to_string(),
    ));
    let selected = if custom {
        "__custom__"
    } else if path.is_empty() {
        "__default__"
    } else {
        path
    };
    let select = sections::render_select_owned_dropdown(
        "term-local-shell",
        v,
        t,
        selected.to_string(),
        options,
        192.,
        |v, value, w, cx| {
            if value == "__custom__" {
                v.open_shell(w, cx);
                return;
            }
            v.shell_ui.custom = false;
            v.state.terminal_local_shell = if value == "__default__" {
                String::new()
            } else {
                value.to_string()
            };
            v.state.terminal_local_shell_args.clear();
            v.persist_settings(cx);
            cx.notify()
        },
        cx,
    );
    let mut control = div()
        .flex()
        .flex_col()
        .items_end()
        .gap(px(4.))
        .w(px(192.))
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(t.muted_foreground)
        .child(select);
    if custom {
        let fg = t.foreground;
        control = control.child(
            div()
                .id("custom-shell-edit")
                .debug_selector(|| "custom-shell-edit".into())
                .role(Role::Button)
                .aria_label(m.text("common.edit"))
                .track_focus(&v.select_trigger("custom-shell-edit", cx))
                .tab_index(0)
                .flex()
                .items_center()
                .gap(px(4.))
                .max_w(px(192.))
                .cursor_pointer()
                .hover(move |s| s.text_color(fg))
                .child(Icon::new(IconName::Pencil).size(px(11.)))
                .child(
                    div()
                        .truncate()
                        .child(format!("{path} {args}").trim_end().to_string()),
                )
                .on_click(cx.listener(|v, _, w, cx| v.open_shell(w, cx))),
        );
    } else if let Some(s) = default.filter(|_| path.is_empty()) {
        control = control.child(div().truncate().max_w(px(192.)).child(format!(
            "{}: {}",
            m.text("settings.terminal.localShell.shell.detected"),
            s.path
        )));
    }
    let err = v.shell_ui.errors[1];
    let start = div()
        .id("term-local-start-dir")
        .debug_selector(|| "term-local-start-dir".into())
        .w(px(192.))
        .child(
            NcInput::new(dir, &ui)
                .size(NcInputSize::HostField)
                .error(err.is_some()),
        )
        .when_some(err, |d, key| {
            d.child(
                div()
                    .text_size(px(12.))
                    .text_color(t.destructive)
                    .child(m.text(key)),
            )
        });
    vec![
        sections::setting_row(
            t,
            m.text("settings.terminal.localShell.shell"),
            Some(m.text("settings.terminal.localShell.shell.desc")),
            control,
        )
        .at_setting("terminal-local-shell", v, cx),
        sections::setting_row(
            t,
            m.text("settings.terminal.localShell.startDir"),
            Some(m.text("settings.terminal.localShell.startDir.desc")),
            start,
        )
        .at_setting("terminal-local-shell-start-dir", v, cx),
    ]
}

pub(super) fn dialog(
    v: &SettingsWindowView,
    _: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    let e = v.shell_ui.editor.as_ref()?;
    let m = Messages::current(cx);
    let t = v.tokens(cx);
    let ui = to_ui_tokens(&t);
    let disabled = e.path.read(cx).value().trim().is_empty();
    let mut order = vec![e.path.focus_handle(cx), e.args.focus_handle(cx)];
    order.extend(
        e.buttons
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != 8 || !disabled)
            .map(|(_, h)| h.clone()),
    );
    let entity = cx.entity();
    let field = |id: &'static str, label: &'static str, input: &Entity<InputState>, error: bool| {
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .line_height(px(18.))
                    .child(m.text(label)),
            )
            .child(
                div()
                    .id(id)
                    .debug_selector(move || id.into())
                    .w_full()
                    .child(
                        NcInput::new(input, &ui)
                            .aria_label(m.text(label))
                            .size(NcInputSize::HostField)
                            .error(error),
                    ),
            )
    };
    let err = v.shell_ui.errors[0];
    let path = field(
        "custom-shell-path",
        "settings.terminal.localShell.shell.customPath",
        &e.path,
        err.is_some(),
    )
    .when_some(err, |d, key| {
        d.child(
            div()
                .text_size(px(12.))
                .text_color(t.destructive)
                .child(m.text(key)),
        )
    })
    .when(v.shell_ui.valid, |d| {
        d.child(
            div()
                .text_size(px(12.))
                .text_color(t.primary)
                .child(format!(
                    "✓ {}",
                    m.text("settings.terminal.localShell.shell.pathValid")
                )),
        )
    });
    let args = field(
        "custom-shell-args",
        "settings.terminal.localShell.shell.customArgs",
        &e.args,
        false,
    )
    .child(
        div()
            .mt(px(8.))
            .text_size(px(12.))
            .line_height(px(24.))
            .text_color(t.muted_foreground)
            .child(m.text("settings.terminal.localShell.shell.customArgs.desc")),
    );
    let paths = div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(t.muted_foreground)
                .child(m.text("settings.terminal.localShell.shell.commonPaths")),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .children(PATHS.iter().enumerate().map(|(i, p)| {
                    let hover = t.muted;
                    div()
                        .id(("shell-path", i))
                        .debug_selector(move || format!("custom-shell-path-{i}").into())
                        .track_focus(&e.buttons[i])
                        .role(Role::Button)
                        .cursor_pointer()
                        .px(px(8.))
                        .h(px(26.))
                        .flex()
                        .items_center()
                        .text_size(px(12.))
                        .border_1()
                        .border_color(t.border)
                        .rounded(px(8.))
                        .bg(t.muted.alpha(0.4))
                        .hover(move |s| s.bg(hover))
                        .focus(|s| s.border_color(t.primary))
                        .child(*p)
                        .on_click(cx.listener(move |v, _, w, cx| v.use_path(i, w, cx)))
                })),
        );
    let footer = div()
        .flex()
        .justify_end()
        .gap(px(8.))
        .child(
            NcButton::new("custom-shell-cancel", &ui)
                .track_focus(&e.buttons[7])
                .label(m.text("common.cancel"))
                .size(NcButtonSize::Sm)
                .min_width(px(54.))
                .font_size(px(14.))
                .variant(NcButtonVariant::Outline)
                .height(px(34.))
                .on_click(cx.listener(|v, _, w, cx| v.finish_shell(false, w, cx))),
        )
        .child(
            NcButton::new("custom-shell-save", &ui)
                .track_focus(&e.buttons[8])
                .label(m.text("common.save"))
                .size(NcButtonSize::Sm)
                .min_width(px(52.))
                .font_size(px(14.))
                .height(px(34.))
                .disabled(disabled)
                .on_click(cx.listener(|v, _, w, cx| v.finish_shell(true, w, cx))),
        );
    Some(
        NcDialog::new(
            "custom-shell",
            m.text("settings.terminal.localShell.shell.custom"),
            &ui,
        )
        .shadcn_layout()
        .bottom_padding(0.)
        .width(480.)
        .radius(10.4)
        .title_font_size(18.)
        .title_line_height(24.75)
        .backdrop_alpha(0.)
        .header_padding(24., 48., 8., 24.)
        .content_padding(4., 24., 0., 24.)
        .content_gap(20.)
        .footer_padding(8., 24., 24., 24.)
        .close_button(16., 16., 24.)
        .dismiss_on_escape(false)
        .confirm_keyboard(
            &e.buttons[9],
            cx.listener(move |v, event: &KeyDownEvent, w, cx| {
                let focus = order.iter().position(|f| f.is_focused(w)).unwrap_or(0);
                match event.keystroke.key.as_str() {
                    "escape" => v.finish_shell(false, w, cx),
                    "tab" => {
                        let n = order.len();
                        order[(focus
                            + if event.keystroke.modifiers.shift {
                                n - 1
                            } else {
                                1
                            })
                            % n]
                            .focus(w, cx);
                    }
                    "space" | "enter" if focus >= 2 => match focus {
                        2..=8 => v.use_path(focus - 2, w, cx),
                        10 if !disabled => v.finish_shell(true, w, cx),
                        _ => v.finish_shell(false, w, cx),
                    },
                    _ => return,
                }
                cx.stop_propagation();
                w.prevent_default();
            }),
        )
        .on_dismiss(move |w, cx| entity.update(cx, |v, cx| v.finish_shell(false, w, cx)))
        .child(path)
        .child(args)
        .child(paths)
        .footer(footer)
        .into_any_element(),
    )
}
