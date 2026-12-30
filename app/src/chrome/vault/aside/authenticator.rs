use super::*;
use crate::chrome::i18n::Messages;
use gpui_kit::component::input::InputEvent;
use netcatty_domain::models::HostTotpConfig;
use netcatty_domain::totp::{ParsedTotp, TotpEngine};
use std::sync::Arc;

mod qr;

pub(crate) const INPUT_PREFIX: &str = "host-authenticator-draft.";
pub(crate) const SECRET: &str = "host-authenticator-draft.secret";
pub(crate) const PATTERN: &str = "host-authenticator-draft.pattern";

#[derive(Clone)]
pub(crate) struct Editor {
    pub auto_submit: bool,
    preview: Option<Arc<ParsedTotp>>,
    confirm_clear: bool,
    file_request: Option<Arc<()>>,
    reading_image: bool,
    error: Option<&'static str>,
}

impl std::fmt::Debug for Editor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Editor")
            .field("auto_submit", &self.auto_submit)
            .field("confirm_clear", &self.confirm_clear)
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

fn parse(text: &str) -> Result<ParsedTotp, &'static str> {
    if text.encode_utf16().count() > 4096 {
        return Err("hostDetails.totp.error.invalid");
    }
    TotpEngine::parse_input(text).map_err(|_| {
        let lower = text.trim().to_ascii_lowercase();
        if lower.starts_with("otpauth-migration:") {
            "hostDetails.totp.error.migration"
        } else if lower.starts_with("otpauth://hotp/") {
            "hostDetails.totp.error.hotp"
        } else {
            "hostDetails.totp.error.invalid"
        }
    })
}

impl Editor {
    pub(crate) fn config(
        &self, input_owner: gpui_kit::WindowId,
        cx: &App,
        required: bool,
    ) -> Result<Option<HostTotpConfig>, &'static str> {
        let pattern = UiInputRegistry::value(input_owner, PATTERN, cx);
        if !TotpEngine::valid_prompt_pattern(&pattern) {
            return Err("hostDetails.totp.error.pattern");
        }
        let replacement = UiInputRegistry::value(input_owner, SECRET, cx);
        let uri = if replacement.trim().is_empty() {
            self.preview
                .as_ref()
                .map(|p| p.canonical_uri.clone())
                .unwrap_or_else(|| UiInputRegistry::value(input_owner, KEY_HOST_TOTP_SECRET, cx))
        } else {
            parse(&replacement)?.canonical_uri
        };
        if uri.is_empty() {
            return if required {
                Err("hostDetails.totp.error.invalid")
            } else {
                Ok(None)
            };
        }
        Ok(Some(HostTotpConfig {
            uri,
            auto_submit: Some(self.auto_submit),
            prompt_pattern: (!pattern.trim().is_empty()).then(|| pattern.trim().to_owned()),
            extras: Default::default(),
        }))
    }
}

pub(super) fn open(window: &mut Window, cx: &mut App) {
    let input_owner = window.window_handle().window_id();
    let host = HostAsideInteractiveState::snapshot(input_owner, cx);
    let m = Messages::current(cx);
    let configured = !UiInputRegistry::value(input_owner, KEY_HOST_TOTP_SECRET, cx).is_empty();
    UiInputRegistry::remove_prefix(input_owner, INPUT_PREFIX, cx);
    let secret = UiInputRegistry::ensure(
        SECRET,
        "",
        m.text(if configured {
            "hostDetails.totp.replacePlaceholder"
        } else {
            "hostDetails.totp.secretPlaceholder"
        }),
        window,
        cx,
    );
    UiInputRegistry::ensure(
        PATTERN,
        &host.totp_prompt_pattern,
        m.text("hostDetails.totp.promptPatternPlaceholder"),
        window,
        cx,
    );
    HostAsideInteractiveState::update(input_owner, cx, |state| {
        state.totp_editor = Some(Editor {
            auto_submit: host.totp_auto_submit,
            preview: None,
            confirm_clear: false,
            file_request: None,
            reading_image: false,
            error: None,
        })
    });
    window
        .subscribe(&secret, cx, |field, event: &InputEvent, w, cx| {
            if UiInputRegistry::input(w.window_handle().window_id(), SECRET, cx).as_ref() != Some(&field) {
                return;
            }
            match event {
                InputEvent::PressEnter { .. } => save(w, cx),
                InputEvent::Blur => preview_draft(w, cx),
                _ => {}
            }
        })
        .detach();
    let pattern = UiInputRegistry::input(input_owner, PATTERN, cx).expect("initialized pattern field");
    window
        .subscribe(&pattern, cx, move |field, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change)
                && UiInputRegistry::input(input_owner, PATTERN, cx).as_ref() == Some(&field)
            {
                edit(input_owner, cx, |editor| {
                    if editor.error == Some("hostDetails.totp.error.pattern") {
                        editor.error = None;
                    }
                });
            }
        })
        .detach();
    window.focus(&secret.focus_handle(cx), cx);
}

fn preview_draft(window: &mut Window, cx: &mut App) {
    let input_owner = window.window_handle().window_id();
    let text = UiInputRegistry::value(input_owner, SECRET, cx);
    if text.trim().is_empty() {
        return;
    }
    match parse(&text) {
        Ok(parsed) => {
            edit(input_owner, cx, |editor| {
                editor.preview = Some(Arc::new(parsed));
                editor.error = None;
            });
            UiInputRegistry::set_value(SECRET, "", window, cx);
        }
        Err(key) => edit(input_owner, cx, |editor| editor.error = Some(key)),
    }
}

fn pick_qr(window: &mut Window, cx: &mut App) {
    let input_owner = window.window_handle().window_id();
    use futures::{FutureExt as _, future::LocalBoxFuture};
    use std::path::PathBuf;

    let request = Arc::new(());
    edit(input_owner, cx, |e| e.file_request = Some(request.clone()));
    let chosen: LocalBoxFuture<'static, Option<PathBuf>> = if cx.is_test() {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        async move { receiver.await.ok()?.ok()??.into_iter().next() }.boxed_local()
    } else {
        let label = Messages::current(cx).text("hostDetails.totp.importQr");
        let extensions = mime_guess::get_extensions("image", "*").expect("image MIME extensions");
        let dialog = rfd::AsyncFileDialog::new()
            .add_filter(label, extensions)
            .set_parent(window);
        async move { dialog.pick_file().await.map(|f| f.path().to_owned()) }.boxed_local()
    };
    let window = window.window_handle();
    let worker = cx.background_executor().clone();
    cx.spawn(async move |cx| {
        let Some(path) = chosen.await else { return };
        let active = cx.update(|cx| {
            let mut current = false;
            edit(input_owner, cx, |e| {
                current = e
                    .file_request
                    .as_ref()
                    .is_some_and(|r| Arc::ptr_eq(r, &request));
                if current {
                    e.reading_image = true;
                }
            });
            current
        });
        if !active {
            return;
        }
        let result = worker.spawn(async move { qr::read(&path) }).await;
        let _ = window.update(cx, |_, w, cx| {
            if !HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx)
                .totp_editor
                .as_ref()
                .and_then(|e| e.file_request.as_ref())
                .is_some_and(|r| Arc::ptr_eq(r, &request))
            {
                return;
            }
            let parsed = result.and_then(|value| parse(&value));
            let clear_field = parsed.is_ok();
            edit(w.window_handle().window_id(), cx, |e| {
                e.reading_image = false;
                e.file_request = None;
                match parsed {
                    Ok(parsed) => {
                        e.preview = Some(Arc::new(parsed));
                        e.error = None;
                    }
                    Err(message) => e.error = Some(message),
                }
            });
            if clear_field {
                UiInputRegistry::set_value(SECRET, "", w, cx);
            }
        });
    })
    .detach();
}

fn edit(input_owner: gpui_kit::WindowId, cx: &mut App, action: impl FnOnce(&mut Editor)) {
    HostAsideInteractiveState::update(input_owner, cx, |state| {
        if let Some(editor) = state.totp_editor.as_mut() {
            action(editor);
        }
    });
}

fn close(owner_window: &mut Window, cx: &mut App) {
    let input_owner = owner_window.window_handle().window_id();
    UiInputRegistry::remove_prefix(input_owner, INPUT_PREFIX, cx);
    HostAsideInteractiveState::update(input_owner, cx, |state| state.totp_editor = None);
}

fn save(window: &mut Window, cx: &mut App) {
    let input_owner = window.window_handle().window_id();
    let Some(editor) = HostAsideInteractiveState::snapshot(input_owner, cx).totp_editor else {
        return;
    };
    match editor.config(input_owner, cx, true) {
        Ok(Some(config)) => {
            UiInputRegistry::set_value(KEY_HOST_TOTP_SECRET, &config.uri, window, cx);
            HostAsideInteractiveState::update(input_owner, cx, |state| {
                state.totp_auto_submit = editor.auto_submit;
                state.totp_prompt_pattern = config.prompt_pattern.unwrap_or_default();
            });
            close(window, cx);
        }
        Err(message) => edit(input_owner, cx, |e| e.error = Some(message)),
        Ok(None) => {}
    }
}

#[derive(IntoElement)]
pub(super) struct Preview {
    pub(super) source: String,
    pub(super) detailed: bool,
    pub(super) ui: UiTokens,
}

struct LiveCode {
    parsed: Option<ParsedTotp>,
    source: String,
    detailed: bool,
    ui: UiTokens,
    _timer: Task<()>,
}

impl RenderOnce for Preview {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = if self.detailed {
            "host-authenticator-modal-clock"
        } else {
            "host-authenticator-row-clock"
        };
        let state = window.use_keyed_state(key, cx, |_, cx: &mut Context<LiveCode>| {
            let timer = cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(1))
                        .await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            });
            LiveCode {
                source: String::new(),
                parsed: None,
                detailed: self.detailed,
                ui: self.ui,
                _timer: timer,
            }
        });
        state.update(cx, |clock, _| {
            if clock.source != self.source {
                clock.parsed = TotpEngine::parse_input(&self.source).ok();
                clock.source = self.source;
            }
            clock.ui = self.ui;
        });
        state
    }
}

impl Render for LiveCode {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = Messages::current(cx);
        let Some(parsed) = self.parsed.as_ref() else {
            return div().into_any_element();
        };
        let now = chrono::Utc::now().timestamp_millis().max(0) as u64;
        let Ok(current) = TotpEngine::generate_at(parsed, now) else {
            return div().into_any_element();
        };
        let countdown = m.format(
            "hostDetails.totp.countdown",
            &[("seconds", &current.seconds_remaining.to_string())],
        );
        #[cfg(all(test, feature = "ui-tests"))]
        let painted_value = current.code.clone();
        let code = div()
            .font_family(MONO_FONT_FAMILY)
            .font_features(netcatty_ui::tokens::tabular_numbers())
            .text_color(if self.detailed {
                self.ui.foreground
            } else {
                self.ui.muted_foreground
            })
            .child(current.code);
        #[cfg(all(test, feature = "ui-tests"))]
        let code = code
            .id("authenticator-painted-code")
            .role(Role::Label)
            .aria_label(painted_value)
            .test_support();
        if !self.detailed {
            return div()
                .id("host-authenticator-row-code")
                .debug_selector(|| "host-authenticator-row-code".into())
                .text_xs()
                .child(code)
                .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(countdown.clone()).build(w, cx))
                .into_any_element();
        }
        let issuer = parsed.issuer.trim();
        let label = parsed.label.trim();
        let account = if !issuer.is_empty()
            && !label.is_empty()
            && !label.to_lowercase().starts_with(&issuer.to_lowercase())
        {
            format!("{issuer} ({label})")
        } else if !label.is_empty() {
            label.to_owned()
        } else {
            issuer.to_owned()
        };
        div()
            .debug_selector(|| "host-authenticator-modal-preview".into())
            .flex()
            .flex_col()
            .gap(px(4.))
            .text_sm()
            .when(!account.is_empty(), |d| {
                d.child(m.format("hostDetails.totp.importedAccount", &[("account", &account)]))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_color(self.ui.muted_foreground)
                    .child(m.text("hostDetails.totp.preview"))
                    .child(code)
                    .child(countdown),
            )
            .into_any_element()
    }
}

pub(crate) fn render(input_owner: gpui_kit::WindowId, tokens: &NetcattyTokens, cx: &App) -> Option<AnyElement> {
    let editor = HostAsideInteractiveState::snapshot(input_owner, cx).totp_editor?;
    let m = Messages::current(cx);
    let ui = to_ui_tokens(&tokens.security_surface());
    if editor.confirm_clear {
        return Some(
            NcConfirmDialog::new(
                "host-authenticator-remove",
                m.text("hostDetails.totp.removeTitle"),
                m.text("hostDetails.totp.removeMessage"),
                &ui,
            )
            .confirm_label(m.text("hostDetails.totp.clear"))
            .cancel_label(m.text("common.cancel"))
            .destructive(true)
            .on_cancel(move |_, _, cx| edit(input_owner, cx, |e| e.confirm_clear = false))
            .on_dismiss(move |_, cx| edit(input_owner, cx, |e| e.confirm_clear = false))
            .on_confirm(|_, window, cx| {
                UiInputRegistry::set_value(KEY_HOST_TOTP_SECRET, "", window, cx);
                HostAsideInteractiveState::update(window.window_handle().window_id(), cx, |s| {
                    s.totp_auto_submit = true;
                    s.totp_prompt_pattern.clear();
                });
                close(window, cx);
            })
            .into_any_element(),
        );
    }
    let configured = !UiInputRegistry::value(input_owner, KEY_HOST_TOTP_SECRET, cx).is_empty();
    let footer = div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .child(div().when(configured, move |d| {
            d.child(
                NcButton::new("host-authenticator-clear", &ui)
                    .variant(NcButtonVariant::Ghost)
                    .label(m.text("hostDetails.totp.clear"))
                    .on_click(move |_, _, cx| edit(input_owner, cx, |e| e.confirm_clear = true)),
            )
        }))
        .child(
            div()
                .flex()
                .gap(px(8.))
                .child(
                    NcButton::new("host-authenticator-cancel", &ui)
                        .variant(NcButtonVariant::Secondary)
                        .label(m.text("common.cancel"))
                        .on_click(|_, w, cx| close(w, cx)),
                )
                .child(
                    NcButton::new("host-authenticator-save", &ui)
                        .disabled(editor.reading_image)
                        .label(m.text("common.save"))
                        .on_click(|_, w, cx| save(w, cx)),
                ),
        );
    let secret = NcRegisteredInput::new(
        SECRET,
        "",
        m.text("hostDetails.totp.secretPlaceholder"),
        &ui,
    )
    .monospace(true)
    .disabled(editor.reading_image)
    .size(NcInputSize::Sm);
    let pattern = NcRegisteredInput::new(
        PATTERN,
        "",
        m.text("hostDetails.totp.promptPatternPlaceholder"),
        &ui,
    )
    .monospace(true)
    .size(NcInputSize::Sm);
    let preview = editor
        .preview
        .as_ref()
        .map(|p| p.canonical_uri.clone())
        .unwrap_or_else(|| UiInputRegistry::value(input_owner, KEY_HOST_TOTP_SECRET, cx));
    let body = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(m.text("hostDetails.totp.secret"))
                .child(
                    div()
                        .id("host-authenticator-secret-field")
                        .on_mouse_down_out(|_, w, cx| preview_draft(w, cx))
                        .on_key_down(|event, w, cx| {
                            if event.keystroke.key == "tab" {
                                preview_draft(w, cx);
                            }
                        })
                        .child(secret),
                ),
        )
        .child(
            div().flex().flex_wrap().gap(px(8.)).child(
                NcButton::new("host-authenticator-import-qr", &ui)
                    .variant(NcButtonVariant::Secondary)
                    .size(NcButtonSize::Compact)
                    .icon(IconName::QrCode)
                    .label(m.text("hostDetails.totp.importQr"))
                    .disabled(editor.reading_image)
                    .on_click(|_, w, cx| pick_qr(w, cx)),
            ),
        )
        .when(!preview.is_empty(), |body| {
            body.child(Preview {
                source: preview,
                detailed: true,
                ui,
            })
        })
        .when_some(editor.error, |body, key| {
            body.child(
                div()
                    .id("host-authenticator-error")
                    .debug_selector(|| "host-authenticator-error".into())
                    .text_xs()
                    .text_color(ui.destructive)
                    .child(m.text(key)),
            )
        })
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(m.text("hostDetails.totp.autoSubmit"))
                        .child(
                            div()
                                .text_xs()
                                .text_color(ui.muted_foreground)
                                .child(m.text("hostDetails.totp.autoSubmitDesc")),
                        ),
                )
                .child(
                    NcSwitch::new("host-aside-totp-enable-sw", editor.auto_submit, &ui).on_change(
                        move |enabled, _, cx| edit(input_owner, cx, |editor| editor.auto_submit = enabled),
                    ),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(m.text("hostDetails.totp.promptPattern"))
                .child(
                    div()
                        .debug_selector(|| "host-authenticator-pattern-field".into())
                        .child(pattern),
                ),
        );
    Some(
        NcDialog::new(
            "host-authenticator-dialog",
            m.text("hostDetails.totp.modalTitle"),
            &ui,
        )
        .width(440.)
        .description(m.text("hostDetails.totp.warning"))
        .scroll_within_viewport(24.)
        .footer(footer)
        .on_dismiss(close)
        .child(body)
        .into_any_element(),
    )
}
