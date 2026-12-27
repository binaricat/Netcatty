//! Authorize a single snapshot before constructing the shell or starting its services.
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use netcatty_domain::FileVaultStore;
use zeroize::Zeroizing;

struct Import {
    field: Entity<InputState>,
    busy: bool,
    failures: u32,
    finished: bool,
    message: &'static str,
}

pub fn show(cx: &mut App) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(540.), px(380.)),
            cx,
        ))),
        titlebar: Some(TitlebarOptions {
            title: Some("Netcatty".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    if gpui_kit::open_window(options, cx, |window, cx| {
        window.on_window_should_close(cx, |_, _| std::process::exit(1));
        let field = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("App lock password")
        });
        field.read(cx).focus_handle(cx).focus(window, cx);
        cx.new(|_| Import {
            field,
            busy: false,
            failures: 0,
            finished: false,
            message: "",
        })
    })
    .is_err()
    {
        std::process::exit(1);
    }
}

impl Import {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.finished {
            std::process::exit(0);
        }
        if self.busy {
            return;
        }
        let pass = Zeroizing::new(self.field.read(cx).value().to_string());
        if pass.is_empty() {
            return;
        }
        self.field
            .update(cx, |field, cx| field.set_value("", window, cx));
        self.busy = true;
        self.message = "Verifying and importing…";
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            FileVaultStore::default_isolated()?
                .import_locked_desktop(&pass, crate::runtime::vault_runtime::initial_snapshot)
        });
        let backoff = std::time::Duration::from_millis(250 << self.failures.min(3));
        cx.spawn(async move |this, cx| {
            let result = task.await;
            if matches!(result, Ok(false)) { cx.background_executor().timer(backoff).await; }
            let _ = this.update(cx, |view, cx| {
                view.busy = false;
                view.message = match result {
                    Ok(true) => {
                        view.finished = true;
                        "Imported with the lock enabled. Close and reopen Netcatty to unlock your copy."
                    }
                    Ok(false) => {
                        view.failures += 1;
                        "Incorrect password. Try again."
                    }
                    Err(netcatty_domain::DomainError::UnsupportedTotpPrompt) => crate::linux_prompt::UNSUPPORTED_TOTP,
                    Err(_) => "Import stopped. System unlock and unknown lock formats are unsupported. Keep both profiles and retry after closing the previous app.",
                };
                cx.notify();
            });
        }).detach();
    }
}

impl Render for Import {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = &gpui_kit::component::Theme::global(cx).colors;
        let mut panel = div()
            .id("locked-import")
            .size_full()
            .p_8()
            .flex()
            .flex_col()
            .gap_4()
            .bg(colors.background)
            .text_color(colors.foreground)
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if self.finished {
                        "Import complete"
                    } else {
                        "Import locked vault"
                    }),
            );
        if !self.finished {
            panel = panel.child("Close the previous app. Enter its app password to create a separate locked copy. Automatic forwarding will stay off. System unlock is not supported.")
                .child(Input::new(&self.field).disabled(self.busy));
        }
        panel
            .child(div().text_sm().child(self.message))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_3()
                    .when(!self.finished && !self.busy, |row| {
                        row.child(
                            div()
                                .id("cancel")
                                .role(Role::Button)
                                .aria_label("Cancel")
                                .px_4()
                                .py_2()
                                .cursor_pointer()
                                .child("Cancel")
                                .on_click(|_, _, _| std::process::exit(1)),
                        )
                    })
                    .child(
                        div()
                            .id("authorize")
                            .role(Role::Button)
                            .aria_label(if self.finished {
                                "Close"
                            } else {
                                "Authorize import"
                            })
                            .px_4()
                            .py_2()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(colors.primary)
                            .text_color(colors.primary_foreground)
                            .child(if self.finished {
                                "Close"
                            } else if self.busy {
                                "Please wait"
                            } else {
                                "Authorize import"
                            })
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    ),
            )
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => std::process::exit(1),
                    "enter" => this.submit(window, cx),
                    _ => return,
                }
                window.prevent_default();
                cx.stop_propagation();
            }))
    }
}
